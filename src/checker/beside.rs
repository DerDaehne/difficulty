//! Literals beside other values: next to an `f64` they compute in `f64` (R8).

use super::*;

impl<'a> Checker<'a> {
    /// Values that share one type. One made of literals only is checked last, as it takes its
    /// type from the others: the first that is no literal, else a float literal among them.
    pub(super) fn side_by_side(
        &mut self,
        items: &[&'a Expr],
        check: impl Fn(&mut Self, &'a Expr) -> (Ty, Val),
    ) -> Vec<(Ty, Val)> {
        let mut told = None;
        let mut float_literal = false;
        let mut found = Vec::with_capacity(items.len());
        for &x in items {
            if lit_only(x) {
                float_literal |= holds_float(x);
                found.push(None);
                continue;
            }
            let value = check(self, x);
            float_literal |= value.0 == Ty::FloatLit;
            told = told.or(Some(value.0).filter(|t| !t.is_lit() && *t != Ty::Err));
            found.push(Some(value));
        }
        let as_float = told.map_or(float_literal, |t| self.peeled(t).is_float())
            && items.iter().any(|x| lit_only(x) && forms::computes_ints(x));
        let saved = self.lit_float;
        self.lit_float |= as_float;
        let all = (found.into_iter().zip(items))
            .map(|(value, &x)| value.unwrap_or_else(|| check(self, x)))
            .collect();
        self.lit_float = saved;
        all
    }

    /// The right side of `x += e` for an `x` of type `want`.
    pub(super) fn beside(&mut self, want: Ty, e: &'a Expr) -> (Ty, Val) {
        let saved = self.lit_float;
        self.lit_float |= want.is_float() && lit_only(e);
        let found = self.expr(e);
        self.lit_float = saved;
        found
    }
}

fn holds_float(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Float(_) => true,
        ExprKind::Paren(x) | ExprKind::Unary(_, x) => holds_float(x),
        ExprKind::Binary(_, l, r, _) => holds_float(r) || holds_float(l),
        _ => false,
    }
}
