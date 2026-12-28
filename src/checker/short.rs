//! The types of the short forms.

use super::*;

impl<'a> Checker<'a> {
    /// `a <= b < c`: every pair is compared as if it stood alone (R9).
    pub(super) fn chain(&mut self, terms: &'a [Expr], ops: &[(&'static str, Pos)]) -> (Ty, Val) {
        let found: Vec<(Ty, Val)> = terms.iter().map(|x| self.expr(x)).collect();
        let mut result = Ty::Bool;
        for (k, (op, opos)) in ops.iter().enumerate() {
            let left = (&terms[k], found[k].0, found[k].1);
            let right = (&terms[k + 1], found[k + 1].0, found[k + 1].1);
            if self.arith(op, op, left, right, *opos).0 == Ty::Err {
                result = Ty::Err;
                break; // the operand between two comparisons is reported once
            }
        }
        (result, Val::Runtime)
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
            (Some(fr), _) => fr.ret,
            (None, Some(id)) => self.fns[id].ret,
            (None, None) => Ty::Err,
        };
        let is_call = match want {
            Ty::Void => true,
            Ty::Res(i) if self.ress[i as usize].0 == Ty::Void => {
                self.quiet(|c| c.expr(e)).0 .0 == Ty::Void
            }
            _ => false,
        };
        if !is_call {
            return self.ret(Some(e), e.pos);
        }
        let call = match &e.kind {
            ExprKind::Try(x, _) => x,
            _ => e,
        };
        if matches!(call.kind, ExprKind::Call(..) | ExprKind::Missing) {
            return self.call_stmt(e, false);
        }
        self.expr(e);
        let msg = format!(
            "`{}` is a value, but nothing is returned here: a call or an assignment stands behind this `:`",
            flat(self.text(e))
        );
        self.err("R8.return_void_value", e.pos, msg, None);
    }
}
