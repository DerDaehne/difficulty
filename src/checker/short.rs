//! The types of the short forms.

use super::*;

impl<'a> Checker<'a> {
    /// `a <= b < c`: every pair is compared as if it stood alone (R9).
    pub(super) fn chain(&mut self, terms: &'a [Expr], ops: &[(&'static str, Pos)]) -> (Ty, Val) {
        let found = self.side_by_side(&terms.iter().collect::<Vec<_>>(), Self::expr);
        let (mut result, mut value) = (Ty::Bool, Val::Known);
        for (k, (op, opos)) in ops.iter().enumerate() {
            let left = (&terms[k], found[k].0, found[k].1);
            let right = (&terms[k + 1], found[k + 1].0, found[k + 1].1);
            let (t, v) = self.arith(op, op, left, right, *opos);
            if t == Ty::Err {
                result = Ty::Err;
                break; // the operand between two comparisons is reported once
            }
            if v == Val::Runtime {
                value = v;
            }
        }
        (result, value)
    }

    /// `Item{name}` where no variable `name` exists: reported as a field without a value.
    pub(super) fn field_without_variable(&mut self, field: &FieldInit) -> bool {
        let name = field.name.as_str();
        let alone = field.value.pos == field.pos;
        if !alone || self.visible().contains(&name) || self.unknown.iter().any(|n| n == name) {
            return false;
        }
        self.unknown.push(name.to_string());
        let msg = format!("the field `{name}` has no value, and there is no variable `{name}`");
        let hint = Some(format!("write {name}: …"));
        self.err("R4.unknown_name", field.pos, msg, hint);
        true
    }
}

/// What stands behind a `:`.
impl<'a> Checker<'a> {
    /// The body `: e` of a function or literal (R3): its value, or a call where nothing is
    /// returned. In a `void!E` function both can stand there, so the type of `e` decides.
    pub(super) fn gives(&mut self, e: &'a Expr) {
        let want = match (self.frames.last(), self.cur) {
            (Some(fr), _) if fr.ret_open => {
                self.note_gives(e, true);
                return self.ret(Some(e), e.pos);
            }
            (Some(fr), _) => fr.ret,
            (None, Some(id)) => self.fns[id].ret,
            (None, None) => Ty::Err,
        };
        self.note_gives(e, want != Ty::Void);
        if want != Ty::Void {
            if !self.no_value(want) || !self.call_or_result(want, e) {
                self.ret(Some(e), e.pos);
            }
            return;
        }
        let call = match &e.kind {
            ExprKind::Try(x, _) => x,
            _ => e,
        };
        if matches!(call.kind, ExprKind::Call(..) | ExprKind::Missing) {
            return self.call_stmt(e, false);
        }
        self.expr(e);
        self.value_behind_void(e);
    }

    fn value_behind_void(&mut self, e: &Expr) {
        let msg = format!(
            "`{}` is a value, but nothing is returned here: a call or an assignment stands behind this `:`",
            flat(self.text(e))
        );
        self.err("R8.return_void_value", e.pos, msg, None);
    }

    /// `e` behind the `:` of a `void!E` function, if it is a call or a `try`: checked once, and
    /// then its type tells whether it is the result or a statement. `false` for anything else.
    fn call_or_result(&mut self, want: Ty, e: &'a Expr) -> bool {
        if !matches!(
            e.without_parens().kind,
            ExprKind::Call(..) | ExprKind::Try(..)
        ) {
            return false;
        }
        if let Some((t, _)) = self.variant_at(want, e) {
            self.exprs.insert((e.pos.offset, e.end), t);
            return true;
        }
        let before = self.diags.len();
        (self.last_callee, self.last_effect) = (None, None);
        self.place_ty = self.peeled(want);
        let (t, v) = self.expr(e);
        self.note_gives(e, t != Ty::Void);
        match &e.kind {
            _ if t != Ty::Void => {
                let (t, _) = self.settle(want, t, v, e);
                self.exprs.insert((e.pos.offset, e.end), t);
            }
            ExprKind::Paren(_) => self.value_behind_void(e),
            ExprKind::Try(x, _) if !matches!(x.kind, ExprKind::Call(..) | ExprKind::Missing) => {
                self.value_behind_void(e);
            }
            _ => self.unused_call(e, t, before, false),
        }
        true
    }
}

impl<'a> Checker<'a> {
    /// `xs.map(x: value)`, `xs.sort_by(a, b: value)`: read as arguments, but meant as a function
    /// literal whose parameters lack their types.
    pub(super) fn literal_without_types(
        &mut self,
        list: Ty,
        method: &str,
        params: &[Ty],
        args: &[Expr],
    ) -> bool {
        let types: Vec<Ty> = match (method, list, params) {
            ("map", Ty::List(i), _) => vec![self.lists[i as usize]],
            (_, _, [.., Ty::Func(i)]) => self.ftys[*i as usize].1.iter().map(|p| p.0).collect(),
            _ => return false,
        };
        // `two(1, a, b: value)`: the names stand where the last argument belongs
        let first_name = params.len().saturating_sub(1);
        if args.len() <= first_name {
            return false;
        }
        let args = &args[first_name..];
        let mut names = Vec::new();
        for (k, a) in args.iter().enumerate() {
            match &a.kind {
                ExprKind::Ident(n) if k + 1 < args.len() => names.push(n),
                ExprKind::Named(n, _) if k + 1 == args.len() => names.push(n),
                _ => return false,
            }
        }
        let [first, ..] = names[..] else {
            return false;
        };
        if names.len() != types.len() {
            return false;
        }
        let typed: Vec<String> = (types.iter().zip(&names))
            .map(|(t, n)| format!("{} {n}", self.code_ty(*t)))
            .collect();
        let msg = format!("the parameter `{first}` of this function literal has no type");
        let hint = format!("write {}: …", typed.join(", "));
        self.err("R2.literal_param_type", args[0].pos, msg, Some(hint));
        true
    }

    /// `xs.map(T x: value)`: a list at `place` tells the type of the new elements, else the value
    /// does (§4.7).
    pub(super) fn map_short_lit(&mut self, call: &'a Expr, el: Ty, a: &'a Expr, place: Ty) -> Ty {
        let told = match self.peeled(place) {
            Ty::List(i) => self.func_ty(self.lists[i as usize], vec![(el, false)]),
            _ => Ty::Err,
        };
        self.arg_value(call, told, a);
        self.last_callee = None;
        self.last_effect = Some(false);
        if told != Ty::Err {
            let fits = self.exprs.get(&(a.pos.offset, a.end)) == Some(&told);
            return if fits { self.peeled(place) } else { Ty::Err };
        }
        let found = match self.exprs.get(&(a.pos.offset, a.end)) {
            Some(Ty::Func(i)) => self.ftys[*i as usize].0,
            _ => Ty::Err,
        };
        self.hint_at_list_type(call, a);
        let want = self.func_ty(found, vec![(el, false)]);
        let got = self.exprs[&(a.pos.offset, a.end)];
        match found {
            Ty::Err => Ty::Err,
            Ty::Void => {
                self.map_needs_value(want, a);
                Ty::Err
            }
            _ if got != want => {
                self.expect(want, got, a);
                Ty::Err
            }
            _ => self.list(found),
        }
    }
}

impl<'a> Checker<'a> {
    /// `print(xs.map(int x: none))`: the value has no type, so a variable for the whole list
    /// tells it, not one for `none`.
    fn hint_at_list_type(&mut self, call: &Expr, a: &Expr) {
        let ExprKind::FuncLit(l) = &a.kind else {
            return;
        };
        let [Stmt::Return(Some(value), _) | Stmt::Gives(value)] = l.body.stmts.as_slice() else {
            return;
        };
        let example = match &value.without_parens().kind {
            ExprKind::NoneVal => "[]?int",
            ExprKind::ListLit(v) if v.is_empty() => "[][]int",
            ExprKind::MapLit(v) if v.is_empty() => "[]map[str]int",
            _ => return,
        };
        let text = self.text(call);
        let hint =
            format!("declare a variable with the type first, for example {example} xs = {text}");
        let at = value.pos.offset..value.end;
        if let Some(d) = self.diags.last_mut().filter(|d| at.contains(&d.pos.offset)) {
            d.hint = Some(hint);
        }
    }
}

impl<'a> Checker<'a> {
    /// `switch` as a value: the cases of the statement, each with a value like a branch of `if`.
    pub(super) fn switch_value(
        &mut self,
        e: &'a Expr,
        s: &'a ValueSwitch,
        place: Option<(Ty, Site)>,
    ) -> (Ty, Val) {
        let mut ty: Option<Ty> = None;
        self.switch(
            &s.subject,
            &s.cases,
            s.default.as_ref(),
            e.pos,
            &mut |c, vb| {
                c.branch(&mut ty, e, vb, place, "case of switch");
            },
        );
        if ty.is_none() {
            let msg = "no case of this switch gives a value";
            self.err("R15.no_branch_value", e.pos, msg, None);
        }
        (ty.unwrap_or(Ty::Err), Val::Runtime)
    }
}
