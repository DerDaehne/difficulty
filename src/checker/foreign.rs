//! Forms of other languages for a struct and a list: `Point(x: 1)`, `Point p = {x: 1}`,
//! `xs.append(4)` and `xs += [4]`. Each message shows the form of difficulty.

use super::*;

impl<'a> Checker<'a> {
    /// The fields of the struct `id`.
    fn fields_of(&self, id: u32) -> Option<Vec<(&'a str, Ty)>> {
        match &self.types[id as usize].kind {
            Kind::Struct(fields) => Some(fields.iter().map(|f| (f.name, f.ty)).collect()),
            Kind::Enum(_) => None,
        }
    }

    /// `Point(x: 1)`: false if `name` is no struct or no argument has a name.
    pub(super) fn struct_in_parens(&mut self, e: &'a Expr, name: &str, args: &'a [Expr]) -> bool {
        let id = self.type_ids.get(name).copied();
        let Some(fields) = id.and_then(|id| self.fields_of(id)) else {
            return false;
        };
        if !args.iter().any(|a| named(a).is_some()) {
            return false;
        }
        let mut all_fields = true;
        for a in args {
            let (field, value) = named(a).unwrap_or(("", a));
            all_fields &= self.value_of_field(&fields, field, value);
        }
        let names = fields.iter().map(|f| f.0);
        self.fields_in_parens(e, name, all_fields, names);
        true
    }

    /// `Cell(v: 1)` and `Cell(1)` for a generic struct: false if `name` is none. Its fields get their
    /// types from the place, which the form in braces finds.
    pub(super) fn generic_in_parens(&mut self, e: &'a Expr, name: &str, args: &'a [Expr]) -> bool {
        let Some(Decl::Struct(declared)) = self.gen_types.get(name).map(|g| g.decl) else {
            return false;
        };
        let fields = || declared.fields.iter().map(|f| f.name.as_str());
        let mut all_fields = true;
        for a in args {
            let (field, value) = named(a).unwrap_or(("", a));
            self.rvalue(value);
            all_fields &= fields().any(|f| f == field);
        }
        self.fields_in_parens(e, name, all_fields, fields());
        true
    }

    /// Reports the call `e` of the struct `name`; `all_fields`: each argument names a field.
    fn fields_in_parens<'b>(
        &mut self,
        e: &Expr,
        name: &str,
        all_fields: bool,
        fields: impl Iterator<Item = &'b str>,
    ) {
        let written = self.text(e);
        let open = written.find('(').unwrap_or(0);
        let inner = written[open..].trim_start_matches('(');
        let inner = inner.strip_suffix(')').unwrap_or(inner);
        let msg = format!("`{name}` is a struct, and its fields stand in braces, not in `(…)`");
        let mut d = Diag::new("R8.struct_form", e.pos, msg);
        if all_fields {
            let braces = format!("{{{inner}}}");
            d = d.hint(format!("write {}{}", &written[..open], flat(&braces)));
            d = d.fix(e.pos.offset + open as u32, e.end, braces);
        } else {
            d = d.hint(with_fields(name, fields));
        }
        self.diags.push(d);
    }

    /// `{x: 1}` where a struct is needed: false if `want` is none or a key is no name.
    pub(super) fn struct_without_name(&mut self, want: Ty, e: &'a Expr) -> bool {
        let (ExprKind::MapLit(entries), Ty::Named(id)) = (&e.kind, self.peeled(want)) else {
            return false;
        };
        let name_of = |key: &'a Expr| match &key.kind {
            ExprKind::Ident(name) => Some(name.as_str()),
            _ => None,
        };
        let names: Option<Vec<&str>> = entries.iter().map(|(key, _)| name_of(key)).collect();
        let (Some(fields), Some(names)) = (self.fields_of(id), names) else {
            return false;
        };
        if names.is_empty() {
            return false;
        }
        let mut all_fields = true;
        for (name, (_, value)) in names.iter().zip(entries) {
            all_fields &= self.value_of_field(&fields, name, value);
        }
        // a generic struct takes its types from the place: `Box{v: 1}`
        let full = self.code_ty(Ty::Named(id));
        let ty = full.split('[').next().unwrap_or(&full).to_string();
        let msg = format!("this value of `{full}` does not name its type: `{{` alone starts a map");
        let d = Diag::new("R8.struct_form", e.pos, msg);
        self.diags.push(match all_fields {
            true => d.hint(format!("write {ty}{}", flat(self.text(e)))).fix(
                e.pos.offset,
                e.pos.offset,
                ty,
            ),
            false => d.hint(with_fields(&ty, fields.iter().map(|f| f.0))),
        });
        true
    }

    /// Checks `value` for the field `name`; false if there is no such field.
    fn value_of_field(&mut self, fields: &[(&str, Ty)], name: &str, value: &'a Expr) -> bool {
        match fields.iter().find(|f| f.0 == name) {
            Some(&(_, ty)) => self.at_place(ty, value, None),
            None => self.rvalue(value),
        };
        fields.iter().any(|f| f.0 == name)
    }

    /// `xs.append(4)`, `xs.add(4)`: false if the value is no element of the list.
    pub(super) fn append_to_list(
        &mut self,
        list: Ty,
        base: &'a Expr,
        (method, at): (&str, Pos),
        args: &'a [Expr],
    ) -> bool {
        let (Ty::List(i), "append" | "add", [value]) = (list, method, args) else {
            return false;
        };
        let element = self.lists[i as usize];
        let (_, errors) = self.quiet(|c| c.at_place(element, value, None));
        if !errors.is_empty() {
            return false;
        }
        self.at_place(element, value, None);
        let msg = format!("`{}` has no method `{method}`", self.tn(list));
        let hint = format!("write {}.push({})", self.text(base), flat(self.text(value)));
        let name = base.end
            + self
                .span(base.end, value.pos.offset)
                .find(method)
                .unwrap_or(0) as u32;
        let d = Diag::new("R4.no_method", at, msg).hint(hint);
        let end = name + method.len() as u32;
        self.diags.push(d.fix(name, end, "push".to_string()));
        true
    }

    /// `xs += [4]`: false for any other value.
    pub(super) fn add_one_to_list(
        &mut self,
        want: Ty,
        place: &Expr,
        value: &'a Expr,
        at: Pos,
    ) -> bool {
        let (Ty::List(_), ExprKind::ListLit(items)) = (want, &value.kind) else {
            return false;
        };
        let [item] = &items[..] else {
            return false;
        };
        if !self.quiet(|c| c.at_place(want, value, None)).1.is_empty() {
            return false;
        }
        self.at_place(want, value, None);
        let ty = self.tn(want);
        let msg = format!("cannot apply `+=` to {ty} and {ty}");
        let call = format!("{}.push({})", self.text(place), self.text(item));
        let d = Diag::new("R8.binary_types", at, msg).hint(format!("write {}", flat(&call)));
        let one_line = !self.span(place.pos.offset, value.end).contains('\n');
        self.diags.push(match one_line {
            true => d.fix(place.pos.offset, value.end, call),
            false => d,
        });
        true
    }
}

/// The hint for a struct whose fields are not all known.
/// The name and value of `name: value`.
fn named(a: &Expr) -> Option<(&str, &Expr)> {
    match &a.kind {
        ExprKind::Named(name, value) => Some((name.as_str(), &**value)),
        _ => None,
    }
}

fn with_fields<'b>(name: &str, fields: impl Iterator<Item = &'b str>) -> String {
    let names: Vec<String> = fields.map(|f| format!("{f}: …")).collect();
    format!("write {name}{{{}}}", names.join(", "))
}
