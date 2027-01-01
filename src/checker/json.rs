//! How `std.json` learns the fields of a type: a program has no reflection, so the compiler writes
//! the bodies of `read[T]` and `put[T]` for each type a program decodes or encodes, in difficulty.
//! They are checked like any other text and only call what `std/json.dif` has. Types stand in them
//! as `T0` (the type itself), `T1`, …, which the driver replaces by their keys.

use super::*;
use crate::generics::{Derived, NoForm};

/// The function bodies that `json.rs` writes instead of copying the ones in `std/json.dif`.
const READ: &str = "read";
const PUT: &str = "put";

/// Why a type cannot be JSON.
enum Reason {
    Function,
    Key(Ty),
    /// `null` would have two meanings in `?T`.
    TwoNulls(Ty),
    Other,
}

struct Writer {
    text: String,
    env: Vec<(String, String)>,
}

impl Writer {
    fn line(&mut self, depth: usize, line: impl AsRef<str>) {
        self.text.push_str(&"\t".repeat(depth));
        self.text.push_str(line.as_ref());
        self.text.push('\n');
    }

    fn name(&mut self, key: String) -> String {
        if let Some((name, _)) = self.env.iter().find(|e| e.1 == key) {
            return name.clone();
        }
        let name = format!("T{}", self.env.len());
        self.env.push((name.clone(), key));
        name
    }
}

/// A field of a struct or a value of a variant.
struct Part<'a> {
    name: &'a str,
    ty: Ty,
    default: bool,
}

impl<'a> Checker<'a> {
    pub(super) fn is_json_work(&self, module: usize, name: &str) -> bool {
        self.whole.files.list[module].std == Some("json") && (name == READ || name == PUT)
    }

    /// The instance `name[t]` of file `module` if the compiler writes it.
    pub(super) fn derived(&mut self, module: usize, name: &str, t: Ty) -> Option<Derived> {
        if !self.is_json_work(module, name) || self.is_hidden(t, 0) {
            return None;
        }
        // the file of the type names it as the program does, `std.json` would not
        let asker = self.cur_mod;
        if let Ty::Named(id) = t {
            self.cur_mod = self.module_of_type(id);
        }
        let no_form = self.no_json_form(t);
        self.cur_mod = asker;
        if let Some(no_form) = no_form {
            return Some(Derived::NoForm(no_form));
        }
        let mut w = Writer {
            text: String::new(),
            env: Vec::new(),
        };
        let own = w.name(self.tk(t));
        if name == READ {
            w.line(
                0,
                format!("{own}!Err read(mut Reader reader, int depth) {{"),
            );
            self.write_read(&mut w, t);
        } else {
            w.line(0, format!("void put(mut str out, {own} value) {{"));
            self.write_put(&mut w, t);
        }
        w.line(0, "}");
        Some(Derived::Body {
            text: w.text,
            env: w.env,
        })
    }

    /// Does a part of `t` still wait for an instance, or has it an error of its own?
    pub(super) fn has_open_part(&self, t: Ty) -> bool {
        let Ty::Named(id) = t else { return false };
        match &self.types[id as usize].kind {
            Kind::Struct(fields) => fields.iter().any(|f| f.ty == Ty::Err),
            Kind::Enum(variants) => {
                let mut values = variants.iter().flat_map(|v| &v.fields);
                values.any(|f| f.0 == Ty::Err)
            }
        }
    }

    fn is_json_value(&self, t: Ty) -> bool {
        let Ty::Named(id) = t else { return false };
        let file = &self.whole.files.list[self.module_of_type(id)];
        file.std == Some("json") && self.types[id as usize].key == "Value"
    }

    // ---- what has no form ----

    fn no_json_form(&self, t: Ty) -> Option<NoForm> {
        if let Some((part, reason)) = self.bad_part(t) {
            let why = self.why(part, &reason);
            return Some(NoForm {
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
            _ => "give the data a struct of its own, with only what JSON can hold".into(),
        }
    }

    // ---- read ----

    fn write_read(&self, w: &mut Writer, t: Ty) {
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
                self.write_object(w, 1, &parts, 1);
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
    /// objects are open than around the value.
    fn write_object(&self, w: &mut Writer, depth: usize, parts: &[Part], levels: usize) {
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
        w.line(depth + 1, "bool!Err taken = switch key {");
        for (i, p) in parts.iter().enumerate() {
            let step = match p.ty {
                Ty::Opt(_) => "read_optional_field",
                _ => "read_field",
            };
            let fields = format!("mut field{i}, mut has{i}");
            let call = format!("{step}(mut reader, {fields}, key, at, depth + {levels})");
            w.line(depth + 1, format!("case \"{}\": {call}", p.name));
        }
        let unknown = format!("reader.unknown(key, at, mut unknown, depth + {levels})");
        w.line(depth + 1, format!("default: {unknown}"));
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
        self.write_object(w, 2, &parts, 2);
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

    fn write_put(&self, w: &mut Writer, t: Ty) {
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
