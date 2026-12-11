//! Function literals, blocks and function-typed parameters (R26, with R6 and R13 of part 2d).
//! A literal is checked like a function body of its own; the names it uses from outside are
//! captured by value, so it never changes anything outside.

use super::*;

impl<'a> Checker<'a> {
    fn local_idx(&self, name: &str) -> Option<usize> {
        self.scopes
            .iter()
            .rposition(|s| s.iter().any(|l| l.name == name))
    }

    /// `name` (a local) is used: every open literal that lies inside its scope captures it.
    pub(super) fn capture(&mut self, name: &str, ty: Ty) {
        let Some(idx) = self.local_idx(name) else {
            return;
        };
        for f in &mut self.frames {
            if f.base > idx && !f.captured.iter().any(|c| c.0 == name) {
                f.captured.push((name.to_string(), ty));
            }
        }
    }

    pub(super) fn capture_self(&mut self, ty: Ty) {
        for f in &mut self.frames {
            if !f.captured.iter().any(|c| c.0 == "self") {
                f.captured.push(("self".to_string(), ty));
            }
        }
    }

    /// A method used in another way than a call: methods are not values (R26).
    pub(super) fn method_not_value(&mut self, name: &str, pos: Pos) {
        let msg = format!("`{name}` is a function and can only be called or passed as an argument");
        self.err("R26.function_not_value", pos, msg, None);
    }

    /// A change to `root` inside a literal: lost if `root` comes from outside it (R6).
    pub(super) fn lit_changed(&mut self, root: &str, pos: Pos) {
        let Some(fr) = self.frames.last() else {
            return;
        };
        let outside = root == "self" || self.local_idx(root).is_some_and(|i| i < fr.base);
        if !outside || fr.changed.iter().any(|r| r == root) {
            return;
        }
        if let Some(fr) = self.frames.last_mut() {
            fr.changed.push(root.to_string());
        }
        let msg = format!("the change to `{root}` is lost: `{root}` is a copy");
        let hint = "a function literal sees a copy; return the value or use a for loop";
        self.err("R6.lost_copy", pos, msg, Some(hint.to_string()));
    }

    /// `return` inside a literal: the value is the literal's, not the function's.
    pub(super) fn lit_ret(&mut self, want: Ty, value: Option<&'a Expr>, p: Pos) {
        match value {
            None if !self.no_value(want) && want != Ty::Err => {
                let msg = format!(
                    "the literal returns {}; give `return` a value",
                    self.tn(want)
                );
                let hint = format!("return {}", self.zero(want));
                self.err("R8.return_needs_value", p, msg, Some(hint));
            }
            Some(e) if want == Ty::Void => {
                self.rvalue(e);
                self.err(
                    "R8.return_void_value",
                    e.pos,
                    "the literal returns nothing; remove the value",
                    None,
                );
            }
            Some(e) => {
                self.at_place(want, e, None);
            }
            None => {}
        }
    }

    /// Does the call just checked have an effect (R13)?
    pub(super) fn call_effect(&self, e: &Expr) -> bool {
        if self.call_lit.contains(&(e.pos.offset, e.end)) {
            return true;
        }
        match (&self.derived, self.last_callee) {
            (Some(d), Some(id)) => d[id].effect,
            (Some(_), None) => self.last_effect.unwrap_or(true),
            _ => false,
        }
    }

    /// Does the statement `e` pass a literal or a function with an effect?
    pub(super) fn lit_effect_in(&self, e: &Expr) -> bool {
        let inner = match &e.kind {
            ExprKind::Try(x, _) => x,
            _ => e,
        };
        self.call_lit.contains(&(inner.pos.offset, inner.end))
    }

    pub(super) fn convert_pure(&mut self, e: &'a Expr, name: &str, args: &'a [Expr]) -> (Ty, Val) {
        let r = self.convert(e, name, args);
        self.last_callee = None;
        self.last_effect = Some(false);
        r
    }

    /// `f(x)` for a function value `f`: a parameter, a variable, a field or an element (R26).
    pub(super) fn call_param(
        &mut self,
        e: &'a Expr,
        f: &'a Expr,
        name: &str,
        fi: u32,
        args: &'a [Expr],
    ) -> (Ty, Val) {
        // a parameter: its caller decides what it does; any other stored value has an effect
        let stored = !matches!(&f.kind, ExprKind::Ident(n)
            if self.local(n).is_some_and(|l| l.slot.is_some()));
        if matches!(f.kind, ExprKind::Ident(_)) {
            self.capture(name, Ty::Func(fi));
        }
        self.exprs.insert((f.pos.offset, f.end), Ty::Func(fi));
        let (ret, ps) = self.ftys[fi as usize].clone();
        let params = (ps.iter().enumerate())
            .map(|(j, &(t, m))| (t, m, format!("argument {}", j + 1)))
            .collect();
        let ok = self.args_to(e, name, params, None, args, Vec::new());
        self.last_callee = None;
        self.last_effect = Some(ret == Ty::Void);
        if stored {
            if let Some(id) = self.cur {
                self.facts[id].prints = true;
            }
        }
        if ok {
            (ret, Val::Runtime)
        } else {
            (Ty::Err, Val::Runtime)
        }
    }

    /// The function value that the name of a function stands for (R26).
    pub(super) fn named_fn_value(&mut self, name: &str) -> Option<Ty> {
        let &id = self.funcs.get(name)?;
        if let Some(cur) = self.cur {
            self.facts[cur].calls.push(id);
        }
        let ps = (self.fns[id].params.iter())
            .map(|p| (p.ty, p.is_mut))
            .collect();
        let r = self.fns[id].ret;
        Some(self.func_ty(r, ps))
    }

    /// A variant constructor `E.V(…)` as a function value (R26).
    pub(super) fn ctor_value(&mut self, base: &Expr, m: &str) -> Option<Ty> {
        let eid = self.enum_of(base)?;
        let fields = match &self.types[eid as usize].kind {
            Kind::Enum(vs) => vs.iter().find(|v| v.name == m).map(|v| v.fields.clone()),
            Kind::Struct(_) => None,
        };
        let ps = fields.filter(|f| !f.is_empty())?;
        let ps = ps.iter().map(|f| (f.0, false)).collect();
        Some(self.func_ty(Ty::Named(eid), ps))
    }

    fn is_type_name(&self, n: &str) -> bool {
        self.type_ids.contains_key(n)
            || matches!(n, "int" | "bool" | "str" | "rune")
            || Num::from_name(n).is_some()
    }

    /// A literal that is not an argument: a value of its function type. `Name() { … }` of a
    /// function is a call with a block, which is no argument (R26).
    pub(super) fn func_lit_value(&mut self, e: &'a Expr, l: &'a FuncLit) -> (Ty, Val) {
        if let Some(alt) = &l.alt {
            if !self.is_type_name(&l.ret.name) {
                return self.expr(alt);
            }
        }
        if l.block {
            self.block_argument(e.pos, e.end, None);
            return (Ty::Err, Val::Runtime);
        }
        if self.names_generic_fn(l) {
            self.block_argument(l.body.pos, e.end, None);
            return (Ty::Err, Val::Runtime);
        }
        let t = self.lit_body(e, l);
        (t, Val::Runtime)
    }

    /// `Name[T]() { … }` where `Name` is a generic function: a call with a block, not a literal
    /// of a type.
    fn names_generic_fn(&self, l: &FuncLit) -> bool {
        let base = l.ret.name.split_once('[').map(|(b, _)| b);
        base.is_some_and(|b| self.gen_funcs.contains_key(b))
    }

    /// The offset of the `)` that a block at `at` follows on its line, after spaces.
    fn close_before(&self, at: u32) -> u32 {
        let gap = (self.src.as_bytes()[..self.off(at)].iter().rev())
            .take_while(|b| matches!(b, b' ' | b'\t'))
            .count() as u32;
        at - gap - 1
    }

    /// The end of the call `e` without the block that ends its arguments.
    pub(super) fn call_end(&self, e: &Expr, args: &[Expr]) -> u32 {
        match args.last().filter(|a| is_block(a)) {
            Some(b) => self.close_before(b.pos.offset) + 1,
            None => e.end,
        }
    }

    /// A block after a call is not an argument (R26). Every path of a call may report it; the
    /// same message at the same place counts once, the first one (the one with the fix). With
    /// the call it follows and the type of the parameter it would fill, the fix is the function
    /// literal that does the same.
    pub(super) fn block_argument(&mut self, at: Pos, end: u32, call: Option<(&Expr, &str, Ty)>) {
        let msg = "a block after a call is not an argument";
        let mut d = Diag::new("R26.block_argument", at, msg);
        let mut hint = "pass a function literal: R(T x) { … }".to_string();
        if let Some((call, callee, pt)) = call {
            let parameterless = matches!(pt, Ty::Func(i) if self.ftys[i as usize].1.is_empty());
            if let (true, ExprKind::Call(_, args)) = (parameterless, &call.kind) {
                let close = self.close_before(at.offset);
                let before = self.span(call.pos.offset, close);
                // after a trailing comma the literal follows the white space that is there
                let sep = match (args.len() > 1, before.trim_end().ends_with(',')) {
                    (false, _) => "",
                    (true, true) if before.ends_with([' ', '\t']) => "",
                    (true, true) => " ",
                    (true, false) => ", ",
                };
                let ty = self.tn(pt);
                let (head, shown) = if before.contains('\n') {
                    (
                        format!("{callee}(…"),
                        if args.len() > 1 { ", " } else { "" },
                    )
                } else {
                    (before.to_string(), sep)
                };
                hint = format!("pass a function literal: {head}{shown}{ty} {{ … }})");
                let text = format!("{sep}{ty} {})", self.span(at.offset, end));
                d = d.fix(close, end, text);
            }
        }
        self.diags.push(d.hint(hint));
    }

    /// An argument for a parameter of type `pt`: a literal, a block, the name of a function,
    /// a variant constructor or a function parameter when `pt` is a function type; anything
    /// else is an ordinary argument.
    pub(super) fn arg_value(&mut self, call: &'a Expr, callee: &str, pt: Ty, a: &'a Expr) {
        self.last_lit_effect = false;
        let mut effect = false;
        match &a.kind {
            ExprKind::FuncLit(l) => {
                if let Some(alt) = &l.alt {
                    if !self.is_type_name(&l.ret.name) {
                        self.at_place(pt, alt, None);
                        return;
                    }
                }
                if l.block {
                    self.block_argument(a.pos, a.end, Some((call, callee, pt)));
                    return;
                }
                if self.names_generic_fn(l) {
                    self.block_argument(l.body.pos, a.end, None);
                    return;
                }
                let t = self.lit_body(a, l);
                self.expect(pt, t, a);
                effect = self.last_lit_effect;
            }
            ExprKind::Ident(n) if matches!(pt, Ty::Func(_)) => {
                let ty = if let Some(t) = self.local(n).map(|l| l.ty) {
                    self.capture(n, t);
                    effect = true; // the caller of this function decides
                    matches!(t, Ty::Func(_)).then_some(t)
                } else if let Some(&id) = self.funcs.get(n.as_str()) {
                    effect = self.derived.as_ref().is_some_and(|d| d[id].effect);
                    self.named_fn_value(n)
                } else {
                    None
                };
                match ty {
                    Some(t) => {
                        self.exprs.insert((a.pos.offset, a.end), t);
                        self.expect(pt, t, a);
                    }
                    None => {
                        self.at_place(pt, a, None);
                    }
                }
            }
            ExprKind::Field(base, m) if matches!(pt, Ty::Func(_)) => {
                match self.ctor_value(base, m) {
                    Some(t) => {
                        self.exprs.insert((a.pos.offset, a.end), t);
                        self.expect(pt, t, a);
                    }
                    None => {
                        self.at_place(pt, a, None);
                        effect = true; // a stored value: the caller decides
                    }
                }
            }
            _ => {
                effect = matches!(pt, Ty::Func(_)); // a stored value: the caller decides
                self.at_place(pt, a, None);
            }
        }
        if effect {
            self.call_lit.insert((call.pos.offset, call.end));
        }
    }

    /// The body of a literal: its function type.
    fn lit_body(&mut self, e: &'a Expr, l: &'a FuncLit) -> Ty {
        let ret = match self.preset_ret.take() {
            Some(r) => r,
            None => self.ty(&l.ret, true),
        };
        let mut ps = Vec::new();
        for p in &l.params {
            ps.push((self.ty(&p.ty, false), p.mut_pos.is_some()));
        }
        let fty = self.func_ty(ret, ps.clone());
        self.frames.push(LitFrame {
            ret,
            base: self.scopes.len(),
            captured: Vec::new(),
            declared: Vec::new(),
            changed: Vec::new(),
            effect: false,
        });
        let ctx = std::mem::take(&mut self.ctx);
        let errors_before = self.diags.len();
        self.scopes.push(Vec::new());
        for (p, (t, _)) in l.params.iter().zip(&ps) {
            self.declare(&p.name, p.pos, *t, false, Val::Runtime, None);
        }
        self.block(&l.body);
        self.scopes.pop();
        self.ctx = ctx;
        if !self.no_value(ret) && ret != Ty::Err && !terminates(&l.body, &self.complete) {
            let msg = "the literal does not return a value on every path";
            let hint = format!("end it with return, e.g. return {}", self.zero(ret));
            self.err("R8.missing_return", e.pos, msg, Some(hint));
        }
        let Some(fr) = self.frames.pop() else {
            return fty;
        };
        if self.derived.is_some() && self.diags.len() == errors_before {
            let escape: Vec<String> = (l.params.iter())
                .filter(|p| p.mut_pos.is_some())
                .map(|p| p.name.clone())
                .collect();
            for (place, pos) in live::lost(&l.body, &self.call_changes, &escape) {
                let root = place.split('.').next().unwrap_or("").to_string();
                if !fr.declared.contains(&root) {
                    continue; // a captured name: reported as a lost change already
                }
                if l.params.iter().any(|p| p.name == root) {
                    let msg = format!("the change to `{place}` is lost: `{root}` is a copy");
                    self.err("R6.lost_copy", pos, msg, None);
                } else {
                    let msg = format!("`{place}` is changed but never read afterwards");
                    let hint = (self.lost_hints.get(&pos.offset).cloned())
                        .unwrap_or_else(|| "use the value, or remove the change".to_string());
                    self.err("R6.dead_change", pos, msg, Some(hint));
                }
            }
        }
        self.last_lit_effect = fr.effect;
        if fr.effect {
            if let Some(outer) = self.frames.last_mut() {
                outer.effect = true;
            }
        }
        let captures = fr.captured;
        self.lits
            .insert((e.pos.offset, e.end), LitInfo { ty: fty, captures });
        self.exprs.insert((e.pos.offset, e.end), fty);
        fty
    }
}

impl<'a> Checker<'a> {
    /// Whether a block after a call could stand for a parameter of type `last`, the one it
    /// would fill: a function type, for which a function literal is the argument (R26).
    pub(super) fn block_fits(&self, last: Option<Ty>) -> bool {
        matches!(last, Some(Ty::Func(_) | Ty::Err))
    }

    /// The call has the wrong number of arguments for `n` parameters, the last of type `last`
    /// (R8): a block after the call is no argument, so it fills no slot unless a function
    /// literal could take its place (`times(3) { … }`).
    pub(super) fn count_wrong(&self, args: &[Expr], n: usize, last: Option<Ty>) -> bool {
        let block = args.last().is_some_and(is_block);
        args.len() != n || (block && !self.block_fits(last))
    }

    /// A call with the wrong number of arguments (R8), counted without a block after the call
    /// (R26). When the count is right without the block, the block is the one message.
    pub(super) fn arg_count_error(&mut self, e: &Expr, name: &str, n: usize, args: &[Expr]) {
        if args.last().is_some_and(is_block) && args.len() - 1 == n {
            return;
        }
        self.arg_count_r8(e, name, n, args);
    }

    /// `R8.arg_count`: `name` takes `n` arguments; a block after the call is none of them.
    pub(super) fn arg_count_r8(&mut self, e: &Expr, name: &str, n: usize, args: &[Expr]) {
        let found = args.len() - usize::from(args.last().is_some_and(is_block));
        let s = if n == 1 { "" } else { "s" };
        let msg = format!("`{name}` takes {n} argument{s}, found {found}");
        self.err("R8.arg_count", e.pos, msg, None);
    }

    /// Reports the block that ends `args`, which no parameter can take; whether there was one.
    pub(super) fn stray_block(&mut self, args: &[Expr]) -> bool {
        let block = args.last().filter(|a| is_block(a));
        block
            .map(|b| self.block_argument(b.pos, b.end, None))
            .is_some()
    }
}
