//! How `std.json` learns the fields of a type: the bodies of `read[T]` and `put[T]`
//! (`derive.rs`).

use super::derive::Writer;
use super::*;
use crate::generics::NoForm;

/// Why a type cannot be JSON.
enum Reason {
    Function,
    Key(Ty),
    /// `null` would have two meanings in `?T`.
    TwoNulls(Ty),
    Secret,
    Other,
}

/// A field of a struct or a value of a variant.
struct Part<'a> {
    name: &'a str,
    ty: Ty,
    default: bool,
}

impl<'a> Checker<'a> {
    fn is_json_value(&self, t: Ty) -> bool {
        self.is_declared_in("json", "Value", t)
    }

    // ---- what has no form ----

    pub(super) fn no_json_form(&self, t: Ty) -> Option<NoForm> {
        if let Some((part, reason)) = self.bad_part(t) {
            let why = self.why(part, &reason);
            return Some(NoForm {
                id: "R28.no_json_form",
                at: None,
                msg: format!("{} has no JSON form: {why}", self.code(t)),
                hint: self.way_out(part, &reason),
            });
        }
        let Ty::Named(id) = t else { return None };
        let owner = self.type_text(id, false);
        let parts: Vec<(String, Ty)> = match &self.types[id as usize].kind {
            Kind::Struct(fields) => (fields.iter())
                .map(|f| (format!("its field `{}`", f.name), f.ty))
                .collect(),
            Kind::Enum(variants) => (variants.iter())
                .flat_map(|v| v.fields.iter().map(move |f| (v.name, f)))
                .map(|(v, f)| (format!("the value `{}` of its variant `{v}`", f.1), f.0))
                .collect(),
        };
        let bad = |(what, ty): (String, Ty)| self.bad_part(ty).map(|b| (what, ty, b));
        let (what, ty, (part, reason)) = parts.into_iter().find_map(bad)?;
        let (is, why) = (self.code(ty), self.why(part, &reason));
        Some(NoForm {
            id: "R28.no_json_form",
            at: None,
            msg: format!("`{owner}` has no JSON form: {what} is {is}, and {why}"),
            hint: self.way_out(part, &reason),
        })
    }

    fn code(&self, t: Ty) -> String {
        format!("`{}`", self.tn(t))
    }

    /// The type inside of lists, maps and `?T` that cannot be JSON; the parts of a struct or enum
    /// have an instance of their own.
    fn bad_part(&self, t: Ty) -> Option<(Ty, Reason)> {
        match t {
            Ty::Func(_) => Some((t, Reason::Function)),
            Ty::List(i) => self.bad_part(self.lists[i as usize]),
            Ty::Map(i) => match self.maps[i as usize] {
                (Ty::Str, value) => self.bad_part(value),
                (key, _) => Some((t, Reason::Key(key))),
            },
            Ty::Opt(i) => match self.opts[i as usize] {
                inner if matches!(inner, Ty::Opt(_)) || self.is_json_value(inner) => {
                    Some((t, Reason::TwoNulls(inner)))
                }
                inner => self.bad_part(inner),
            },
            t if self.is_secret(t) => Some((t, Reason::Secret)),
            Ty::Named(id) if self.is_standard(id) => Some((t, Reason::Other)),
            Ty::Num(n) if n.in_c().is_some() => Some((t, Reason::Other)),
            Ty::Res(_) | Ty::Void => Some((t, Reason::Other)),
            _ => None,
        }
    }

    fn why(&self, part: Ty, reason: &Reason) -> String {
        match reason {
            Reason::Function => "a function is no data".into(),
            Reason::Key(key) => format!("the keys of an object are texts, not {}", self.tn(*key)),
            Reason::TwoNulls(_) => "`null` would have two meanings in it".into(),
            Reason::Secret => "a secret stays out of JSON".into(),
            Reason::Other => format!("JSON has nothing for {}", self.code(part)),
        }
    }

    fn way_out(&self, part: Ty, reason: &Reason) -> String {
        match (reason, part) {
            (Reason::Key(_), Ty::Map(i)) => {
                let value = self.tn(self.maps[i as usize].1);
                format!("use str for the keys: `map[str]{value}`")
            }
            (Reason::TwoNulls(inner), _) if self.is_json_value(*inner) => {
                "use `json.Value`: it can be Null".into()
            }
            (Reason::TwoNulls(inner), _) => format!("use {}", self.code(*inner)),
            (Reason::Secret, _) => self.plain_instead(),
            _ => "give the data a struct of its own, with only what JSON can hold".into(),
        }
    }

    // ---- read ----

    pub(super) fn write_read(&self, w: &mut Writer, t: Ty) {
        let value = match t {
            Ty::Bool => "reader.flag()".into(),
            Ty::Str => "reader.words()".into(),
            Ty::Rune => "reader.character()".into(),
            Ty::Num(Num::F64) => "reader.float()".into(),
            Ty::Num(Num::U64) => "reader.large()".into(),
            Ty::List(_) => "read_list(mut reader, depth)".into(),
            Ty::Map(_) => "read_map(mut reader, depth)".into(),
            Ty::Opt(_) => "read_optional(mut reader, depth)".into(),
            t if self.is_json_value(t) => "reader.value(depth)".into(),
            Ty::Named(id) => return self.write_read_named(w, id),
            t => {
                let (low, high) = t.range().unwrap_or((0, 0));
                let value = format!("reader.int_in({low}, {high})");
                match t {
                    Ty::Num(n) => format!("{}(try {value})", n.name()),
                    _ => value,
                }
            }
        };
        w.line(1, format!("return {value}"));
    }

    fn write_read_named(&self, w: &mut Writer, id: u32) {
        match &self.types[id as usize].kind {
            Kind::Struct(fields) => {
                let parts: Vec<Part> = (fields.iter())
                    .map(|f| Part {
                        name: f.name,
                        ty: f.ty,
                        default: f.default.is_some(),
                    })
                    .collect();
                let has_no = format!("`{}` has no field", self.own_name(id));
                self.write_object(w, 1, &parts, 1, &has_no);
                let given = parts.iter().enumerate().filter(|(_, p)| !p.default);
                let given: Vec<String> = given
                    .map(|(i, p)| format!("{}: {}", p.name, self.field_value(i, p)))
                    .collect();
                w.line(1, format!("T0 value = T0{{{}}}", given.join(", ")));
                for (i, p) in parts.iter().enumerate().filter(|(_, p)| p.default) {
                    let found = match p.ty {
                        Ty::Opt(_) => format!("if has{i}: value.{0} = field{i}", p.name),
                        _ => format!("value.{0} = field{i} ?? value.{0}", p.name),
                    };
                    w.line(1, &found);
                }
                w.line(1, "return value");
            }
            Kind::Enum(variants) => self.write_read_enum(w, variants),
        }
    }

    fn field_value(&self, i: usize, p: &Part) -> String {
        match p.ty {
            Ty::Opt(_) => format!("field{i}"),
            _ => format!("present(field{i})"),
        }
    }

    /// Reads an object into `field0`, `field1`, …; `start` is its first byte. With it `levels` more
    /// objects are open than around the value. `has_no` begins the message for an unknown key.
    fn write_object(
        &self,
        w: &mut Writer,
        depth: usize,
        parts: &[Part],
        levels: usize,
        has_no: &str,
    ) {
        w.line(depth, "int start = reader.at");
        for (i, p) in parts.iter().enumerate() {
            let key = match p.ty {
                Ty::Opt(inner) => self.opts[inner as usize],
                t => t,
            };
            let name = w.name(self.tk(key));
            w.line(depth, format!("?{name} field{i} = none"));
            w.line(depth, format!("bool has{i} = false"));
        }
        w.line(depth, "map[str]bool unknown = {}");
        w.line(
            depth,
            format!("bool more = try reader.enter('{{', '}}', \"an object\", depth + {levels})"),
        );
        w.line(depth, "while more {");
        w.line(depth + 1, "int at = reader.at");
        w.line(depth + 1, "str key = try reader.key()");
        // one `try` for all fields: each one frees all fields that are there before it returns
        w.line(depth + 1, "bool|Err taken = switch key {");
        for (i, p) in parts.iter().enumerate() {
            let step = match p.ty {
                Ty::Opt(_) => "read_optional_field",
                _ => "read_field",
            };
            let fields = format!("mut field{i}, mut has{i}");
            let call = format!("{step}(mut reader, {fields}, key, at, depth + {levels})");
            w.line(depth + 1, format!("case \"{}\": {call}", p.name));
        }
        let names: Vec<&str> = parts.iter().map(|p| p.name).collect();
        let names = names.join(",");
        let seen = format!("key, at, mut unknown, depth + {levels}");
        w.line(
            depth + 1,
            format!("default: reader.unknown({seen}, \"{has_no}\", \"{names}\")"),
        );
        w.line(depth + 1, "}");
        w.line(depth + 1, "_ = try taken");
        w.line(depth + 1, "more = try reader.another('}')");
        w.line(depth, "}");
        write_missing(w, depth, parts);
    }

    fn write_read_enum(&self, w: &mut Writer, variants: &[VariantInfo]) {
        let names: Vec<String> = variants.iter().map(|v| format!("`{}`", v.name)).collect();
        let what = format!("one of {}", names.join(", "));
        w.line(1, "bool alone = reader.next == '\"'");
        w.line(1, "int first = reader.at");
        w.line(
            1,
            format!("str name = try reader.variant(\"{what}\", depth + 1)"),
        );
        w.line(1, "switch name {");
        for v in variants {
            w.line(1, format!("case \"{}\":", v.name));
            if v.fields.is_empty() {
                let form = format!("`{0}` has no values: write \\\"{0}\\\"", v.name);
                w.line(
                    2,
                    format!("if !alone: return err error_at(reader.text, first, \"{form}\")"),
                );
                w.line(2, format!("return T0.{}", v.name));
                continue;
            }
            self.write_read_values(w, v);
        }
        let found = format!("expected {what}, found {{quoted(name)}}");
        w.line(
            1,
            format!("default: return err error_at(reader.text, first, \"{found}\")"),
        );
        w.line(1, "}");
    }

    /// The `case` of a variant with values, behind its name.
    fn write_read_values(&self, w: &mut Writer, v: &VariantInfo) {
        let form = format!(
            "`{0}` has values: write \\{{\\\"{0}\\\": \\{{…\\}}\\}}",
            v.name
        );
        w.line(
            2,
            format!("if alone: return err error_at(reader.text, first, \"{form}\")"),
        );
        let parts: Vec<Part> = (v.fields.iter())
            .map(|&(ty, name)| Part {
                name,
                ty,
                default: false,
            })
            .collect();
        self.write_object(w, 2, &parts, 2, &format!("`{}` has no value", v.name));
        let values = parts.iter().enumerate();
        let values: Vec<String> = values.map(|(i, p)| self.field_value(i, p)).collect();
        w.line(
            2,
            format!("T0 value = T0.{}({})", v.name, values.join(", ")),
        );
        w.line(2, "try reader.end_variant()");
        w.line(2, "return value");
    }

    // ---- put ----

    pub(super) fn write_put(&self, w: &mut Writer, t: Ty) {
        let line = match t {
            Ty::Str => "write_string(mut out, value)",
            Ty::Rune => "write_string(mut out, str(value))",
            Ty::Num(Num::F64) => "put_f64(mut out, value)",
            Ty::List(_) => "put_list(mut out, value)",
            Ty::Map(_) => "put_map(mut out, value)",
            Ty::Opt(_) => "put_optional(mut out, value)",
            t if self.is_json_value(t) => "out += write(value)",
            Ty::Named(id) => return self.write_put_named(w, id),
            _ => "out += \"{value}\"",
        };
        w.line(1, line);
    }

    fn write_put_named(&self, w: &mut Writer, id: u32) {
        match &self.types[id as usize].kind {
            Kind::Struct(fields) => {
                let parts = fields.iter().map(|f| (f.name, format!("value.{}", f.name)));
                write_put_object(w, 1, "", &parts.collect::<Vec<_>>(), "");
            }
            Kind::Enum(variants) => {
                w.line(1, "switch value {");
                for v in variants.iter().filter(|v| v.fields.is_empty()) {
                    w.line(1, format!("case T0.{0}: out += \"\\\"{0}\\\"\"", v.name));
                }
                for v in variants.iter().filter(|v| !v.fields.is_empty()) {
                    let names: Vec<String> = (0..v.fields.len()).map(|i| format!("v{i}")).collect();
                    w.line(1, format!("case T0.{}({}):", v.name, names.join(", ")));
                    let before = format!("\\{{\\\"{}\\\":", v.name);
                    let parts = v.fields.iter().zip(names).map(|(f, n)| (f.1, n));
                    write_put_object(w, 2, &before, &parts.collect::<Vec<_>>(), "\\}");
                }
                w.line(1, "}");
            }
        }
    }
}

/// The error for the first field that has to be there and is not.
fn write_missing(w: &mut Writer, depth: usize, parts: &[Part]) {
    let needed = parts.iter().enumerate().rev();
    let needed = needed.filter(|(_, p)| !p.default && !matches!(p.ty, Ty::Opt(_)));
    w.line(depth, "str missing = \"\"");
    for (i, p) in needed {
        w.line(depth, format!("if !has{i}: missing = \"{}\"", p.name));
    }
    let error = "error_at(reader.text, start, \"the field `{missing}` is missing\")";
    w.line(depth, format!("if missing != \"\": return err {error}"));
}

/// An object between `before` and `after`, which are as they stand in a text.
fn write_put_object(
    w: &mut Writer,
    depth: usize,
    before: &str,
    parts: &[(&str, String)],
    after: &str,
) {
    let mut open = format!("{before}\\{{");
    for (name, value) in parts {
        w.line(depth, format!("out += \"{open}\\\"{name}\\\":\""));
        w.line(depth, format!("put(mut out, {value})"));
        open = ",".into();
    }
    if parts.is_empty() {
        w.line(depth, format!("out += \"{open}\\}}{after}\""));
    } else {
        w.line(depth, format!("out += \"\\}}{after}\""));
    }
}
