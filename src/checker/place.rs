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

impl<'a> Checker<'a> {
    pub(super) fn none_hint(&self, want: Ty, site: Site) -> Option<String> {
        let (ok, error) = match want {
            Ty::Res(i) => {
                let (ok, error) = self.ress[i as usize];
                (ok, Some(error))
            }
            _ => (want, None),
        };
        match site {
            Site::Decl(name) => Some(format!("declare it as ?{} {name}", self.tn(ok))),
            Site::Return => {
                let other = if ok == Ty::Void {
                    Some("write return without a value".to_string())
                } else {
                    self.retype(&format!("?{}", self.tn(ok)), false)
                };
                let Some(e) = error else {
                    return other;
                };
                let e = self.tn(e);
                let article = if e.starts_with(['a', 'e', 'i', 'o']) {
                    "an"
                } else {
                    "a"
                };
                let give = format!("return err(…) with {article} {e}");
                Some(match other {
                    Some(other) => format!("{give}, or {other}"),
                    None => give,
                })
            }
            Site::Compare | Site::Value => None,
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
                let retype = result.and_then(|t| self.retype(&t, false));
                if !optional {
                    return retype;
                }
                Some(match retype {
                    Some(retype) => format!("return none, or {retype}"),
                    None => "return none".to_string(),
                })
            }
            Site::Value if optional => {
                Some(format!("write none; a {} holds no error", self.tn(want)))
            }
            Site::Compare | Site::Value => None,
        }
    }

    /// `ok!error`, if that can be written: after `!` stands no `?T`, no result and no function.
    fn result_of(&self, ok: Ty, error: Ty) -> Option<String> {
        let unwritable = matches!(
            error,
            Ty::Opt(_) | Ty::Res(_) | Ty::Func(_) | Ty::Void | Ty::Err
        );
        (!unwritable).then(|| format!("{}!{}", self.tn(ok), self.tn(error)))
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
                let result = self.result_of(Ty::Void, et);
                let hint = result.and_then(|t| self.retype(&t, true));
                let msg = "`err(…)` needs a place of type T!E";
                self.err("R12.err_place", e.pos, msg, hint);
                true
            }
            _ => false,
        }
    }
}
