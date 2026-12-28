//! The functions of `extern` blocks (R17): what their types may be, and the types of `std.c`.

use super::*;
use crate::files::C_KEY;
use crate::parser::extern_block::C_VALUES;

impl<'a> Checker<'a> {
    /// Checks the declaration `id` if it is from an `extern` block. The C compiler compares it with
    /// the header later (`emit_c::externs`).
    pub(super) fn extern_fn(&mut self, id: usize) {
        let f = self.fns[id].decl;
        if f.header.is_none() {
            return;
        }
        let ret = self.fns[id].ret;
        if ret != Ty::Void && !goes_to_c(ret) {
            let msg = format!(
                "`{}` returns `{}`, which C cannot give",
                f.name,
                self.tn(ret)
            );
            let hint = format!("{C_VALUES}; void if it returns nothing");
            self.err("R17.extern_type", f.ret.pos, msg, Some(hint));
        }
        for (k, p) in f.params.iter().enumerate() {
            if let Some(first) = f.params[..k].iter().find(|q| q.name == p.name) {
                self.already(&p.name, p.pos, first.pos);
            }
            let ty = self.fns[id].params[k].ty;
            if !goes_to_c(ty) {
                let msg = format!("`{}` is `{}`, which cannot go to C", p.name, self.tn(ty));
                self.err("R17.extern_type", p.ty.pos, msg, Some(C_VALUES.into()));
            }
        }
    }

    /// Reports `c.short`: `std.c` has no such type.
    pub(super) fn no_c_type(&mut self, key: &str, pos: Pos) -> bool {
        let Some(name) = key.strip_prefix(C_KEY) else {
            return false;
        };
        let c = self.std_name("c");
        let msg = format!("unknown type `{c}.{name}`");
        let hint = format!("`std.c` has {c}.int, {c}.long and {c}.size");
        self.err("R4.unknown_type", pos, msg, Some(hint));
        true
    }

    /// Does an `extern` block hold the declaration that starts at `at`?
    pub(super) fn is_extern(&self, at: Pos) -> bool {
        let mut fns = self.fns.iter().map(|f| f.decl);
        fns.any(|f| f.header.is_some() && f.ret.pos.offset == at.offset)
    }

    /// `c.int(n)`: a conversion like `u8(n)` (R31).
    pub(super) fn c_conversion(&mut self, e: &'a Expr, name: &str, args: &'a [Expr]) -> (Ty, Val) {
        if is_c_number(name) {
            return self.convert_pure(e, &format!("{C_KEY}{name}"), args);
        }
        for a in args {
            self.rvalue(a);
        }
        let c = self.std_name("c");
        let msg = format!("`{c}` has no function `{name}`");
        let hint = format!("it has the types {c}.int, {c}.long and {c}.size; a C function is declared in an `extern` block and called by its name alone");
        self.err("R4.no_function", e.pos, msg, Some(hint));
        (Ty::Err, Val::Runtime)
    }
}

/// `Ty::Err` was reported before.
fn goes_to_c(t: Ty) -> bool {
    t.is_number() || matches!(t, Ty::Bool | Ty::Err)
}
