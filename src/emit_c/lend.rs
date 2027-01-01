//! Which parameters a function borrows. Counting a value up and down for a call that only reads it
//! costs more than many of these calls, so the callee takes such a parameter without owning it.
//!
//! Why that is safe: every variable owns its value (also of a loop, a pattern or a literal), and no
//! variable is global. So while the call runs, only a `mut` operand of the same call can change
//! the variable a borrowed value rests on, and then the caller passes a copy (`lend`). In the
//! callee a borrowed name owns nothing: whatever returns, stores or captures it copies it.

use super::*;

/// A parameter: the function by the offset of its name, and 0 for `self`, else 1, 2, …
pub(super) type Slot = (u32, usize);

/// What a function does with its parameters, as far as it hands them on whole.
#[derive(Default)]
struct Uses {
    kept: HashSet<Slot>,
    /// A parameter that is the argument for another one.
    passed: Vec<(Slot, Slot)>,
}

impl<'a> Emitter<'a> {
    /// A parameter stays with the callee if the body changes it, or moves it on at its last use:
    /// `xs = bump(xs, k)` must find the list unshared.
    pub(super) fn find_kept(&mut self, decls: &[(usize, &'a Decl)]) {
        let mut uses = Uses::default();
        for &(k, d) in decls {
            self.enter(k);
            match d {
                Decl::Func(f) if !hidden(f) => self.uses_of(f, &mut uses),
                _ => {}
            }
        }
        let mut before = None;
        while before != Some(uses.kept.len()) {
            before = Some(uses.kept.len());
            for (from, to) in &uses.passed {
                if uses.kept.contains(to) {
                    uses.kept.insert(*from);
                }
            }
        }
        self.kept = uses.kept;
    }

    /// Does `f` only borrow its parameter `slot` (0 is `self`)?
    pub(super) fn borrows(&self, f: &Func, slot: usize) -> bool {
        !self.kept.contains(&(f.pos.offset, slot))
    }

    fn uses_of(&self, f: &'a Func, uses: &mut Uses) {
        let changed = |n: &str| self.changes(&f.body.stmts, n);
        if changed("self") {
            uses.kept.insert((f.pos.offset, 0));
        }
        for (k, p) in f.params.iter().enumerate() {
            if changed(&p.name) {
                uses.kept.insert((f.pos.offset, k + 1));
            }
        }
        self.block_uses(f, &f.body, uses);
    }

    fn block_uses(&self, f: &Func, b: &Block, uses: &mut Uses) {
        for s in &b.stmts {
            self.stmt_uses(f, s, uses);
        }
    }

    fn stmt_uses(&self, f: &Func, s: &Stmt, uses: &mut Uses) {
        match s {
            Stmt::Var(v) => self.expr_uses(f, &v.value, false, uses),
            Stmt::Assign { place, value, .. } => {
                self.expr_uses(f, place, true, uses);
                self.expr_uses(f, value, false, uses);
            }
            Stmt::If {
                branches,
                otherwise,
                ..
            } => {
                for (c, b) in branches {
                    self.expr_uses(f, c, true, uses);
                    self.block_uses(f, b, uses);
                }
                if let Some(b) = otherwise {
                    self.block_uses(f, b, uses);
                }
            }
            Stmt::While { cond, body, .. } => {
                self.expr_uses(f, cond, true, uses);
                self.block_uses(f, body, uses);
            }
            Stmt::For { iter, body, .. } => {
                self.expr_uses(f, iter, true, uses);
                self.block_uses(f, body, uses);
            }
            Stmt::Switch {
                subject,
                cases,
                default,
                ..
            } => {
                self.expr_uses(f, subject, true, uses);
                for b in cases.iter().map(|c| &c.body) {
                    self.block_uses(f, b, uses);
                }
                if let Some((b, _)) = default {
                    self.block_uses(f, b, uses);
                }
            }
            Stmt::Return(Some(e), _) | Stmt::Gives(e) => self.expr_uses(f, e, false, uses),
            Stmt::Call(e) | Stmt::Discard(e, _) => self.expr_uses(f, e, true, uses),
            Stmt::Defer(call, _) => self.stmt_uses(f, call, uses),
            Stmt::Return(None, _) | Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }

    /// The parameters of `f` that `e` moves on (`last_use`), or passes to a function. `read`: the
    /// value of `e` itself is only looked at. Taking a read for a move, or the other way round,
    /// costs time and is never wrong: caller and callee both follow the result.
    fn expr_uses(&self, f: &Func, e: &Expr, read: bool, uses: &mut Uses) {
        let span = |x: &Expr| (x.pos.offset, x.end);
        let mut looked_at: HashSet<(u32, u32)> = HashSet::new();
        let mut arguments: HashMap<(u32, u32), Slot> = HashMap::new();
        if read {
            looked_at.insert(span(bare(e)));
        }
        live::walk(e, &mut |x| {
            looked_at.extend(self.looks_at(x).into_iter().map(|x| span(bare(x))));
            if let Some((to, args)) = self.passes(x) {
                for (k, a) in args.iter().enumerate() {
                    let (k, a) = parameter_of(to, k, a);
                    arguments.insert(span(bare(a)), (to.pos.offset, k + 1));
                }
            }
            let ExprKind::Ident(n) = &x.kind else { return };
            let k = f.params.iter().position(|p| p.name == *n);
            let Some(k) = k.filter(|_| self.info.moves.contains(&span(x))) else {
                return;
            };
            let slot = (f.pos.offset, k + 1);
            if let Some(to) = arguments.get(&span(x)) {
                uses.passed.push((slot, *to));
            } else if !looked_at.contains(&span(x)) {
                uses.kept.insert(slot);
            }
        });
    }

    /// The operands of `e` whose values it only looks at.
    fn looks_at<'e>(&self, e: &'e Expr) -> Vec<&'e Expr> {
        match &e.kind {
            ExprKind::Field(b, _) => vec![b],
            ExprKind::Index(l, r, _) => vec![l, r],
            ExprKind::Binary(op, l, r, _) if *op != "??" => vec![l, r],
            ExprKind::Chain(terms, _) => terms.iter().collect(),
            ExprKind::Str(segs) => (segs.iter())
                .filter_map(|s| match s {
                    StrSeg::Expr(x) => Some(x),
                    _ => None,
                })
                .collect(),
            ExprKind::Call(g, args) if self.only_reads(g) => args.iter().collect(),
            _ => Vec::new(),
        }
    }

    /// The function that the call `e` runs, if it names one, and its arguments.
    fn passes<'e>(&self, e: &'e Expr) -> Option<(&'a Func, &'e [Expr])> {
        let ExprKind::Call(g, args) = &e.kind else {
            return None;
        };
        Some((self.callee(e, g)?, args))
    }

    /// The function of the program or of `std` that the call `e` of `g` runs, if `g` names one.
    fn callee(&self, e: &Expr, g: &Expr) -> Option<&'a Func> {
        if let Some(instance) = self.info.callees.get(&(e.pos.offset, e.end)) {
            return self.instances.get(instance).copied();
        }
        match &g.kind {
            ExprKind::Ident(n) => self.names.funcs.get(n.as_str()).copied(),
            ExprKind::Field(b, m) => match (self.module_of(b), self.ty(b)) {
                (Some(module), _) => self.std_function(module, m),
                (None, Ty::Named(id)) => self.methods.get(&(id as usize, m.as_str())).copied(),
                _ => None,
            },
            _ => None,
        }
    }

    /// Does the builtin `g` keep none of its arguments?
    fn only_reads(&self, g: &Expr) -> bool {
        match &g.kind {
            ExprKind::Ident(n) => matches!(n.as_str(), "print" | "assert" | "expect"),
            ExprKind::Field(b, m) => {
                matches!(self.ty(b), Ty::Str | Ty::List(_) | Ty::Map(_))
                    && !matches!(m.as_str(), "push" | "insert" | "add")
            }
            _ => false,
        }
    }

    /// The operand `e` for a parameter of type `want` that the callee borrows: what runs before
    /// the call, and the C value. `early`: the operands go into temporaries in their order.
    pub(super) fn lend(
        &mut self,
        e: &'a Expr,
        want: Ty,
        early: bool,
        items: &[Arg<'a>],
    ) -> (String, String) {
        let e = bare(e);
        let t = self.ty(e);
        let counted = self.counted(e);
        if self.plain(e) || !counted && !early {
            return (String::new(), self.at(want, e));
        }
        if !counted {
            let v = self.at(want, e);
            let name = self.temp(self.c_ty(want), "t");
            return (format!("{name} = {v}, "), name);
        }
        if !self.rests(e, items) || self.last_use(e, t).is_some() {
            let v = self.expr(e);
            let m = self.mtemp(t);
            let step = format!("{}, {m} = {v}", self.drop_e(t, &m));
            return match early {
                true => (format!("{step}, "), self.wrap(want, t, m)),
                false => (String::new(), self.wrap(want, t, format!("({step})"))),
            };
        }
        let v = self.bor(e);
        // an index can abort, and its place among the operands shows
        if !early || self.held(e).is_some() || place_indices(e).is_empty() {
            return (String::new(), self.wrap(want, t, v));
        }
        let name = self.temp(self.c_ty(t), "t");
        (format!("{name} = {v}, "), self.wrap(want, t, name))
    }

    /// Can the value of `e` hold counted memory? At a place of the type `?int!str`, `some 6` does not.
    fn counted(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::SomeVal(x) | ExprKind::ErrVal(x) => self.counted(bare(x)),
            _ => self.managed(self.ty(e)) && !self.plain(e),
        }
    }

    /// Is `e` a place that no operand of its call changes?
    fn rests(&self, e: &'a Expr, items: &[Arg<'a>]) -> bool {
        if self.held(e).is_some() {
            return true;
        }
        let Some((root, _)) = self.path_of(e) else {
            return false;
        };
        let changes = |a: &Arg<'a>| {
            let itself = match *a {
                Arg::Addr(p) => self.path_of(p).is_some_and(|(r, _)| r == root),
                _ => false,
            };
            itself || a.parts().iter().any(|x| self.sets(x, root))
        };
        !items.iter().any(changes)
    }
}

/// `e` without parentheses and without the name of an argument.
fn bare(e: &Expr) -> &Expr {
    match &e.kind {
        ExprKind::Paren(x) | ExprKind::Named(_, x) => bare(x),
        _ => e,
    }
}
