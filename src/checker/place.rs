//! Hints for `none` and `err(…)` where their type does not fit (R12).

use super::lit::Spot;
use super::*;

fn article(ty: &str) -> &'static str {
    match ty.starts_with(|c: char| "aeiouAEIOU".contains(c)) {
        true => "an",
        false => "a",
    }
}

/// Where a value stands, which decides what can be written there instead.
#[derive(Clone, Copy)]
pub(super) enum Site<'s> {
    /// The value of the variable with this name, in its declaration.
    Decl(&'s str),
    /// The value of a `return`.
    Return,
    /// The other operand of `==` or `!=`: another value there is another comparison.
    Compare,
    Value,
}

impl<'s> Site<'s> {
    pub(super) fn decl(self) -> Option<&'s str> {
        match self {
            Site::Decl(name) => Some(name),
            _ => None,
        }
    }
}

/// What the `return`s of one body give, or the branches of one declaration. A hint that changes
/// the type of the place has to fit all of them, so it is written once all are checked.
#[derive(Default)]
pub(super) struct Given {
    none: bool,
    /// The error types of the `err(…)`, each once.
    errors: Vec<Ty>,
    /// The messages that wait until all are checked: offset, type of the place, and the
    /// error type for `err(…)`, `None` for `none`.
    waiting: Vec<(u32, Ty, Option<Ty>)>,
}

impl<'a> Checker<'a> {
    fn given(&mut self, site: Site) -> Option<&mut Given> {
        match site {
            Site::Return => Some(&mut self.returns),
            Site::Decl(_) => Some(&mut self.declared),
            Site::Compare | Site::Value => None,
        }
    }

    pub(super) fn note_none(&mut self, site: Site) {
        if let Some(given) = self.given(site) {
            given.none = true;
        }
    }

    pub(super) fn note_error(&mut self, site: Site, et: Ty) {
        if let Some(given) = self.given(site) {
            if et != Ty::Err && !given.errors.contains(&et) {
                given.errors.push(et);
            }
        }
    }

    pub(super) fn wait_for_all(&mut self, site: Site, e: &Expr, want: Ty, error: Option<Ty>) {
        if let Some(et) = error {
            self.note_error(site, et);
        }
        if let Some(given) = self.given(site) {
            given.waiting.push((e.pos.offset, want, error));
        }
    }

    /// All values for the place are checked: writes the waiting hints.
    pub(super) fn write_hints(&mut self, site: Site) {
        let waiting = (self.given(site)).map(|g| std::mem::take(&mut g.waiting));
        for (offset, want, error) in waiting.unwrap_or_default() {
            let hint = match error {
                Some(et) => self.err_hint(want, et, site),
                None if want == Ty::Void => continue,
                None => self.none_hint(want, site),
            };
            let message = self.diags.iter_mut().find(|d| {
                d.pos.offset == offset
                    && matches!(
                        d.id,
                        "R8.type_mismatch" | "R12.err_place" | "R12.none_place"
                    )
            });
            if let Some(d) = message {
                d.hint = hint;
            }
        }
    }

    pub(super) fn none_hint(&self, want: Ty, site: Site) -> Option<String> {
        let (ok, error) = match want {
            Ty::Res(i) => {
                let (ok, error) = self.ress[i as usize];
                (ok, Some(error))
            }
            _ => (want, None),
        };
        match site {
            Site::Decl(name) => {
                // an `err(…)` in another branch needs its `|E` to stay
                let ty = match self.declared.errors[..] {
                    [] => Some(self.optional(ok)),
                    [et] => self.optional_result(ok, et),
                    _ => None,
                };
                ty.map(|t| format!("declare it as {t} {name}"))
            }
            Site::Return => {
                // an `err(…)` elsewhere in the body needs its `|E` to stay
                let other = match self.returns.errors[..] {
                    _ if ok == Ty::Void => Some("write return without a value".to_string()),
                    [et] => {
                        let both =
                            (self.optional_result(ok, et)).unwrap_or_else(|| self.optional(ok));
                        self.retype(&both, false)
                    }
                    _ => self.retype(&self.optional(ok), false),
                };
                let Some(e) = error else {
                    return other.or_else(|| self.value_for_literal(want));
                };
                let e = self.code_ty(e);
                let give = format!("return err(…) with {} {e}", article(&e));
                Some(match other {
                    Some(other) => format!("{give}, or {other}"),
                    None => give,
                })
            }
            Site::Compare => error.and_then(|_| self.switch_over(want)),
            Site::Value => None,
        }
    }

    /// The hint for `err(…)` with an error of type `et` at a place that holds none.
    pub(super) fn err_hint(&self, want: Ty, et: Ty, site: Site) -> Option<String> {
        let (ok, optional) = match want {
            Ty::Opt(i) => (self.opts[i as usize], true),
            _ => (want, false),
        };
        let result = self.result_of(ok, et);
        match site {
            Site::Decl(name) => {
                // a `none` in another branch needs the `?`
                let result = match self.declared.errors.len() {
                    0 | 1 if self.declared.none => self.optional_result(ok, et),
                    0 | 1 => result,
                    _ => None,
                };
                let declare = result.map(|t| format!("declare it as {t} {name}"));
                if !optional {
                    return declare;
                }
                Some(match declare {
                    Some(declare) => format!("write none, or {declare}"),
                    None => "write none".to_string(),
                })
            }
            Site::Return => {
                // one return type serves one error type; a `none` elsewhere needs the `?`
                let result = match self.returns.errors.len() {
                    0 | 1 if self.returns.none && want != Ty::Void => self.optional_result(ok, et),
                    0 | 1 => result,
                    _ => None,
                };
                let retype = result.and_then(|t| self.retype(&t, want == Ty::Void));
                if !optional {
                    return retype.or_else(|| self.value_for_literal(want));
                }
                Some(match retype {
                    Some(retype) => format!("return none, or {retype}"),
                    None => "return none".to_string(),
                })
            }
            Site::Value if optional => Some(format!(
                "write none; a {} holds no error",
                self.code_ty(want)
            )),
            Site::Compare | Site::Value => None,
        }
    }

    /// `?T`; a function type and a `T|E` stand in parentheses there.
    pub(super) fn optional(&self, t: Ty) -> String {
        match t {
            Ty::Func(_) | Ty::Res(_) => format!("?({})", self.code_ty(t)),
            _ => format!("?{}", self.code_ty(t)),
        }
    }

    /// `?ok|error`, if that can be written.
    fn optional_result(&self, ok: Ty, error: Ty) -> Option<String> {
        let result = self.result_of(ok, error)?;
        Some(format!("?{result}"))
    }

    /// `ok|error`, if that can be written: after `|` stands no `?T`, no result and no function.
    pub(super) fn result_of(&self, ok: Ty, error: Ty) -> Option<String> {
        if let Ty::Res(i) = ok {
            // only one `!` can be written: the result itself, if it has this error
            return (self.ress[i as usize].1 == error).then(|| self.code_ty(ok));
        }
        let unwritable = matches!(ok, Ty::Func(_))
            || matches!(
                error,
                Ty::Opt(_) | Ty::Res(_) | Ty::Func(_) | Ty::Void | Ty::Err
            );
        (!unwritable).then(|| format!("{}|{}", self.code_ty(ok), self.code_ty(error)))
    }

    /// "change the return type of … to `ty`"; `main` can only return nothing or `void|E`. The
    /// type of a literal is written at its place.
    fn retype(&self, ty: &str, is_void: bool) -> Option<String> {
        if let Some(literal) = self.frames.last() {
            return self.retype_at_place(literal, ty);
        }
        let name = self.fn_name(self.cur?);
        if name == "main" && !is_void {
            return None;
        }
        Some(format!("change the return type of `{name}` to {ty}"))
    }

    fn retype_at_place(&self, literal: &LitFrame, ty: &str) -> Option<String> {
        let list = match ty.contains('|') {
            true => format!("[]({ty})"),
            false => format!("[]{ty}"),
        };
        match literal.spot {
            Spot::Variable(name, place) => {
                let whole = self.code_ty(place);
                let parameters = whole.strip_prefix(&self.code_ty(literal.ret))?;
                Some(format!("declare `{name}` as {ty}{parameters} {name}"))
            }
            Spot::MapInto(name) => Some(format!("declare `{name}` as {list} {name}")),
            Spot::Map => Some(format!(
                "put the list into a variable with its type: {list} list = …"
            )),
            Spot::Fixed => None,
        }
    }

    /// The value to return from a literal whose place has a type that cannot change here.
    fn value_for_literal(&self, want: Ty) -> Option<String> {
        self.frames.last()?;
        match want {
            Ty::Err => None,
            Ty::Void => Some("write return without a value".to_string()),
            _ => {
                let ty = self.code_ty(want);
                Some(format!(
                    "the place of the literal asks for {ty}: return {} {ty}",
                    article(&ty)
                ))
            }
        }
    }

    /// `return none` or `return err(…)` where nothing is returned: one message with the way
    /// out. False for any other value.
    pub(super) fn no_result(&mut self, e: &'a Expr) -> bool {
        match &e.kind {
            ExprKind::Paren(x) => self.no_result(x),
            ExprKind::NoneVal => {
                self.uses_2b = true;
                let msg = "`none` is returned, but this function returns nothing";
                let hint = "write return without a value".to_string();
                self.err("R12.none_place", e.pos, msg, Some(hint));
                true
            }
            ExprKind::ErrVal(x) => {
                self.uses_2b = true;
                let (et, _) = self.rvalue(x);
                let msg = format!(
                    "`{}` is returned, but this function returns nothing",
                    flat(self.text(e))
                );
                self.err("R12.err_place", e.pos, msg, None);
                self.wait_for_all(Site::Return, e, Ty::Void, Some(et));
                true
            }
            _ => false,
        }
    }
}
