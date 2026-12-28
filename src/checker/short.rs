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
