//! How `std.csv` learns the columns of a struct: the bodies of `read_rows[T]`, `converted[T]`,
//! `put_rows[T]` and `put[T]` (`derive.rs`), and the messages for rows that no table can hold.

use super::derive::Writer;
use super::*;
use crate::generics::NoForm;

const TYPES_HINT: &str =
    "use str, rune, bool, a whole number, f64, an enum without values, or `?T` of one of them";

impl<'a> Checker<'a> {
    // ---- what has no form ----

    pub(super) fn no_csv_form(&self, t: Ty) -> Option<NoForm> {
        if self.is_secret(t) {
            let msg = format!("`{}` cannot be a row: it is a secret", self.tn(t));
            return Some(no_form(msg, &self.plain_instead()));
        }
        let fields = match t {
            Ty::Named(id) => self.row_fields(id),
            _ => None,
        };
        let Some(fields) = fields else {
            let msg = format!("`{}` cannot be a row: it is no struct", self.tn(t));
            let hint = match t {
                Ty::List(i) if self.lists[i as usize] == Ty::Str => {
                    "`csv.parse` and `csv.write` have rows of texts"
                }
                _ => "declare a struct with a field for each column",
            };
            return Some(no_form(msg, hint));
        };
        let owner = self.tn(t);
        if fields.is_empty() {
            let msg = format!("`{owner}` cannot be a row: it has no fields");
            return Some(no_form(msg, "give it a field for each column"));
        }
        let bad = fields.iter().find_map(|f| {
            let (why, hint) = self.bad_cell(f.ty)?;
            let (name, ty) = (f.name, self.tn(f.ty));
            let msg = format!("`{owner}` cannot be a row: its field `{name}` is `{ty}`, and {why}");
            Some(no_form(msg, &hint))
        });
        bad.or_else(|| same_column(&owner, fields))
    }

    fn row_fields(&self, id: u32) -> Option<&[FieldInfo<'a>]> {
        match &self.types[id as usize].kind {
            Kind::Struct(fields) => Some(fields),
            Kind::Enum(_) => None,
        }
    }

    /// Why a field of this type is no cell, and the way out.
    fn bad_cell(&self, field: Ty) -> Option<(String, String)> {
        let types_hint = TYPES_HINT.to_string();
        match self.inside_optional(field) {
            t if self.is_secret(t) => Some(("it is a secret".into(), self.plain_instead())),
            Ty::Str | Ty::Rune | Ty::Bool | Ty::Num(Num::F64) => None,
            Ty::Num(n) if n.in_c().is_some() => Some(("C decides its range".into(), types_hint)),
            t if t.range().is_some() => None,
            Ty::Named(id) if self.row_fields(id).is_none() => {
                let Kind::Enum(variants) = &self.types[id as usize].kind else {
                    return None;
                };
                let v = variants.iter().find(|v| !v.fields.is_empty())?;
                let why = format!("its variant `{}` holds values", v.name);
                Some((why, "use an enum whose variants hold no values".into()))
            }
            _ => Some(("a cell holds one value".into(), types_hint)),
        }
    }

    fn inside_optional(&self, t: Ty) -> Ty {
        match t {
            Ty::Opt(i) => self.opts[i as usize],
            t => t,
        }
    }

    // ---- read ----

    pub(super) fn write_read_rows(&self, w: &mut Writer, t: Ty) {
        let Ty::Named(id) = t else { return };
        let fields = self.row_fields(id).unwrap_or_default();
        let column = |f: &FieldInfo| {
            let needed = f.default.is_none() && !matches!(f.ty, Ty::Opt(_));
            format!("Field{{name: \"{}\", needed: {needed}}}", f.name)
        };
        let columns: Vec<String> = fields.iter().map(column).collect();
        let columns = columns.join(", ");
        w.line(
            1,
            format!(
                "[]int columns = try reader.columns(\"{}\", [{columns}])",
                self.own_name(id)
            ),
        );
        w.line(1, "[]T0 rows = []");
        w.line(1, "while reader.has_more() {");
        w.line(2, "try reader.row()");
        let value = |i: usize, f: &FieldInfo| {
            let read = match f.ty {
                Ty::Opt(_) => "optional",
                _ => "converted",
            };
            format!("{read}(mut reader, columns[{i}])")
        };
        let all = || fields.iter().enumerate();
        let given: Vec<String> = all()
            .filter(|(_, f)| f.default.is_none())
            .map(|(i, f)| format!("{}: {}", f.name, value(i, f)))
            .collect();
        w.line(2, format!("T0 row = T0{{{}}}", given.join(", ")));
        for (i, f) in all().filter(|(_, f)| f.default.is_some()) {
            let set = format!("row.{} = {}", f.name, value(i, f));
            w.line(2, format!("if columns[{i}] >= 0: {set}"));
        }
        let error = "err reader.error_in(reader.misfit, reader.reason)";
        w.line(2, format!("if reader.misfit >= 0: return {error}"));
        w.line(2, "rows.push(row)");
        w.line(1, "}");
        w.line(1, "return rows");
    }

    pub(super) fn write_converted_cell(&self, w: &mut Writer, t: Ty) {
        w.line(1, "reader.column = column");
        let value = match t {
            Ty::Str => "reader.cells[column]".into(),
            Ty::Rune => "reader.character()".into(),
            Ty::Bool => "reader.flag()".into(),
            Ty::Num(Num::F64) => "reader.float()".into(),
            Ty::Num(Num::U64) => "reader.large()".into(),
            Ty::Named(id) => return self.write_variant_of(w, id),
            _ => {
                let (low, high) = t.range().unwrap_or((0, 0));
                let value = format!("reader.whole({low}, {high})");
                match t {
                    Ty::Num(n) => format!("{}({value})", n.name()),
                    _ => value,
                }
            }
        };
        w.line(1, format!("return {value}"));
    }

    fn write_variant_of(&self, w: &mut Writer, id: u32) {
        let Kind::Enum(variants) = &self.types[id as usize].kind else {
            return;
        };
        w.line(1, "switch reader.cells[column] {");
        for v in variants {
            w.line(1, format!("case \"{0}\": return T0.{0}", v.name));
        }
        w.line(1, "default:");
        let names: Vec<String> = variants.iter().map(|v| format!("`{}`", v.name)).collect();
        let what = match &names[..] {
            [only] => only.clone(),
            _ => format!("one of {}", names.join(", ")),
        };
        w.line(2, format!("reader.expected(\"{what}\")"));
        w.line(2, format!("return T0.{}", variants[0].name));
        w.line(1, "}");
    }

    // ---- put ----

    pub(super) fn write_put_rows(&self, w: &mut Writer, t: Ty) {
        let Ty::Named(id) = t else { return };
        let fields = self.row_fields(id).unwrap_or_default();
        let names: Vec<String> = fields.iter().map(|f| format!("\"{}\"", f.name)).collect();
        w.line(1, format!("writer.row([{}])", names.join(", ")));
        w.line(1, "for T0 row in rows {");
        w.line(2, "int start = writer.out.len()");
        for (i, f) in fields.iter().enumerate() {
            if i > 0 {
                w.line(2, "writer.out += writer.between");
            }
            let put = match f.ty {
                Ty::Opt(_) => "put_optional",
                _ => "put",
            };
            w.line(2, format!("{put}(mut writer, row.{})", f.name));
        }
        w.line(2, "writer.end_row(start)");
        w.line(1, "}");
    }

    pub(super) fn write_put_cell(&self, w: &mut Writer, t: Ty) {
        let line = match t {
            Ty::Str => "writer.cell(value)",
            Ty::Rune => "writer.cell(str(value))",
            Ty::Named(id) => {
                let Kind::Enum(variants) = &self.types[id as usize].kind else {
                    return;
                };
                w.line(1, "writer.out += switch value {");
                for v in variants {
                    w.line(1, format!("case T0.{0}: \"{0}\"", v.name));
                }
                "}"
            }
            // no separator can be a part of it
            _ => "writer.out += \"{value}\"",
        };
        w.line(1, line);
    }
}

fn no_form(msg: String, hint: &str) -> NoForm {
    NoForm {
        id: "R28.no_csv_form",
        at: None,
        msg,
        hint: hint.to_string(),
    }
}

fn same_column(owner: &str, fields: &[FieldInfo]) -> Option<NoForm> {
    let mut seen: HashMap<String, &str> = HashMap::new();
    fields.iter().find_map(|f| {
        let other = seen.insert(simplified(f.name), f.name)?;
        let msg = format!(
            "`{owner}` cannot be a row: its fields `{other}` and `{}` have the same column",
            f.name
        );
        Some(no_form(msg, "rename one of them"))
    })
}

/// The same as `simplified` in `std/csv.dif`, for the name of a field.
fn simplified(name: &str) -> String {
    let words = name.split('_').filter(|w| !w.is_empty());
    let word = words.collect::<Vec<_>>().join("_").to_ascii_lowercase();
    match word.is_empty() {
        true => name.to_string(),
        false => word,
    }
}
