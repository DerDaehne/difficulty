//! Hints for `none` and `err(…)` where their type does not fit (R12).

use super::*;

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

/// What the `return`s of one body give. A hint that changes the return type has to fit all of
/// them, so it is written once the body is checked.
#[derive(Default)]
pub(super) struct Returns {
    none: bool,
    /// The error types of the `return err(…)`, each once.
    errors: Vec<Ty>,
    /// The messages that wait for the end of the body: offset, type of the place, and the
    /// error type for `err(…)`, `None` for `none`.
    waiting: Vec<(u32, Ty, Option<Ty>)>,
}

impl<'a> Checker<'a> {
    pub(super) fn note_none(&mut self, site: Site) {
        self.returns.none |= matches!(site, Site::Return);
    }

    pub(super) fn note_error(&mut self, site: Site, et: Ty) {
        if matches!(site, Site::Return) && et != Ty::Err && !self.returns.errors.contains(&et) {
            self.returns.errors.push(et);
        }
    }

    pub(super) fn wait_for_body(&mut self, site: Site, e: &Expr, want: Ty, error: Option<Ty>) {
        if let Some(et) = error {
            self.note_error(site, et);
        }
        if matches!(site, Site::Return) {
            self.returns.waiting.push((e.pos.offset, want, error));
        }
    }

    /// The body is checked: writes the waiting hints and goes back to the outer body.
    pub(super) fn hint_returns(&mut self, outer: Returns) {
        for (offset, want, error) in std::mem::take(&mut self.returns.waiting) {
            let hint = match error {
                Some(et) => self.err_hint(want, et, Site::Return),
                None if want == Ty::Void => continue,
                None => self.none_hint(want, Site::Return),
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
        self.returns = outer;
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
            Site::Decl(name) => Some(format!("declare it as {} {name}", self.optional(ok))),
            Site::Return => {
                // an `err(…)` elsewhere in the body needs its `!E` to stay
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
                    return other;
                };
                let e = self.code_ty(e);
                let vowel = |c: char| "aeiouAEIOU".contains(c);
                let article = if e.starts_with(vowel) { "an" } else { "a" };
                let give = format!("return err(…) with {article} {e}");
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
                    return retype;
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

    /// `?T`; a function type and a `T!E` stand in parentheses there.
    pub(super) fn optional(&self, t: Ty) -> String {
        match t {
            Ty::Func(_) | Ty::Res(_) => format!("?({})", self.code_ty(t)),
            _ => format!("?{}", self.code_ty(t)),
        }
    }

    /// `?ok!error`, if that can be written.
    fn optional_result(&self, ok: Ty, error: Ty) -> Option<String> {
        let result = self.result_of(ok, error)?;
        Some(format!("?{result}"))
    }

    /// `ok!error`, if that can be written: after `!` stands no `?T`, no result and no function.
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
        (!unwritable).then(|| format!("{}!{}", self.code_ty(ok), self.code_ty(error)))
    }

    /// "change the return type of … to `ty`"; `main` can only return nothing or `void!E`.
    fn retype(&self, ty: &str, is_void: bool) -> Option<String> {
        let who = match self.cur {
            _ if !self.frames.is_empty() => "the literal".to_string(),
            Some(id) => {
                let name = self.fn_name(id);
                if name == "main" && !is_void {
                    return None;
                }
                format!("`{name}`")
            }
            None => return None,
        };
        Some(format!("change the return type of {who} to {ty}"))
    }

    /// `return none` or `return err(…)` where nothing is returned: one message with the way
    /// out. False for any other value.
    pub(super) fn no_result(&mut self, e: &'a Expr) -> bool {
        match &e.kind {
            ExprKind::Paren(x) => self.no_result(x),
            ExprKind::NoneVal => {
                self.uses_2b = true;
                let msg = "`none` needs a place of type ?T";
                let hint = "write return without a value".to_string();
                self.err("R12.none_place", e.pos, msg, Some(hint));
                true
            }
            ExprKind::ErrVal(x) => {
                self.uses_2b = true;
                let (et, _) = self.rvalue(x);
                let msg = "`err(…)` needs a place of type T!E";
                self.err("R12.err_place", e.pos, msg, None);
                self.wait_for_body(Site::Return, e, Ty::Void, Some(et));
                true
            }
            _ => false,
        }
    }
}
