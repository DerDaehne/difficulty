//! Hints where a value may be missing (`?T`, `T|E`) and a `T` is needed (R8, R9, R31).

use super::{Checker, Ty, Val};
use crate::ast::{Expr, ExprKind};

/// Where the checked code stands, as far as `try` cares (R12).
pub(super) enum Around {
    Test,
    /// The return type of the function or literal; unknown after its own error.
    Returns(Ty),
    Nowhere,
}

/// How `try` can be written for a value here.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Try {
    Plain,
    /// `try x or …`: the function has another error type.
    Or,
    Invalid,
}

#[derive(Clone, Copy)]
pub(super) enum Unwrap {
    Try,
    Fallback,
}

impl<'a> Checker<'a> {
    pub(super) fn around(&self) -> Around {
        if self.in_test && self.frames.is_empty() {
            return Around::Test;
        }
        let lit = self.frames.last().map(|f| f.ret);
        match lit.or_else(|| self.cur.map(|id| self.fns[id].ret)) {
            Some(ret) => Around::Returns(ret),
            None => Around::Nowhere,
        }
    }

    pub(super) fn try_fit(&self, xt: Ty) -> Try {
        let ret = match self.around() {
            Around::Test => return Try::Plain,
            Around::Returns(ret) => ret,
            Around::Nowhere => return Try::Invalid,
        };
        match (ret, xt) {
            (Ty::Res(r), Ty::Res(x)) if self.ress[r as usize].1 == self.ress[x as usize].1 => {
                Try::Plain
            }
            (Ty::Res(_), Ty::Res(_) | Ty::Opt(_)) => Try::Or,
            (Ty::Opt(_), Ty::Opt(_)) => Try::Plain,
            _ => Try::Invalid,
        }
    }

    /// The text of `e`, in parentheses if a prefix or `??` would take only a part of it.
    pub(super) fn operand_text(&self, e: &Expr) -> String {
        match e.kind {
            ExprKind::Binary(..)
            | ExprKind::Unary(..)
            | ExprKind::Try(..)
            | ExprKind::IfExpr(..)
            | ExprKind::SwitchExpr(_) => format!("({})", self.text(e)),
            _ => self.text(e).to_string(),
        }
    }

    /// `e` of type `t` with its value taken out; `whole` if nothing around it binds tighter.
    pub(super) fn unwrapped(&self, how: Unwrap, e: &Expr, t: Ty, whole: bool) -> String {
        if self.inner(t).is_none() {
            return self.text(e).to_string();
        }
        let x = self.operand_text(e);
        let form = match how {
            Unwrap::Fallback => format!("{x} ?? …"),
            Unwrap::Try if self.try_fit(t) == Try::Or => format!("try {x} or …"),
            Unwrap::Try => return format!("try {x}"),
        };
        if whole {
            form
        } else {
            format!("({form})")
        }
    }

    /// The hint for operands of which some may be missing; `write` puts the line together.
    pub(super) fn missing_hint(&self, types: &[Ty], write: impl Fn(Unwrap) -> String) -> String {
        let mut wrapped = types.iter().filter(|&&t| self.inner(t).is_some());
        let fallback = write(Unwrap::Fallback);
        let tried = wrapped
            .all(|&t| self.try_fit(t) != Try::Invalid)
            .then(|| format!("{}, or ", write(Unwrap::Try)));
        let tried = tried.unwrap_or_default();
        format!("a value may be missing: {tried}{fallback}, or switch")
    }

    /// The hint for a value `e` of type `got` where `want` is needed: a plain type, or a `?T`
    /// for a `T|E`.
    pub(super) fn missing_value(&self, want: Ty, got: Ty, e: &Expr) -> Option<String> {
        let inner = self.inner(got)?;
        let takes_value =
            self.inner(want).is_none() || matches!((want, got), (Ty::Opt(_), Ty::Res(_)));
        let fits = takes_value && self.fits_place(want, inner);
        fits.then(|| self.missing_hint(&[got], |how| self.unwrapped(how, e, got, true)))
    }

    /// The hint for a condition of type `t` in `ctx` (`if`, `!`, `&&`, `assert`, …).
    pub(super) fn missing_condition(&self, t: Ty, ctx: &str, e: &Expr) -> Option<String> {
        let inner = self.inner(t)?;
        let x = self.operand_text(e);
        if inner == Ty::Bool {
            let none = match t {
                Ty::Opt(_) => "none",
                _ => "an error",
            };
            let form = match ctx {
                "!" => format!("!({x} ?? false)"),
                "&&" | "||" => format!("({x} ?? false)"),
                _ => format!("{x} ?? false"),
            };
            return Some(format!("if {none} counts as false: {form}"));
        }
        if matches!(t, Ty::Opt(_)) {
            let op = if ctx == "!" { "==" } else { "!=" };
            return Some(format!("test for a value: {x} {op} none"));
        }
        self.switch_over(t)
    }

    /// The hint to take a `T|E` apart; a `void|E` has no value to look at.
    pub(super) fn switch_over(&self, t: Ty) -> Option<String> {
        let name = self.tn(t);
        let article = if name.starts_with(['a', 'e', 'i', 'o', 'u']) {
            "an"
        } else {
            "a"
        };
        (self.inner(t) != Some(Ty::Void))
            .then(|| format!("use switch: {article} {name} has the cases ok(n) and err(e)"))
    }

    /// Would `op` work on the two operands if each had its value? A literal takes the number
    /// type of the other side.
    pub(super) fn fits_unwrapped(
        &self,
        op: &str,
        (lt, lv, l_lit): (Ty, Val, bool),
        (rt, rv, r_lit): (Ty, Val, bool),
    ) -> bool {
        if self.inner(lt).is_none() && self.inner(rt).is_none() {
            return false;
        }
        let (a, b) = (self.inner(lt).unwrap_or(lt), self.inner(rt).unwrap_or(rt));
        let takes = |t: Ty, v: Val| match v {
            Val::Int(n) => t.is_float() || t.range().is_some_and(|(lo, hi)| (lo..=hi).contains(&n)),
            _ => t.is_float(),
        };
        let a = if l_lit && takes(b, lv) { b } else { a };
        let b = if r_lit && takes(a, rv) { a } else { b };
        self.op_result(op, a, b).is_some()
    }

    /// The line `l op r` with the values taken out (`x += y`, `x.wrap_add(y)`).
    pub(super) fn missing_binary(
        &self,
        op: &str,
        shown: &str,
        (l, lt): (&Expr, Ty),
        (r, rt): (&Expr, Ty),
    ) -> Option<String> {
        let compound = shown != op;
        let method = op.starts_with("wrap_");
        // neither a compound place nor a method receiver can be unwrapped in the same line
        if (compound || method) && self.inner(lt).is_some() {
            return None;
        }
        Some(self.missing_hint(&[lt, rt], |how| {
            let right = self.unwrapped(how, r, rt, compound || method);
            let left = self.unwrapped(how, l, lt, false);
            if method {
                format!("{left}.{op}({right})")
            } else {
                format!("{left} {shown} {right}")
            }
        }))
    }

    /// `rune - rune` has one meaning, so `dif fix` writes it; not over a comment.
    pub(super) fn rune_fix(
        &self,
        shown: &str,
        (l, lt): (&Expr, Ty),
        (r, rt): (&Expr, Ty),
    ) -> Option<String> {
        let between = self.span(l.end, r.pos.offset);
        let subtracts = shown == "-" && lt == Ty::Rune && rt == Ty::Rune;
        (subtracts && !between.contains("//"))
            .then(|| format!("int({}) - int({})", self.text(l), self.text(r)))
    }

    /// The hint for two `rune`, or a `rune` and an `int`, that are calculated or compared.
    pub(super) fn rune_hint(
        &self,
        op: &str,
        (l, lt): (&Expr, Ty),
        (r, rt): (&Expr, Ty),
    ) -> Option<String> {
        let (a, b) = (self.text(l), self.text(r));
        let compared = matches!(op, "==" | "!=" | "<" | "<=" | ">" | ">=");
        match (lt, rt) {
            (Ty::Rune, Ty::Rune) if op == "-" => Some(format!("int({a}) - int({b})")),
            (Ty::Rune, Ty::Rune) if op == "+" && interpolatable(a) && interpolatable(b) => Some(
                format!("\"{{{a}}}{{{b}}}\" for text, int({a}) + int({b}) for a number"),
            ),
            (Ty::Int, Ty::Rune) if op == "-" => Some(format!("{a} - int({b})")),
            (Ty::Int, Ty::Rune) if op == "+" => Some(format!("rune({a} + int({b}))")),
            (Ty::Rune, Ty::Str) if compared => Some(format!("str({a}) {op} {b}")),
            (Ty::Str, Ty::Rune) if compared => Some(format!("{a} {op} str({b})")),
            (Ty::Rune, Ty::Int) if compared => Some(format!("int({a}) {op} {b}")),
            (Ty::Int, Ty::Rune) if compared => Some(format!("{a} {op} int({b})")),
            _ => None,
        }
    }
}

/// Can the text of an expression stand between `{` and `}` in a string (§1.4)?
pub(super) fn interpolatable(text: &str) -> bool {
    !text.contains(['"', '`', '{', '}', '\n'])
}
