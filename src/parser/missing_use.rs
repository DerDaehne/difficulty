//! Modules a file names without a `use` line (R16): found before parsing, so that `geo.Req r`
//! reads as a declaration although nothing says what `geo` is.

use std::collections::HashSet;

use super::declared_names;
use crate::ast::could_be_variant;
use crate::lexer::{StrPart, Tok, Token};

/// The names that can only be modules without a `use` line.
#[derive(Default)]
pub(super) struct Unbound {
    /// Every name before `.Type`; the parser tells whether a type stands there.
    pub modules: HashSet<String>,
    /// Those with a variant behind the type: `geo.Code.Ok` is an expression, no type.
    pub with_variant: HashSet<String>,
}

/// The names before `.Type` that no `use` line (`bound`) and no declaration of the file explains.
pub(super) fn find(toks: &[Token], bound: &HashSet<String>) -> Unbound {
    let (builtin, _) = declared_names(&[]);
    let mut names = Names::default();
    names.scan(toks);
    let Names {
        mut found,
        declared,
        ..
    } = names;
    // the types of `std.c` are known by name, so `c.Foo` is none of them
    let free = |n: &String| {
        n != "c" && !declared.contains(n) && !bound.contains(n) && !builtin.contains(n)
    };
    found.modules.retain(free);
    found.with_variant.retain(free);
    found
}

/// What the innermost open bracket holds.
#[derive(Clone, Copy, PartialEq)]
enum Inside {
    Fields,
    Braces,
    Other,
}

#[derive(Default)]
struct Names {
    found: Unbound,
    /// A module name only ever stands before a `.`: these stand elsewhere too, as a variable,
    /// parameter, function or type.
    declared: HashSet<String>,
    /// Variables declared as `user.User user`, where the first `user` is still the module.
    after_module: HashSet<String>,
}

impl Names {
    fn scan(&mut self, toks: &[Token]) {
        let mut open = Vec::new();
        let mut opens_struct = false;
        let mut in_use = false;
        for (k, t) in toks.iter().enumerate() {
            match &t.tok {
                Tok::Kw("use") => in_use = true,
                Tok::Nl => in_use = false,
                Tok::Kw("struct") => opens_struct = true,
                Tok::Op("{") if std::mem::take(&mut opens_struct) => open.push(Inside::Fields),
                Tok::Op("{") => open.push(Inside::Braces),
                Tok::Op("(" | "[") => open.push(Inside::Other),
                Tok::Op("}" | ")" | "]") => {
                    open.pop();
                }
                Tok::Str(parts) => parts.iter().for_each(|part| self.scan_part(part)),
                Tok::Ident(n) if !in_use && !follows_dot(toks, k) => {
                    if is_op(toks, k + 1, ".") && !is_receiver(toks, k) {
                        name_before_dot(toks, k, n, &mut self.found);
                    } else if !is_field(toks, k, open.last()) {
                        self.bare(toks, k, n);
                    }
                }
                _ => {}
            }
        }
    }

    fn scan_part(&mut self, part: &StrPart) {
        if let StrPart::Expr(inner) | StrPart::Fmt(inner, _) = part {
            self.scan(inner);
        }
    }

    /// `name` stands at `k` as no module does.
    fn bare(&mut self, toks: &[Token], k: usize, name: &str) {
        if self.declared.contains(name) || self.after_module.contains(name) {
            return;
        }
        let of_module = k > 2 && follows_dot(toks, k - 1) && ident(toks, k - 3) == Some(name);
        match of_module {
            true => self.after_module.insert(name.into()),
            false => self.declared.insert(name.into()),
        };
    }
}

fn name_before_dot(toks: &[Token], k: usize, name: &str, found: &mut Unbound) {
    let Some(member) = ident(toks, k + 2) else {
        return;
    };
    // a type may have a small letter, but `p.x` is mostly a field: only a whole declaration counts
    let declares = ident(toks, k + 3).is_some()
        && matches!(
            tok(toks, k + 4),
            Some(Tok::Op("=" | "," | ")" | "(") | Tok::Kw("in"))
        );
    // `Color.Red` is an enum and its variant
    if could_be_variant(name) || !could_be_variant(member) && !declares {
        return;
    }
    found.modules.insert(name.into());
    let variant = ident(toks, k + 4).filter(|_| is_op(toks, k + 3, "."));
    if could_be_variant(member) && variant.is_some_and(could_be_variant) {
        found.with_variant.insert(name.into());
    }
}

/// A field may have the name of a module: in a `struct`, or before `:` in a literal.
fn is_field(toks: &[Token], k: usize, inside: Option<&Inside>) -> bool {
    let starts = k > 0 && matches!(toks[k - 1].tok, Tok::Op("{" | ",") | Tok::Nl);
    match inside {
        Some(Inside::Fields) => true,
        Some(Inside::Braces) => starts && is_op(toks, k + 1, ":"),
        _ => false,
    }
}

/// `void shape.Draw(`: a method of a type `shape`, not a type `shape.Draw`.
fn is_receiver(toks: &[Token], k: usize) -> bool {
    let after_type = k > 0 && matches!(toks[k - 1].tok, Tok::Ident(_) | Tok::Kw("void"));
    after_type && is_op(toks, k + 3, "(")
}

fn follows_dot(toks: &[Token], k: usize) -> bool {
    k > 0 && is_op(toks, k - 1, ".")
}

fn tok(toks: &[Token], k: usize) -> Option<&Tok> {
    toks.get(k).map(|t| &t.tok)
}

fn is_op(toks: &[Token], k: usize, op: &str) -> bool {
    matches!(tok(toks, k), Some(Tok::Op(o)) if *o == op)
}

fn ident(toks: &[Token], k: usize) -> Option<&str> {
    match tok(toks, k) {
        Some(Tok::Ident(n)) => Some(n),
        _ => None,
    }
}
