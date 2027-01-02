//! `R12.some_value`: `some x` is only a pattern. As a value it is an error, with a fix where `x`
//! alone is the same value at its place.

use super::*;
use crate::lexer::Tok;

pub(crate) const SOME_VALUE: &str = "R12.some_value";

pub(super) struct SomeValue<'a> {
    whole: &'a Expr,
    value: &'a Expr,
    /// The type of `whole` as the file writes it, which only its own names can tell.
    ty: String,
    /// A free name for a variable that holds the value.
    name: String,
    plain: Option<Plain>,
}

/// Where `x` alone is the value of `some x`.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Plain {
    Target,
    Operand,
    /// At a place with an `f64`, where the whole numbers in `x` calculate as `f64` without `some`.
    AsFloat,
}

fn span(e: &Expr) -> (u32, u32) {
    (e.pos.offset, e.end)
}

impl<'a> Checker<'a> {
    pub(super) fn note_some(&mut self, whole: &'a Expr, value: &'a Expr, ty: Ty) {
        if !self.in_copy(whole) {
            let some = SomeValue {
                whole,
                value,
                ty: self.code_ty(ty),
                name: self.unused_name("n"),
                plain: None,
            };
            self.some_values.insert(span(whole), some);
        }
    }

    /// `some x` fits its place `want`: notes whether `x` alone is the same value there.
    pub(super) fn note_plain(&mut self, want: Ty, whole: &Expr, plain: Plain) {
        let optional = match want {
            Ty::Res(i) => self.ress[i as usize].0,
            t => t,
        };
        let Ty::Opt(i) = optional else { return };
        let inner = self.opts[i as usize];
        let has_float = self.has_float(inner);
        if let Some(some) = self.some_values.get_mut(&span(whole)) {
            // in `??T` and `?(T|E)` a plain `none` is another level
            let nested = matches!(
                some.value.without_parens().kind,
                ExprKind::NoneVal | ExprKind::ErrVal(_) | ExprKind::SomeVal(_)
            );
            let plain = match has_float && forms::computes_ints(some.value) {
                true => Plain::AsFloat,
                false => plain,
            };
            some.plain = (!nested).then_some(plain);
        }
    }

    /// `x == some 3` is `x == 3`, unless the other operand takes its type from the `some`.
    pub(super) fn note_plain_operands(&mut self, l: &'a Expr, r: &'a Expr) {
        for (e, other) in [(l, r), (r, l)] {
            let some = e.without_parens();
            if !matches!(some.kind, ExprKind::SomeVal(_)) {
                continue;
            }
            let ty = self.exprs.get(&span(some)).copied().unwrap_or(Ty::Err);
            if self.types_from_other_operand(other) && self.quiet(|c| c.expr(other)).0 .0 != ty {
                self.keep_some(some, false);
            }
            self.note_plain(ty, some, Plain::Operand);
        }
    }

    /// The driver reports them, as only a program without other errors gets them.
    pub(super) fn report_some_values(&mut self) {
        for some in std::mem::take(&mut self.some_values).into_values() {
            let plain = some.plain.filter(|_| !self.forms.keeps(some.whole));
            let d = self.some_value(&some, plain);
            self.hints.push(d);
        }
    }

    fn some_value(&self, some: &SomeValue, plain: Option<Plain>) -> Diag {
        let (e, x) = (some.whole, some.value);
        let msg = format!(
            "`{}` is used as a value, but `some` works only in a case of a switch",
            flat(self.text(e))
        );
        let d = Diag::new(SOME_VALUE, e.pos, msg);
        let Some(plain) = plain else {
            let (ty, value) = (&some.ty, flat(self.text(x)));
            return d.hint(format!(
                "declare a variable with the type first and use it here: {ty} {} = {value}",
                some.name
            ));
        };
        let value = match plain {
            Plain::Target | Plain::AsFloat => self.text(x).to_string(),
            Plain::Operand => self.operand_text(x),
        };
        let line = self.line_replaced(e.pos.offset, e.end, &value);
        if plain == Plain::AsFloat {
            return d.hint(format!(
                "write the value itself, which calculates as f64: {line}"
            ));
        }
        let d = d.hint(format!("write the value itself: {line}"));
        if !self.needs_its_parentheses(e, x) {
            return d.fix(e.pos.offset, e.end, value);
        }
        let behind = self
            .text(e)
            .trim_start_matches("some")
            .trim_start_matches(' ');
        d.fix(e.pos.offset, e.end - behind.len() as u32, String::new())
    }

    /// A comment beside `x`, or a line break in it, which would end the statement.
    fn needs_its_parentheses(&self, e: &Expr, x: &Expr) -> bool {
        let around = [
            self.span(e.pos.offset, x.pos.offset),
            self.span(x.end, e.end),
        ];
        around.iter().any(|s| s.contains("//")) || breaks_the_line(self.text(x))
    }
}

/// A line break outside brackets, which ends a statement; one in a raw string does not.
fn breaks_the_line(text: &str) -> bool {
    let mut depth = 0;
    crate::lexer::lex(text).0.iter().any(|t| {
        match t.tok {
            Tok::Op("(" | "[" | "{") => depth += 1,
            Tok::Op(")" | "]" | "}") => depth -= 1,
            _ => {}
        }
        t.tok == Tok::Nl && depth == 0 && (t.pos.offset as usize) < text.len()
    })
}
