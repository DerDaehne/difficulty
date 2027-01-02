//! Functions of the standard library that depend on what a type is made of: a program has no
//! reflection, so the compiler writes their bodies for each type, in difficulty. They are checked
//! like any other text and only call what the file of the library has. Types stand in them as `T0`
//! (the type itself), `T1`, …, which the driver replaces by their keys.

use super::*;
use crate::generics::Derived;

/// The modules with functions whose body the compiler writes.
const MODULES: [&str; 4] = ["cli", "csv", "http", "json"];

/// A function whose body the compiler writes instead of copying the one in `std/*.dif`.
#[derive(Clone, Copy)]
enum Work {
    JsonRead,
    JsonPut,
    CliFill,
    CliConverted,
    CsvReadRows,
    CsvConverted,
    CsvPutRows,
    CsvPut,
    HttpAnswered,
    HttpContent,
}

#[derive(Default)]
pub(super) struct Writer {
    text: String,
    env: Vec<(String, String)>,
}

impl Writer {
    pub(super) fn line(&mut self, depth: usize, line: impl AsRef<str>) {
        self.text.push_str(&"\t".repeat(depth));
        self.text.push_str(line.as_ref());
        self.text.push('\n');
    }

    /// The name for the type with this key.
    pub(super) fn name(&mut self, key: String) -> String {
        if let Some((name, _)) = self.env.iter().find(|e| e.1 == key) {
            return name.clone();
        }
        let name = format!("T{}", self.env.len());
        self.env.push((name.clone(), key));
        name
    }
}

impl<'a> Checker<'a> {
    fn work(&self, module: usize, name: &str) -> Option<Work> {
        match (self.whole.files.list[module].std?, name) {
            ("json", "read") => Some(Work::JsonRead),
            ("json", "put") => Some(Work::JsonPut),
            ("cli", "fill") => Some(Work::CliFill),
            ("cli", "converted") => Some(Work::CliConverted),
            ("csv", "read_rows") => Some(Work::CsvReadRows),
            ("csv", "converted") => Some(Work::CsvConverted),
            ("csv", "put_rows") => Some(Work::CsvPutRows),
            ("csv", "put") => Some(Work::CsvPut),
            ("http", "answered") => Some(Work::HttpAnswered),
            ("http", "content_of") => Some(Work::HttpContent),
            _ => None,
        }
    }

    pub(super) fn is_derived(&self, module: usize, name: &str) -> bool {
        self.work(module, name).is_some()
    }

    pub(super) fn has_derived_bodies(&self, module: usize) -> bool {
        let std = self.whole.files.list[module].std;
        std.is_some_and(|std| MODULES.contains(&std))
    }

    /// The instance `name[t]` of file `module` if the compiler writes it.
    pub(super) fn derived(&mut self, module: usize, name: &str, t: Ty) -> Option<Derived> {
        let work = self.work(module, name)?;
        if self.is_hidden(t, 0) {
            return None;
        }
        // the file of the type names it as the program does, `std.json` would not
        let asker = self.cur_mod;
        match t {
            Ty::Named(id) if !self.is_secret(t) => self.cur_mod = self.module_of_type(id),
            _ => {}
        }
        let no_form = match work {
            Work::JsonRead | Work::JsonPut => self.no_json_form(t).into_iter().collect(),
            Work::CliFill => self.no_cli_form(t),
            Work::CsvReadRows | Work::CsvPutRows => self.no_csv_form(t).into_iter().collect(),
            Work::CliConverted | Work::CsvConverted | Work::CsvPut => Vec::new(),
            // `json` finds what has no form, in the call inside of the body
            Work::HttpAnswered | Work::HttpContent => Vec::new(),
        };
        self.cur_mod = asker;
        if !no_form.is_empty() {
            return Some(Derived::NoForm(no_form));
        }
        let mut w = Writer::default();
        let own = w.name(self.tk(t));
        w.line(
            0,
            match work {
                Work::JsonRead => format!("{own}|Err read(mut Reader reader, int depth) {{"),
                Work::JsonPut => format!("void put(mut str out, {own} value) {{"),
                Work::CliFill => format!("{own}|Err fill(mut Line line) {{"),
                Work::CliConverted => format!("{own}|Err converted(Field field, str text) {{"),
                Work::CsvReadRows => format!("[]{own}|Err read_rows(mut Reader reader) {{"),
                Work::CsvConverted => format!("{own} converted(mut Reader reader, int column) {{"),
                Work::CsvPutRows => format!("void put_rows(mut Writer writer, []{own} rows) {{"),
                Work::CsvPut => format!("void put(mut Writer writer, {own} value) {{"),
                Work::HttpAnswered => format!("{own}|Err answered(Response response, str url) {{"),
                Work::HttpContent => format!("Content content_of({own} value) {{"),
            },
        );
        match work {
            Work::JsonRead => self.write_read(&mut w, t),
            Work::JsonPut => self.write_put(&mut w, t),
            Work::CliFill => self.write_fill(&mut w, t),
            Work::CliConverted => self.write_converted(&mut w, t),
            Work::CsvReadRows => self.write_read_rows(&mut w, t),
            Work::CsvConverted => self.write_converted_cell(&mut w, t),
            Work::CsvPutRows => self.write_put_rows(&mut w, t),
            Work::CsvPut => self.write_put_cell(&mut w, t),
            Work::HttpAnswered => self.write_answered(&mut w, t),
            Work::HttpContent => write_content(&mut w, t),
        }
        w.line(0, "}");
        Some(Derived::Body {
            text: w.text,
            env: w.env,
        })
    }

    /// What an answer of `std.http` gives at a place of this type.
    fn write_answered(&self, w: &mut Writer, t: Ty) {
        let value = match t {
            Ty::Str => "response.body",
            t if self.is_declared_in("http", "Response", t) => "response",
            _ => "from_json(response, url)",
        };
        w.line(1, format!("return {value}"));
    }

    /// The name as the declaration has it, like a printed value shows it.
    pub(super) fn own_name(&self, id: u32) -> &str {
        generics::base_of(self.types[id as usize].name)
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
}

/// How `http.post` sends a value of this type.
fn write_content(w: &mut Writer, t: Ty) {
    let content = match t {
        Ty::Str => "Content{kind: PLAIN, text: value}",
        _ => "json_content(value)",
    };
    w.line(1, format!("return {content}"));
}
