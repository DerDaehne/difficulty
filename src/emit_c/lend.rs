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

/// The names whose way is followed: the parameters, and the parts that cases take out of them
/// (the offset of the name, and 0).
type Scope<'a> = Vec<(&'a str, Slot)>;

fn slot_of(scope: &Scope, name: &str) -> Option<Slot> {
    let found = scope.iter().rev().find(|(n, _)| *n == name);
    found.map(|(_, slot)| *slot)
}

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
        let slots = (f.params.iter().enumerate()).map(|(k, p)| (&*p.name, (f.pos.offset, k + 1)));
        let scope: Scope = slots.collect();
        for (name, slot) in &scope {
            if changed(name) {
                uses.kept.insert(*slot);
            }
        }
        self.block_uses(&scope, &f.body, uses);
    }

    fn block_uses(&self, scope: &Scope<'a>, b: &'a Block, uses: &mut Uses) {
        for s in &b.stmts {
            self.stmt_uses(scope, s, uses);
        }
    }

    fn stmt_uses(&self, scope: &Scope<'a>, s: &'a Stmt, uses: &mut Uses) {
        match s {
            Stmt::Var(v) => self.expr_uses(scope, &v.value, false, uses),
            Stmt::Assign { place, value, .. } => {
                self.expr_uses(scope, place, true, uses);
                self.expr_uses(scope, value, false, uses);
            }
            Stmt::If {
                branches,
                otherwise,
                ..
            } => {
                for (c, b) in branches {
                    self.expr_uses(scope, c, true, uses);
                    self.block_uses(scope, b, uses);
                }
                if let Some(b) = otherwise {
                    self.block_uses(scope, b, uses);
                }
            }
            Stmt::While { cond, body, .. } => {
                self.expr_uses(scope, cond, true, uses);
                self.block_uses(scope, body, uses);
            }
            Stmt::For { iter, body, .. } => {
                self.expr_uses(scope, iter, true, uses);
                self.block_uses(scope, body, uses);
            }
            Stmt::Switch {
                subject,
                cases,
                default,
                ..
            } => {
                self.expr_uses(scope, subject, true, uses);
                for c in cases {
                    let inner = self.parts_taken(scope, subject, &c.pats, uses);
                    self.changed_parts(&inner, |n| self.changes(&c.body.stmts, n), uses);
                    self.block_uses(&inner, &c.body, uses);
                }
                if let Some((b, _)) = default {
                    self.block_uses(scope, b, uses);
                }
            }
            Stmt::Return(Some(e), _) | Stmt::Gives(e) => self.expr_uses(scope, e, false, uses),
            Stmt::Call(e) | Stmt::Discard(e, _) => self.expr_uses(scope, e, true, uses),
            Stmt::Defer(call, _) => self.stmt_uses(scope, call, uses),
            Stmt::Return(None, _) | Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }

    /// A `switch` as a value, whose cases run like those of the statement.
    fn switch_uses(&self, scope: &Scope<'a>, s: &'a ValueSwitch, uses: &mut Uses) {
        self.expr_uses(scope, &s.subject, true, uses);
        for c in &s.cases {
            let inner = self.parts_taken(scope, &s.subject, &c.pats, uses);
            self.changed_parts(&inner, |n| self.block_sets(&c.body, n), uses);
            self.value_uses(&inner, &c.body, uses);
        }
        if let Some((b, _)) = &s.default {
            self.value_uses(scope, b, uses);
        }
    }

    fn value_uses(&self, scope: &Scope<'a>, b: &'a ValueBlock, uses: &mut Uses) {
        for s in &b.stmts {
            self.stmt_uses(scope, s, uses);
        }
        if let Some(v) = &b.value {
            self.expr_uses(scope, v, false, uses);
        }
    }

    /// `scope` and the counted parts that a case takes out of the parameter `subject`: it stays
    /// with the callee if one of them does.
    fn parts_taken(
        &self,
        scope: &Scope<'a>,
        subject: &Expr,
        pats: &'a [Pattern],
        uses: &mut Uses,
    ) -> Scope<'a> {
        let mut inner = scope.clone();
        let whole = match &bare(subject).kind {
            ExprKind::Ident(n) => slot_of(scope, n),
            _ => None,
        };
        let (Some(whole), [p]) = (whole, pats) else {
            return inner;
        };
        let parts = self.pattern_binds(p, "", self.ty(subject));
        for (b, part) in p.binds().into_iter().zip(parts) {
            if !self.managed(part.t) || !self.info.moves.contains(&live::bind_span(b)) {
                continue;
            }
            let part = (b.pos.offset, 0);
            uses.passed.push((whole, part));
            inner.push((&b.name, part));
        }
        inner
    }

    /// The parts among the names of `scope` that the case changes stay with it.
    fn changed_parts(&self, scope: &Scope, changed: impl Fn(&str) -> bool, uses: &mut Uses) {
        let parts = scope.iter().filter(|(_, slot)| slot.1 == 0);
        uses.kept
            .extend(parts.filter(|(n, _)| changed(n)).map(|(_, slot)| *slot));
    }

    /// The names of `scope` that `e` moves on (`last_use`), or passes to a function. `read`: the
    /// value of `e` itself is only looked at. Taking a read for a move, or the other way round,
    /// costs time and is never wrong: caller and callee both follow the result.
    fn expr_uses(&self, scope: &Scope<'a>, e: &'a Expr, read: bool, uses: &mut Uses) {
        if let ExprKind::SwitchExpr(s) = &bare(e).kind {
            return self.switch_uses(scope, s, uses);
        }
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
            let slot = slot_of(scope, n).filter(|_| self.info.moves.contains(&span(x)));
            let Some(slot) = slot else { return };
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
            ExprKind::Ident(n) => matches!(n.as_str(), "print" | "assert"),
            ExprKind::Field(b, m) => {
                matches!(self.ty(b), Ty::Str | Ty::List(_) | Ty::Map(_))
                    && !matches!(m.as_str(), "push" | "insert" | "add")
            }
            _ => false,
        }
    }

    /// The operand `e` for a parameter of type `want` that the callee borrows: what runs before
    /// the call, and the C value. `parts` as in `Arg::Lend`; `early`: the operands go into temporaries in their order.
    pub(super) fn lend(
        &mut self,
        (e, parts): (&'a Expr, bool),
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
        if !self.rests(e, items) || parts && self.last_use(e, t).is_some() {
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

    /// Can the value of `e` hold counted memory? At a place of the type `?int|str`, `some 6` does not.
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

/// Can what a call of `f` gives or changes hold a part of an argument?
pub(super) fn can_keep_parts(f: &Func) -> bool {
    let plain = matches!(&*f.ret.name, "void" | "int" | "bool" | "f64" | "rune");
    !plain || f.mut_self.is_some() || f.params.iter().any(|p| p.mut_pos.is_some())
}

/// `e` without parentheses and without the name of an argument.
fn bare(e: &Expr) -> &Expr {
    match &e.kind {
        ExprKind::Paren(x) | ExprKind::Named(_, x) => bare(x),
        _ => e,
    }
}
