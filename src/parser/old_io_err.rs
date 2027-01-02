//! `io.IoErr`, the name of the error type of `std.io` up to 0.3 (§4.6).

use std::collections::HashSet;

use super::std_names;
use crate::diag::Diag;
use crate::lexer::{StrPart, Tok, Token};

const OLD: &str = "IoErr";
const NEW: &str = "Err";

/// One error for each `io.IoErr`, under every name `use` gives `std.io`.
pub(crate) fn errors(toks: &[Token]) -> Vec<Diag> {
    let (_, io_names, _) = std_names(toks);
    let mut diags = Vec::new();
    if !io_names.is_empty() {
        find(toks, &io_names, &mut diags);
    }
    diags
}

fn find(toks: &[Token], io_names: &HashSet<String>, diags: &mut Vec<Diag>) {
    for k in 0..toks.len() {
        if let Tok::Str(parts) = &toks[k].tok {
            for part in parts {
                if let StrPart::Expr(inner) | StrPart::Fmt(inner, _) = part {
                    find(inner, io_names, diags);
                }
            }
        }
        let Some([module, dot, name]) = toks.get(k..k + 3) else {
            continue;
        };
        let (Tok::Ident(module), Tok::Ident(old)) = (&module.tok, &name.tok) else {
            continue;
        };
        if old == OLD && dot.tok == Tok::Op(".") && io_names.contains(module) {
            let msg = format!(
                "the error type of `std.io` is called `{module}.{NEW}`, not `{module}.{OLD}`"
            );
            let d = Diag::new("R16.io_err", name.pos, msg).hint(format!("{module}.{NEW}"));
            diags.push(d.fix(name.pos.offset, name.end, NEW));
        }
    }
}
