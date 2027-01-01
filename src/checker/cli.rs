//! How `std.cli` learns the fields of a type: the bodies of `fill[T]` and `converted[T]`
//! (`derive.rs`), and the messages for fields that no command line can fill.

use super::derive::Writer;
use super::*;
use crate::generics::NoForm;
use crate::lexer;

/// How a field takes its value, by its type without `?` and `[]`.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Single,
    Optional,
    Several,
}

/// A field of the options.
struct Part<'a> {
    name: &'a str,
    /// The name on the command line, without dashes.
    shown: String,
    shape: Shape,
    /// What one value is.
    ty: Ty,
    pos: Pos,
    default: Option<&'a Expr>,
}

impl Part<'_> {
    fn is_option(&self) -> bool {
        self.default.is_some()
    }

    /// Every option name this field may have; whether `bool x = ON` is `--x` or `--no-x` depends
    /// on a value that only the program knows.
    fn option_names(&self) -> Vec<String> {
        let (plain, no) = (self.shown.clone(), format!("no-{}", self.shown));
        match self.default.map(|d| &d.kind) {
            None => Vec::new(),
            _ if self.ty != Ty::Bool => vec![plain],
            Some(ExprKind::Bool(on)) if self.shape == Shape::Single => {
                vec![if *on { no } else { plain }]
            }
            Some(_) => vec![plain, no],
        }
    }
}

const TYPES_HINT: &str =
    "use str, bool, a whole number, f64, an enum without values, or `?T` or `[]T` of one of them";

impl<'a> Checker<'a> {
    // ---- what no command line can fill ----

    pub(super) fn no_cli_form(&self, t: Ty) -> Vec<NoForm> {
        let fields = match t {
            Ty::Named(id) => match &self.types[id as usize].kind {
                Kind::Struct(_) => Some(self.parts(id)),
                Kind::Enum(_) => None,
            },
            _ => None,
        };
        let Some(parts) = fields else {
            let msg = format!("a command line cannot fill `{}`", self.tn(t));
            let hint = "declare a struct with a field for each argument and option";
            return vec![no_form(None, msg, hint)];
        };
        let mut found = Vec::new();
        let mut good = Vec::new();
        for p in parts {
            match self.bad_field(&p) {
                Some(bad) => found.push(bad),
                None => good.push(p),
            }
        }
        found.extend(self.bad_order(&good));
        found.extend(self.same_option(&good));
        found
    }

    fn parts(&self, id: u32) -> Vec<Part<'a>> {
        let Kind::Struct(fields) = &self.types[id as usize].kind else {
            return Vec::new();
        };
        let part = |f: &FieldInfo<'a>| {
            let (shape, ty) = match f.ty {
                Ty::Opt(i) => (Shape::Optional, self.opts[i as usize]),
                Ty::List(i) => (Shape::Several, self.lists[i as usize]),
                t => (Shape::Single, t),
            };
            Part {
                name: f.name,
                shown: f.name.trim_matches('_').replace('_', "-"),
                shape,
                ty,
                pos: f.pos,
                default: f.default,
            }
        };
        fields.iter().map(part).collect()
    }

    /// Where a message about a part of a type stands; the program cannot change the library.
    fn place_in_program(&self, pos: Pos) -> Option<Pos> {
        let offset = pos.offset % self.stride;
        let file = self.whole.files.of_offset(offset);
        let program = self.whole.files.list[file].std.is_none();
        program.then(|| self.pos_at(offset))
    }

    fn bad_field(&self, p: &Part) -> Option<NoForm> {
        let at = self.place_in_program(p.pos);
        if let Some((why, hint)) = self.bad_cli_type(p) {
            let msg = format!("`{}` is `{}`, {why}", p.name, self.shaped(p));
            return Some(no_form(at, msg, hint));
        }
        if p.shown == "help" {
            let msg = format!(
                "`{}` has the name of the option that shows the help",
                p.name
            );
            return Some(no_form(at, msg, "give the field another name"));
        }
        if p.ty == Ty::Bool && !p.is_option() {
            let msg = format!(
                "`{}` has no default, so it would be an argument, but a bool is an option: `--{}`",
                p.name, p.shown
            );
            let hint = match p.shape {
                Shape::Single => format!("bool {} = false", p.name),
                _ => format!("?bool {} = none", p.name),
            };
            return Some(no_form(at, msg, &hint));
        }
        None
    }

    fn shaped(&self, p: &Part) -> String {
        let one = self.tn(p.ty);
        match p.shape {
            Shape::Single => one,
            Shape::Optional => format!("?{one}"),
            Shape::Several => format!("[]{one}"),
        }
    }

    /// What is wrong with the type of a field, and the way out.
    fn bad_cli_type(&self, p: &Part) -> Option<(String, &'static str)> {
        let variants = match p.ty {
            Ty::Bool if p.shape == Shape::Several => {
                let why = "but an option that is on or off has no list of values";
                return Some((why.into(), TYPES_HINT));
            }
            Ty::Str | Ty::Bool | Ty::Int | Ty::Num(Num::F64) => return None,
            Ty::Num(n) if n.in_c().is_none() && p.ty.range().is_some() => return None,
            Ty::Named(id) => self.variants(id),
            _ => &[],
        };
        if variants.is_empty() {
            let why = "and a command line has no form for it";
            return Some((why.into(), TYPES_HINT));
        }
        if let Some(v) = variants.iter().find(|v| !v.fields.is_empty()) {
            let why = format!("and its variant `{}` holds values", v.name);
            return Some((why, "use an enum whose variants hold no values"));
        }
        let (a, b) = same_word(variants)?;
        let why = format!("and its variants `{a}` and `{b}` would be the same word");
        Some((why, "rename one of them"))
    }

    // ---- fill ----

    pub(super) fn write_fill(&self, w: &mut Writer, t: Ty) {
        let Ty::Named(id) = t else { return };
        let parts = self.parts(id);
        let needed = parts.iter().filter(|p| !p.is_option());
        let needed: Vec<String> = needed
            .map(|p| format!("{}: {}", p.name, self.start_value(w, p)))
            .collect();
        w.line(1, format!("T0 value = T0{{{}}}", needed.join(", ")));
        let comments = Comments::new(self, self.types[id as usize].pos);
        let about = literal(&comments.above(self.types[id as usize].pos));
        w.line(1, format!("line.describe({about})"));
        for p in &parts {
            let help = literal(&comments.above(p.pos));
            w.line(1, format!("line.fields.push({})", self.described(p, &help)));
        }
        w.line(1, "try line.read()");
        for (i, p) in parts.iter().enumerate() {
            let take = match p.shape {
                Shape::Single => "single",
                Shape::Optional => "optional",
                Shape::Several => "several",
            };
            let value = format!("value.{}", p.name);
            w.line(
                1,
                format!("{value} = try {take}(line.fields[{i}], {value})"),
            );
        }
        w.line(1, "return value");
    }

    /// A value for a field without default until the command line has given one.
    fn start_value(&self, w: &mut Writer, p: &Part) -> String {
        match (p.shape, p.ty) {
            (Shape::Optional, _) => "none".into(),
            (Shape::Several, _) => "[]".into(),
            (_, Ty::Str) => "\"\"".into(),
            (_, Ty::Named(id)) => {
                let first = self.variants(id).first().map_or("", |v| v.name);
                format!("{}.{first}", w.name(self.tk(p.ty)))
            }
            _ => "0".into(),
        }
    }

    fn variants(&self, id: u32) -> &[VariantInfo<'a>] {
        match &self.types[id as usize].kind {
            Kind::Enum(variants) => variants,
            Kind::Struct(_) => &[],
        }
    }

    /// The `Field` of `std/cli.dif`.
    fn described(&self, p: &Part, help: &str) -> String {
        let (kind, choices) = match p.ty {
            Ty::Bool => ("Flag", String::new()),
            Ty::Str => ("Text", String::new()),
            Ty::Num(Num::F64) => ("Number", String::new()),
            Ty::Named(id) => {
                let words = self.variants(id).iter().map(|v| literal(&word(v.name)));
                ("Word", words.collect::<Vec<_>>().join(", "))
            }
            _ => ("Whole", String::new()),
        };
        let value = format!("value.{}", p.name);
        let mut parts = vec![format!("kind: {kind}"), format!("help: {help}")];
        let mut name = literal(&p.shown);
        if p.is_option() {
            parts.push("is_option: true".into());
        } else if p.shape == Shape::Single {
            parts.push("needed: true".into());
        }
        if p.shape == Shape::Several {
            parts.push("many: true".into());
        }
        if !choices.is_empty() {
            parts.push(format!("choices: [{choices}]"));
        }
        match p.shape {
            _ if !p.is_option() => {}
            Shape::Optional if p.ty == Ty::Bool => parts.push("both: true".into()),
            Shape::Single if p.ty == Ty::Bool => {
                name = format!("flag_name({name}, {value})");
                parts.push(format!("sets: \"{{!{value}}}\""));
            }
            Shape::Single => parts.push(format!("preset: preset([{choices}], \"{{{value}}}\")")),
            Shape::Optional => parts.push(format!("preset: preset_optional([{choices}], {value})")),
            Shape::Several => parts.push(format!("preset: preset_list([{choices}], {value})")),
        }
        format!("Field{{name: {name}, {}}}", parts.join(", "))
    }

    // ---- converted ----

    pub(super) fn write_converted(&self, w: &mut Writer, t: Ty) {
        let line = match t {
            Ty::Str => "return text".into(),
            Ty::Bool => "return text == \"true\"".into(),
            Ty::Num(Num::F64) => "return field.float(text)".into(),
            Ty::Num(Num::U64) => "return field.large(text)".into(),
            Ty::Named(id) => return write_word(w, self.variants(id)),
            _ => {
                let (low, high) = t.range().unwrap_or((0, 0));
                let value = format!("field.whole(text, {low}, {high})");
                match t {
                    Ty::Num(n) => format!("return {}(try {value})", n.name()),
                    _ => format!("return {value}"),
                }
            }
        };
        w.line(1, line);
    }
}

fn write_word(w: &mut Writer, variants: &[VariantInfo]) {
    w.line(1, "switch text {");
    for v in variants {
        w.line(
            1,
            format!("case \"{}\": return T0.{}", word(v.name), v.name),
        );
    }
    w.line(1, "default: return err field.wrong(text)");
    w.line(1, "}");
}

fn no_form(at: Option<Pos>, msg: String, hint: &str) -> NoForm {
    NoForm {
        id: "R28.no_cli_form",
        at,
        msg,
        hint: hint.to_string(),
    }
}

/// `DarkBlue` is written `dark-blue` on a command line.
fn word(variant: &str) -> String {
    let mut out = String::new();
    let mut before = '-';
    for c in variant.chars() {
        if c.is_ascii_uppercase() && (before.is_ascii_lowercase() || before.is_ascii_digit()) {
            out.push('-');
        }
        out.push(if c == '_' {
            '-'
        } else {
            c.to_ascii_lowercase()
        });
        before = c;
    }
    out
}

/// Two variants with one word, or with words that only differ in dashes.
fn same_word<'v>(variants: &[VariantInfo<'v>]) -> Option<(&'v str, &'v str)> {
    let mut seen: HashMap<String, &str> = HashMap::new();
    variants.iter().find_map(|v| {
        let before = seen.insert(word(v.name).replace('-', ""), v.name)?;
        Some((before, v.name))
    })
}

impl<'a> Checker<'a> {
    /// Arguments have only their place: behind one that may be missing none can be needed, and
    /// behind a list none gets a value.
    fn bad_order(&self, parts: &[Part]) -> Vec<NoForm> {
        let mut found = Vec::new();
        let mut open: Option<&Part> = None;
        for p in parts.iter().filter(|p| !p.is_option()) {
            let at = self.place_in_program(p.pos);
            match open {
                Some(o) if o.shape == Shape::Several => {
                    let msg = format!(
                        "the argument `{}` never gets a value: `{}` in front of it takes all that are left",
                        p.name, o.name
                    );
                    found.push(no_form(at, msg, &format!("move `{}` to the end", o.name)));
                    continue;
                }
                Some(o) if p.shape == Shape::Single => {
                    let msg = format!(
                        "the argument `{}` is needed, but `{}` in front of it may be missing",
                        p.name, o.name
                    );
                    let hint = format!(
                        "move `{}` in front of `{}`, or give it a default, which makes it an option",
                        p.name, o.name
                    );
                    found.push(no_form(at, msg, &hint));
                }
                _ => {}
            }
            if p.shape != Shape::Single {
                open = Some(p);
            }
        }
        found
    }

    fn same_option(&self, parts: &[Part]) -> Vec<NoForm> {
        let mut seen: HashMap<String, &str> = HashMap::new();
        let mut found = Vec::new();
        for p in parts {
            for name in p.option_names() {
                let Some(other) = seen.insert(name.clone(), p.name) else {
                    continue;
                };
                let msg = format!("`{}` and `{other}` are both the option `--{name}`", p.name);
                let at = self.place_in_program(p.pos);
                found.push(no_form(at, msg, "give one of them another name"));
            }
        }
        found
    }
}

/// The comments of the file with a declaration.
struct Comments<'t> {
    text: &'t str,
    /// The offset of the file.
    start: u32,
    stride: u32,
    starts: Vec<usize>,
}

impl<'t> Comments<'t> {
    fn new(checker: &Checker<'t>, pos: Pos) -> Self {
        let files = checker.whole.files;
        let file = files.of_offset(pos.offset % checker.stride);
        let text = files.text(file);
        let spans = lexer::comments(text);
        Comments {
            text,
            start: files.list[file].offset,
            stride: checker.stride,
            starts: spans.into_iter().map(|(from, _)| from).collect(),
        }
    }

    /// The `//` lines directly above the line of `pos`, without their slashes. What shares its
    /// line with the start of its declaration has none: they belong to the declaration.
    fn above(&self, pos: Pos) -> String {
        let at = (pos.offset % self.stride - self.start) as usize;
        let mut lines: Vec<&str> = self.text[..at].split('\n').collect();
        if lines.pop().is_some_and(|before| before.contains('{')) {
            return String::new();
        }
        let mut end = self.text[..at].rfind('\n').map_or(0, |n| n + 1);
        let mut found = Vec::new();
        while let Some(line) = lines.pop() {
            let start = end - line.len() - 1;
            let words = line.trim_start();
            let first = start + line.len() - words.len();
            if !words.starts_with("//") || self.starts.binary_search(&first).is_err() {
                break;
            }
            let words = words[2..].trim_end();
            found.push(words.strip_prefix(' ').unwrap_or(words));
            end = start;
        }
        found.reverse();
        found.join("\n")
    }
}

/// A text as difficulty writes it.
fn literal(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' | '{' | '}' => out.extend(['\\', c]),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out + "\""
}
