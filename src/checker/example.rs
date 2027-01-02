//! Which function a wrong call means, so that the message can show an example of it (R18).

use crate::ast::{Expr, ExprKind};
use crate::diag::{Example, Pos};

use super::Checker;

impl Checker<'_> {
    /// The first message since `since` about number or type of the arguments of `e` notes the
    /// function declared at `of`.
    pub(super) fn wrong_call(&mut self, since: usize, e: &Expr, args: &[Expr], of: Pos) {
        let ExprKind::Call(callee, _) = &e.kind else {
            return;
        };
        let mut values = Vec::new();
        args.iter().for_each(|a| values_of(a, &mut values));
        let places: Vec<Pos> = (values.iter())
            .map(|v| *self.name_pos.get(&(v.pos.offset, v.end)).unwrap_or(&v.pos))
            .collect();
        let of = self.off(of.offset) as u32;
        let code = self.text(callee).to_string();
        let found = self.diags[since..].iter_mut().find(|d| match d.id {
            "R8.arg_count" => d.pos == e.pos,
            "R8.type_mismatch" | "R27.infer_conflict" => places.contains(&d.pos),
            _ => false,
        });
        if let Some(d) = found {
            d.example
                .get_or_insert_with(|| Box::new(Example { of, code }));
        }
    }
}

/// The values that an argument hands to the function itself: not those inside a call of its own.
fn values_of<'e>(a: &'e Expr, out: &mut Vec<&'e Expr>) {
    out.push(a);
    match &a.kind {
        ExprKind::Named(_, x) | ExprKind::Paren(x) | ExprKind::Mut(x) => values_of(x, out),
        ExprKind::ListLit(xs) => xs.iter().for_each(|x| values_of(x, out)),
        _ => {}
    }
}
