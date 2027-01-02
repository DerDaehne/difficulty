//! `R4.local_const`: `const` stands only outside of functions. The fix makes a variable of it,
//! but not where a calculation is valid only because the compiler knows the value.

use super::*;

pub(crate) const LOCAL_CONST: &str = "R4.local_const";

/// The consts inside functions, by the offset of their name.
#[derive(Default)]
pub(super) struct LocalConsts<'a> {
    found: BTreeMap<u32, LocalConst<'a>>,
    /// The offset of a use and of the const it means.
    uses: Vec<(u32, u32)>,
}

struct LocalConst<'a> {
    decl: &'a VarDecl,
    in_test: bool,
    /// A calculation with it leaves its type on the way, which stops a running program.
    exact: bool,
}

impl<'a> LocalConsts<'a> {
    pub(super) fn used(&mut self, at: Pos, decl: Pos) {
        self.uses.push((at.offset, decl.offset));
    }

    /// The consts used in this part of the text calculate beyond their type, and so do those
    /// their own values are made of.
    fn mark_exact(&mut self, from: u32, to: u32) {
        let mut parts = vec![(from, to)];
        while let Some((from, to)) = parts.pop() {
            let inside = self.uses.iter().filter(|(at, _)| (from..to).contains(at));
            for (_, decl) in inside {
                if let Some(c) = self.found.get_mut(decl).filter(|c| !c.exact) {
                    c.exact = true;
                    parts.push((c.decl.value.pos.offset, c.decl.value.end));
                }
            }
        }
    }
}

impl<'a> Checker<'a> {
    pub(super) fn note_local_const(&mut self, decl: &'a VarDecl) {
        let at = decl.pos.offset;
        if !decl.is_const || at >= self.stride {
            return;
        }
        let in_test = self.in_test;
        let found = self.local_consts.found.entry(at);
        found.or_insert(LocalConst {
            decl,
            in_test,
            exact: false,
        });
    }

    /// The compiler calculated these values in the text from `from` to `to`.
    pub(super) fn note_exact(&mut self, ty: Ty, values: &[i128], from: u32, to: u32) {
        let (lo, hi) = ty.range().unwrap_or((i64::MIN as i128, i64::MAX as i128));
        if values.iter().any(|v| !(lo..=hi).contains(v)) {
            self.local_consts.mark_exact(from, to);
        }
    }

    /// The driver reports them, as only a program without other errors gets them.
    pub(super) fn report_local_consts(&mut self) {
        for c in std::mem::take(&mut self.local_consts).found.into_values() {
            let d = self.local_const(&c);
            self.hints.push(d);
        }
    }

    fn local_const(&self, c: &LocalConst) -> Diag {
        let (from, to) = (c.decl.ty.pos.offset, c.decl.value.end);
        let word = self.span(0, from).rfind("const").unwrap_or_default() as u32;
        let (name, place) = (&c.decl.name, if c.in_test { "test" } else { "function" });
        let msg = format!(
            "`{name}` is a const inside a {place}, but `const` stands only outside of functions"
        );
        let d = Diag::new(LOCAL_CONST, c.decl.pos, msg);
        let text = match self.span(from, to) {
            lines if lines.contains('\n') => {
                let ty = flat(self.span(from, c.decl.pos.offset))
                    .trim_end()
                    .to_string();
                format!("{ty} {name} = …")
            }
            line => line.to_string(),
        };
        if c.exact {
            return d.hint(format!(
                "put it outside of the {place}, as a calculation with it is too large for a variable: const {text}"
            ));
        }
        d.hint(format!("make it a variable: {text}"))
            .fix(word, from, "")
    }
}
