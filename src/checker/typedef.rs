//! A `typedef` name where the type it names has to stand (R2): struct literal, variant, case
//! pattern, method receiver, conversion, value.

use super::*;

impl<'a> Checker<'a> {
    /// The type `name` stands for, if it is a `typedef` that has one.
    pub(super) fn typedef_of(&self, name: &str) -> Option<Ty> {
        self.typedef_tys
            .get(name)
            .copied()
            .filter(|t| *t != Ty::Err)
    }

    /// Reports `name`, written at `pos`; `fix` takes its place.
    pub(super) fn report_typedef(
        &mut self,
        name: &str,
        pos: Pos,
        t: Ty,
        hint: Option<String>,
        fix: Option<&str>,
    ) {
        let msg = format!(
            "`{name}` is a typedef; write the type it names: `{}`",
            self.code_ty(t)
        );
        let mut d = Diag::new("R2.typedef_as_value", pos, msg);
        d.hint = hint;
        let end = pos.offset + name.len() as u32;
        if let Some(text) = fix.filter(|_| self.span(pos.offset, end) == name) {
            d = d.fix(pos.offset, end, text);
        }
        self.diags.push(d);
    }

    /// The source `from..to` with `with` for the name written at `pos`, `with` alone if that is
    /// more than a line.
    fn rewritten(&self, name: &str, pos: Pos, (from, to): (u32, u32), with: &str) -> String {
        let end = pos.offset + name.len() as u32;
        let before = self.span(from.min(pos.offset), pos.offset);
        let text = format!("{before}{with}{}", self.span(end, to));
        let text = text.trim_end();
        if text.contains('\n') {
            with.to_string()
        } else {
            text.to_string()
        }
    }

    /// The name that means the struct or enum `t` in this file, without type arguments.
    fn name_of_named(&self, t: Ty) -> Option<String> {
        let Ty::Named(id) = t else { return None };
        let name = self.pasted(id);
        let declared = (self.type_ids.iter()).any(|(k, &v)| v == id && self.spell(k) == name);
        let instance =
            self.gen_types.contains_key(name.as_str()) && self.generic_enum_of(&name, t).is_some();
        (declared || instance).then_some(name)
    }

    fn is_instance(&self, id: u32) -> bool {
        self.type_text(id, false) != self.said(id)
    }

    /// `P{…}`: the struct to check the literal against, if `P` stands for one. An instance gets
    /// the fix only at a place that names it: without the `typedef` the place tells the types.
    pub(super) fn typedef_literal(
        &mut self,
        e: &Expr,
        name: &str,
        t: Ty,
        place: Ty,
    ) -> Option<u32> {
        let id = match t {
            Ty::Named(id) if self.is_struct(t) => Some(id),
            _ => None,
        };
        let with = id.and_then(|_| self.name_of_named(t));
        let hint = (with.as_deref()).map(|w| self.rewritten(name, e.pos, (e.pos.offset, e.end), w));
        let told = id.is_some_and(|i| !self.is_instance(i) || self.peeled(place) == t);
        self.report_typedef(name, e.pos, t, hint, with.as_deref().filter(|_| told));
        id
    }

    /// `C.Red` and `C.Rgb(1)` where `C` stands for an enum with that variant.
    pub(super) fn typedef_variant(
        &mut self,
        e: &'a Expr,
        base: &'a Expr,
        variant: &str,
        args: Option<&'a [Expr]>,
        place: Ty,
    ) -> Option<(Ty, Val)> {
        let name = self.value_path(base)?;
        let t = self.typedef_of(&name)?;
        let Ty::Named(id) = t else { return None };
        let Kind::Enum(vs) = &self.types[id as usize].kind else {
            return None;
        };
        if !vs.iter().any(|v| v.name == variant) {
            return None;
        }
        let with = self.name_of_named(t);
        let shown = (e.pos.offset, e.end);
        let hint = (with.as_deref()).map(|w| self.rewritten(&name, base.pos, shown, w));
        let told = !self.is_instance(id) || self.peeled(place) == t;
        self.report_typedef(&name, base.pos, t, hint, with.as_deref().filter(|_| told));
        let ctor = self
            .ctor_of(id, variant)
            .filter(|_| matches!(place, Ty::Func(_)));
        Some(match ctor {
            Some(f) if args.is_none() => (f, Val::Runtime),
            _ => self.variant(e, id, variant, args),
        })
    }

    /// `P` or `m.P` as written before a `.`, unless a local has the name.
    fn value_path(&self, base: &Expr) -> Option<String> {
        match &base.kind {
            ExprKind::Ident(n) => self.local(n).is_none().then(|| n.clone()),
            ExprKind::Field(m, n) => Some(format!("{}.{n}", self.module_name(m)?)),
            _ => None,
        }
    }

    /// `case C.Red:`: the enum the pattern means.
    pub(super) fn typedef_pattern(
        &mut self,
        name: &str,
        variant: &str,
        binds: &Option<Vec<Option<Bind>>>,
        pos: Pos,
        over: Ty,
    ) -> Option<u32> {
        let t = self.typedef_of(name)?;
        let id = match t {
            Ty::Named(id) if matches!(self.types[id as usize].kind, Kind::Enum(_)) => Some(id),
            _ => None,
        };
        let with = id.and_then(|_| self.name_of_named(t));
        let values = binds.as_ref().map(|bs| {
            let names = bs
                .iter()
                .map(|b| b.as_ref().map_or("_", |b| b.name.as_str()));
            format!("({})", names.collect::<Vec<_>>().join(", "))
        });
        let values = values.unwrap_or_default();
        let hint = (with.as_deref()).map(|w| format!("case {w}.{variant}{values}:"));
        let told = id.is_some_and(|i| !self.is_instance(i) || over == t);
        self.report_typedef(name, pos, t, hint, with.as_deref().filter(|_| told));
        id
    }

    /// `int P.get()`: the own struct or enum the method belongs to, if `P` stands for one.
    pub(super) fn typedef_receiver(&mut self, f: &Func, recv: &TypeRef, t: Ty) -> Option<u32> {
        let id = match t {
            Ty::Named(id) if self.own_types.contains(&(id as usize)) && !self.is_instance(id) => {
                Some(id)
            }
            _ => None,
        };
        let with = id.and_then(|_| self.name_of_named(t));
        let head = (f.ret.pos.offset, f.body.pos.offset);
        let hint = match with.as_deref() {
            Some(w) => self.rewritten(&recv.name, recv.pos, head, w),
            None => "methods are declared for struct and enum types of this module".to_string(),
        };
        self.report_typedef(&recv.name, recv.pos, t, Some(hint), with.as_deref());
        id
    }

    /// `Id(x)`: the conversion to the type `Id` stands for.
    pub(super) fn typedef_conversion(
        &mut self,
        e: &'a Expr,
        f: &'a Expr,
        name: &str,
        args: &'a [Expr],
        t: Ty,
    ) -> (Ty, Val) {
        let given: Vec<(Ty, Val)> = args.iter().map(|a| self.rvalue(a)).collect();
        let converts =
            matches!(t, Ty::Int | Ty::Rune | Ty::Str | Ty::Bool) || matches!(t, Ty::Num(_));
        // a reported argument says nothing against the name
        let takes = |s: Ty| s == t || s == Ty::Err || p2c::convertible(t, s);
        let fits = converts && matches!(given[..], [(s, _)] if takes(s));
        let with = fits.then(|| self.code_ty(t));
        let shown = (e.pos.offset, e.end);
        let hint = (with.as_deref()).map(|w| self.rewritten(name, f.pos, shown, w));
        self.report_typedef(name, f.pos, t, hint, with.as_deref());
        match given[..] {
            [(_, v)] if fits => (t, v),
            _ => (Ty::Err, Val::Runtime),
        }
    }
}
