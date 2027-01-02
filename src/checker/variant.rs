//! Variants without the name of their enum, which the place tells: `Taken`, `Rect(1, 2)`,
//! and patterns inside `ok`, `err` and `some` (R10).

use super::*;
use crate::ast::could_be_variant;

/// `Taken`, or `Rect(1, 2)` with its values.
fn short_form(e: &Expr) -> Option<(&Expr, &str, Option<&[Expr]>)> {
    let (name, args) = match &e.kind {
        ExprKind::Call(f, args) => (&**f, Some(&args[..])),
        _ => (e, None),
    };
    match &name.kind {
        ExprKind::Ident(n) if could_be_variant(n) => Some((name, n, args)),
        _ => None,
    }
}

/// Why a variant needs its enum: the end of a hint.
pub(super) const NO_ENUM_HERE: &str = "nothing at this place tells the enum";

impl<'a> Checker<'a> {
    fn has_variant(&self, id: u32, name: &str) -> bool {
        matches!(&self.types[id as usize].kind, Kind::Enum(vs) if vs.iter().any(|v| v.name == name))
    }

    /// The hint of `R12.try_error_mismatch` (R12): the `try` written as `tried` with an `or`
    /// that gives the error type `f` instead of the cause `c` (`None` for `none`).
    pub(super) fn translate_hint(&self, tried: &str, c: Option<Ty>, f: Ty) -> String {
        let tried = if tried.contains('\n') {
            "try …"
        } else {
            tried
        };
        let found = match f {
            Ty::Named(id) => match &self.types[id as usize].kind {
                Kind::Enum(vs) => Some((id, vs)),
                _ => None,
            },
            _ => None,
        };
        let Some((id, vs)) = found else {
            return match f {
                Ty::Str => format!("translate it with {tried} or \"what went wrong\""),
                _ => format!(
                    "translate it with a value of {}: {tried} or …",
                    self.code_ty(f)
                ),
            };
        };
        // a variant that keeps the cause, else one that holds nothing
        let mut fit: Vec<_> = (vs.iter())
            .filter(|v| matches!(v.fields[..], [(t, _)] if Some(t) == c))
            .collect();
        if fit.is_empty() {
            fit = vs.iter().filter(|v| v.fields.is_empty()).collect();
        }
        let name = self.pasted(id);
        match fit[..] {
            [v] => format!("translate it with {tried} or {name}.{}", v.name),
            [v, ..] => format!(
                "translate it with a variant of {name} that fits, for example {tried} or {name}.{}",
                v.name
            ),
            [] => self.missing_variant(tried, c, id),
        }
    }

    /// No variant of the enum `id` can stand for the cause `c`: which one to add.
    fn missing_variant(&self, tried: &str, c: Option<Ty>, id: u32) -> String {
        let name = self.pasted(id);
        let none = format!("`{name}` has no variant for it");
        let file = &self.whole.files.list[self.module_of_type(id)];
        if self.is_standard(id) || file.std.is_some() {
            return format!("{none}: return an error type of your own");
        }
        if self.foreign(id).is_some() {
            return format!("{none}: add one where it is declared");
        }
        let base = if c.is_some() { "Cause" } else { "Missing" };
        let mut new = base.to_string();
        for n in 2.. {
            if !self.has_variant(id, &new) {
                break;
            }
            new = format!("{base}{n}");
        }
        let line = match c {
            Some(t) => format!("{new}({} cause)", self.code_ty(t)),
            None => new.clone(),
        };
        format!("{none}: add `{line}` to enum {name}, then {tried} or {name}.{new}")
    }

    /// The enum at the place `want`, below `?` and `!`.
    pub(super) fn enum_at(&self, want: Ty) -> Option<u32> {
        match self.peeled(want) {
            Ty::Named(id) if matches!(self.types[id as usize].kind, Kind::Enum(_)) => Some(id),
            _ => None,
        }
    }

    /// What `name` means without an enum, in words.
    pub(super) fn other_meaning(&self, name: &str) -> Option<&'static str> {
        if self.local(name).is_some() {
            Some("variable")
        } else if self.consts.contains_key(name) {
            Some("const")
        } else if self.funcs.contains_key(name) || self.gen_funcs.contains_key(name) {
            Some("function")
        } else {
            self.names_type(name).then_some("type")
        }
    }

    /// Is `name` a variant of the enum `id` and nothing else? A second meaning is an error.
    fn only_a_variant(&mut self, id: u32, name: &str, pos: Pos) -> bool {
        let Some(other) = self.other_meaning(name) else {
            return true;
        };
        let full = format!("{}.{name}", self.pasted(id));
        let msg = format!("`{name}` is the variant `{full}` and also the {other} `{name}`");
        let hint = format!("write {full} for the variant, or give the {other} another name");
        self.err("R4.variant_or_other", pos, msg, Some(hint));
        false
    }

    /// `e` as a variant of the enum at the place `want`; `None` if it is something else.
    pub(super) fn variant_at(&mut self, want: Ty, e: &'a Expr) -> Option<(Ty, Val)> {
        let (at, name, args) = short_form(e)?;
        let id = self.enum_at(want)?;
        if !self.has_variant(id, name) && self.other_meaning(name).is_some() {
            return None;
        }
        if self.has_variant(id, name) && !self.only_a_variant(id, name, at.pos) {
            return Some((Ty::Err, Val::Runtime));
        }
        self.enum_bases.insert((at.pos.offset, at.end), id);
        let (t, v) = self.typed(e, |c| {
            let found = c.variant(e, id, name, args);
            c.last_callee = None;
            c.last_effect = Some(false);
            found
        });
        Some(self.settle(want, t, v, e))
    }

    /// `or BadLine` in a function that fails with the enum `f`: the cause goes into it (R12).
    pub(super) fn cause_variant(&mut self, f: Ty, alt: &'a Expr) -> Option<(u32, &'a str)> {
        let ExprKind::Ident(name) = &alt.kind else {
            return self.short_variant(alt);
        };
        let id = self.enum_at(f).filter(|_| could_be_variant(name))?;
        if !self.has_variant(id, name) || self.other_meaning(name).is_some() {
            return None;
        }
        self.enum_bases.insert((alt.pos.offset, alt.end), id);
        Some((id, name))
    }

    /// Does the right side of `==` need the type of the left to know its variants?
    pub(super) fn names_a_variant(&self, e: &Expr) -> bool {
        if let Some((_, name, _)) = short_form(e) {
            let known = |id: u32| self.has_variant(id, name);
            return self.other_meaning(name).is_none() || (0..self.types.len() as u32).any(known);
        }
        match &e.kind {
            ExprKind::Paren(x) | ExprKind::SomeVal(x) => self.names_a_variant(x),
            ExprKind::ListLit(items) => items.iter().any(|x| self.names_a_variant(x)),
            _ => false,
        }
    }

    /// The type of what a `for` goes over: its variable tells the enum in `for Seat s in [Free]`.
    pub(super) fn loop_source(&mut self, vars: &'a [Param], src: &'a Expr) -> Ty {
        let Some(var) = vars
            .last()
            .filter(|_| matches!(src.kind, ExprKind::ListLit(_) | ExprKind::Paren(_)))
        else {
            return self.rvalue(src).0;
        };
        let element = self.quiet(|c| c.ty(&var.ty, false)).0;
        let want = self.list(element);
        if !self.names_a_variant(src) {
            let found = self.rvalue(src).0;
            self.note_compared(want, src);
            return found;
        }
        self.at_place(want, src, None).0
    }

    /// The hint for a variant at a place that does not tell its enum.
    pub(super) fn full_name_hint(&self, name: &str) -> Option<String> {
        let mut ids: Vec<u32> = self.type_ids.values().copied().collect();
        ids.sort_unstable();
        let id = ids.into_iter().find(|id| self.has_variant(*id, name))?;
        let full = format!("{}.{name}", self.pasted(id));
        let why = match could_be_variant(name) {
            true => NO_ENUM_HERE,
            false => "only a variant with an upper case letter goes without its enum",
        };
        Some(format!("write {full}: {why}"))
    }

    /// `case Taken:` over the enum `id`.
    pub(super) fn name_pattern(&mut self, id: u32, name: &str, pos: Pos) -> Option<(String, Pos)> {
        if self.has_variant(id, name) {
            let key = format!("{}.{name}", self.said(id));
            self.only_a_variant(id, name, pos);
            return Some((key, pos)); // the case is not missing as well
        }
        self.no_variant(id, name, pos);
        None
    }

    /// Can a case compare with the name `name` of type `t`? A global const of a plain type; the
    /// variants of an enum stand in a case themselves (R10).
    pub(super) fn compares_in_case(&mut self, name: &str, t: Ty, pos: Pos) -> bool {
        if self.local(name).is_some() || !self.consts.contains_key(name) {
            let msg = format!(
                "`{name}` belongs to this function, but a case compares only with a literal or a const outside of functions"
            );
            let hint = "compare with == in an if instead";
            self.err("R8.case_local", pos, msg, Some(hint.into()));
            return false;
        }
        if t.is_number() || matches!(t, Ty::Bool | Ty::Rune | Ty::Str) {
            return true;
        }
        let Some(id) = self.enum_at(t).filter(|_| matches!(t, Ty::Named(_))) else {
            let msg = format!("`{name}` is {}, which a case cannot compare", self.tn(t));
            let hint = "compare with == in an if instead";
            self.err("R8.case_const_type", pos, msg, Some(hint.into()));
            return false;
        };
        let msg = format!(
            "`{name}` is a const, but a case over {} names a variant",
            self.tn(t)
        );
        let mut d = Diag::new("R8.case_const", pos, msg);
        d = match self.const_variant(name) {
            Some((variant, false)) => {
                let bare = could_be_variant(variant) && self.other_meaning(variant).is_none();
                let written = match bare {
                    true => variant.to_string(),
                    false => format!("{}.{variant}", self.pasted(id)),
                };
                d.hint(format!("`{name}` is this variant: write {written}"))
                    .fix(pos.offset, pos.offset + name.len() as u32, written)
            }
            _ => d.hint("compare with == in an if instead"),
        };
        self.diags.push(d);
        false
    }

    /// The case that `case NAME:` with an enum const is meant to be, as a key of `pattern`.
    pub(super) fn variant_of_const(&self, name: &str, t: Ty) -> Option<String> {
        let id = self.enum_at(t)?;
        let (variant, _) = self.const_variant(name).filter(|(_, holds)| !holds)?;
        Some(format!("{}.{variant}", self.said(id)))
    }

    /// The variant that is the value of the global const `name`, and whether it holds values.
    fn const_variant(&self, name: &str) -> Option<(&'a str, bool)> {
        match self.consts.get(name)? {
            ConstState::Done(_, _, at) => self.variant_consts.get(&at.offset).copied(),
            _ => None,
        }
    }

    /// Notes the variant that the const `decl` of type `t` has as its value. This happens in the
    /// module of `decl`, where its names mean what is written.
    pub(super) fn note_variant(&mut self, t: Ty, decl: &'a VarDecl) {
        let Ty::Named(id) = t else { return };
        let value = decl.value.without_parens();
        let (head, holds) = match &value.kind {
            ExprKind::Call(f, _) => (&**f, true),
            _ => (value, false),
        };
        let short = self.enum_bases.contains_key(&(head.pos.offset, head.end));
        let found: Option<(&'a str, bool)> = match &head.kind {
            ExprKind::Field(base, name) if self.enum_of(base).is_some() => Some((name, holds)),
            ExprKind::Ident(name) if short => Some((name, holds)),
            ExprKind::Ident(name) if !holds => self.const_variant(name),
            ExprKind::Field(..) => self.const_variant(self.text(head)),
            _ => None,
        };
        if let Some(found) = found.filter(|(name, _)| self.has_variant(id, name)) {
            self.variant_consts.insert(decl.pos.offset, found);
        }
    }

    fn no_variant(&mut self, id: u32, name: &str, pos: Pos) {
        let names: Vec<&str> = match &self.types[id as usize].kind {
            Kind::Enum(vs) => vs.iter().map(|v| v.name).collect(),
            Kind::Struct(_) => Vec::new(),
        };
        let near = closest(name, names.iter().copied()).map(|c| format!("did you mean {c}?"));
        let all = || format!("it has {}", names.join(", "));
        let msg = format!("`{}` has no variant `{name}`", self.said(id));
        self.err("R4.no_variant", pos, msg, near.or_else(|| Some(all())));
    }

    /// A name in a pattern that means nothing, probably a new one with an upper case letter: it
    /// exists, so its uses add no second message.
    pub(super) fn declare_mistaken(&mut self, name: &str, pos: Pos) {
        if could_be_variant(name) && self.other_meaning(name).is_none() {
            self.declare(name, pos, Ty::Err, false, Val::Runtime, None);
        }
    }

    /// An upper case name in a pattern where the value `over` is no enum.
    pub(super) fn no_enum_for(&mut self, name: &str, pos: Pos, over: Ty, behind: Option<&str>) {
        if over == Ty::Err {
            return;
        }
        let over = self.tn(over);
        let msg = format!("`{name}` is not a const, and {over} has no variants");
        let rule = "a new name in a pattern starts with a lower case letter";
        let hint = match behind {
            Some(kind) => {
                let lower = self.unused_name(&name.to_ascii_lowercase());
                format!("{rule}: case {kind} {lower}:")
            }
            None => rule.to_string(),
        };
        self.err("R4.unknown_name", pos, msg, Some(hint));
    }

    /// The enum of `case Rect(w, _)`: the one the switch is over.
    pub(super) fn enum_of_pattern(&mut self, name: &str, pos: Pos, over: Ty) -> Option<u32> {
        let id = match over {
            Ty::Named(id) if self.enum_at(over).is_some() => id,
            Ty::Err => return None,
            _ => {
                let msg = format!(
                    "`{name}(…)` is a variant of an enum, but the value here is {}",
                    self.tn(over)
                );
                self.err("R8.case_type", pos, msg, None);
                return None;
            }
        };
        if !self.has_variant(id, name) {
            self.no_variant(id, name, pos);
            return None;
        }
        self.only_a_variant(id, name, pos);
        Some(id)
    }

    /// A binding with the name of another value of its variant, `Rect(height, width)` where the
    /// values are `width, height`: the types often agree, so only the names tell the slip (R10).
    pub(super) fn swapped_names(
        &mut self,
        key: &str,
        code: &str,
        binds: &[Option<Bind>],
        values: &[(Ty, &str)],
    ) {
        let is_value = |name: &str| values.iter().any(|v| v.1 == name);
        let is_bound = |name: &str| binds.iter().flatten().any(|b| b.name == name);
        let pairs = || binds.iter().zip(values.iter().map(|v| v.1));
        let swapped = pairs().find_map(|(bind, value)| {
            let bind = bind.as_ref()?;
            (bind.name != value && is_value(&bind.name)).then_some((bind, value))
        });
        let Some((bind, value)) = swapped else {
            return;
        };
        let in_order: Vec<&str> = pairs()
            .map(|(bind, value)| match bind {
                _ if is_bound(value) => value,
                Some(b) if !is_value(&b.name) => &b.name,
                _ => "_",
            })
            .collect();
        let name = &bind.name;
        let msg = format!(
            "`{name}` stands for the value `{value}` of `{key}` here, but `{name}` is another value of it"
        );
        let hint = format!(
            "write {code}({}), or a name that no other value has",
            in_order.join(", ")
        );
        self.err("R10.swapped_names", bind.pos, msg, Some(hint));
    }

    /// `err BadLine(line)`: a pattern for what `ok`, `err` or `some` holds.
    pub(super) fn inside_pattern(
        &mut self,
        kind: &'static str,
        inner: &'a Pattern,
        pos: Pos,
        over: Ty,
        values: usize,
    ) -> Option<(String, Pos)> {
        self.result_pattern(kind, &None, pos, over, values)?;
        let held = match (over, kind) {
            (Ty::Res(i), "err") => self.ress[i as usize].1,
            (Ty::Res(i), _) => self.ress[i as usize].0,
            (Ty::Opt(i), "some") => self.opts[i as usize],
            _ => Ty::Void,
        };
        if held == Ty::Void {
            let msg = format!("`{kind}` has no value in {}", self.tn(over));
            let hint = Some(format!("case {kind}:"));
            self.err("R10.ok_no_value", pos, msg, hint);
            return None;
        }
        if let Pattern::Name(name, at) = inner {
            let means_nothing = could_be_variant(name) && self.other_meaning(name).is_none();
            if means_nothing && self.enum_at(held).is_none() {
                self.no_enum_for(name, *at, held, Some(kind));
                return None;
            }
        }
        let before = self.diags.len();
        let found = self.pattern(inner, held, values);
        self.hints_behind(kind, before);
        found.map(|(key, _)| (format!("{kind} {key}"), pos))
    }

    /// The hints from diagnostic `from` on that write out a case get the `kind` before its pattern.
    fn hints_behind(&mut self, kind: &str, from: usize) {
        let hints = self.diags[from..].iter_mut();
        for hint in hints.filter_map(|d| d.hint.as_mut()) {
            if let Some(pattern) = hint.strip_prefix("case ") {
                *hint = format!("case {kind} {pattern}");
            }
        }
    }

    /// The cases a switch over `over` still needs, given the keys of those it has.
    pub(super) fn missing_cases(&self, over: Ty, seen: &[(String, Pos)]) -> Vec<String> {
        let has = |key: &str| seen.iter().any(|(k, _)| k == key);
        let parts = match over {
            Ty::Named(_) => {
                return self
                    .variant_keys("", over)
                    .into_iter()
                    .filter(|k| !has(k))
                    .collect()
            }
            Ty::Opt(i) => [("some", self.opts[i as usize]), ("none", Ty::Void)],
            Ty::Res(i) => {
                let (value, error) = self.ress[i as usize];
                [("ok", value), ("err", error)]
            }
            _ => return Vec::new(),
        };
        let mut missing = Vec::new();
        for (kind, held) in parts.into_iter().filter(|(kind, _)| !has(kind)) {
            let keys = self.variant_keys(&format!("{kind} "), held);
            match keys.iter().any(|k| has(k)) {
                true => missing.extend(keys.into_iter().filter(|k| !has(k))),
                false => missing.push(kind.to_string()),
            }
        }
        missing
    }

    fn variant_keys(&self, before: &str, t: Ty) -> Vec<String> {
        let Ty::Named(id) = t else {
            return Vec::new();
        };
        match &self.types[id as usize].kind {
            Kind::Enum(vs) => {
                let said = self.said(id);
                vs.iter()
                    .map(|v| format!("{before}{said}.{}", v.name))
                    .collect()
            }
            Kind::Struct(_) => Vec::new(),
        }
    }

    /// Is the case `key` never reached? The cases before it are `seen`.
    pub(super) fn already_handled(
        &self,
        key: &str,
        over: Ty,
        seen: &[(String, Pos)],
    ) -> Option<String> {
        let whole = key.split_once(' ').map_or(key, |(kind, _)| kind);
        let covers = |k: &str| k == key || (k == whole && matches!(over, Ty::Opt(_) | Ty::Res(_)));
        if let Some((_, first)) = seen.iter().find(|(k, _)| covers(k)) {
            return Some(format!(
                "case {key} is already handled at {}",
                self.at(*first)
            ));
        }
        let before = format!("{key} ");
        let split = matches!(key, "ok" | "err" | "some")
            && seen.iter().any(|(k, _)| k.starts_with(&before));
        (split
            && !self
                .missing_cases(over, seen)
                .iter()
                .any(|k| k.starts_with(key)))
        .then(|| {
            format!("case {key} is never reached: every variant of its value has a case already")
        })
    }
}
