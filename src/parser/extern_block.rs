//! `extern "math.h" { f64 cbrt(f64 x) }` (R17): the C functions that a file calls.

use super::*;

/// What goes to C and comes back, for hints.
pub(crate) const C_VALUES: &str =
    "use bool, f64, int, i8, i16, i32, u8, u16, u32, u64, c.int, c.long or c.size";

/// C's own words for number types, and the type here. `long` and `size_t` have one of their own,
/// because their size depends on the machine.
const WORDS_OF_C: &[(&str, &str)] = &[
    ("double", "f64"),
    ("long", "c.long"),
    ("long int", "c.long"),
    ("size_t", "c.size"),
    ("signed int", "c.int"),
    ("unsigned", "u32"),
    ("unsigned int", "u32"),
    ("short", "i16"),
    ("unsigned short", "u16"),
    ("signed char", "i8"),
    ("unsigned char", "u8"),
    ("long long", "int"),
    ("unsigned long long", "u64"),
    ("_Bool", "bool"),
    ("int8_t", "i8"),
    ("int16_t", "i16"),
    ("int32_t", "i32"),
    ("int64_t", "int"),
    ("uint8_t", "u8"),
    ("uint16_t", "u16"),
    ("uint32_t", "u32"),
    ("uint64_t", "u64"),
];

/// Types of C that a declaration cannot name.
const MISSING_TYPES: &[&str] = &["float", "long double", "char"];

/// Words before a type of C that are no part of it.
const NO_TYPES: &[&str] = &["const", "static", "extern", "inline"];

impl Parser<'_> {
    /// Puts the functions of the block into `extern_fns`.
    pub(super) fn extern_block(&mut self) -> Option<()> {
        self.bump(); // extern
        let header = self.extern_header()?;
        self.mark(self.pos(), Mark::Block);
        if !self.expect_op("{") {
            return None;
        }
        if !matches!(self.peek(), Tok::Nl) && !self.is_op("}") {
            let hint = "put each C function on its own line".to_string();
            let msg = "the line goes on behind the `{`, but each function of an `extern` block has its own line";
            self.err("R17.extern_form", self.pos(), msg, Some(hint));
            return self.bail();
        }
        self.skip_nl();
        while !self.is_op("}") && *self.peek() != Tok::Eof {
            let before = self.i;
            let f = self.unit(|p| p.extern_fn(&header.name));
            self.extern_fns.extend(f.map(Decl::Func));
            if self.i == before {
                self.bump(); // never loop without progress
            }
        }
        self.headers.push(header);
        self.expect_op("}").then_some(())
    }

    fn extern_header(&mut self) -> Option<CHeader> {
        let pos = self.pos();
        let Tok::Str(parts) = self.peek() else {
            let hint = "name the header before the functions: extern \"math.h\" {".to_string();
            let msg = "`extern` does not say which C header declares the functions";
            self.err("R17.header", pos, msg, Some(hint));
            return None;
        };
        let (name, plain) = self.plain_string(parts);
        let inner = name.trim_matches(['<', '>']);
        let part = |c: char| c.is_ascii_alphanumeric() || "_-+./".contains(c);
        let is_file = !inner.is_empty() && plain && inner.chars().all(part);
        if is_file && inner.contains('.') && inner == name {
            self.bump();
            return Some(CHeader { name, pos });
        }
        let hint = match inner {
            _ if !is_file || inner == "C" => "extern \"math.h\" {".to_string(),
            _ if inner.contains('.') => format!("extern \"{inner}\" {{"),
            _ => format!("extern \"{inner}.h\" {{"),
        };
        let msg = match plain {
            true => format!("`{}` is not the name of a C header", flat(&name)),
            false => "the name of this header contains `{…}`, but a header name is plain text"
                .to_string(),
        };
        self.err("R17.header", pos, msg, Some(hint));
        None
    }

    fn extern_fn(&mut self, header: &str) -> Option<Func> {
        if self.is_kw("pub") {
            let hint = "remove pub; a pub function of this file can call it for others".to_string();
            let msg = "this `pub` is inside an `extern` block, but only a declaration at the top level can be public";
            self.err("R16.pub_inner", self.pos(), msg, Some(hint));
            return None;
        }
        let ret = self.extern_type(&["("])?;
        let (name, pos) = self.name()?;
        if !self.is_op("(") {
            let msg = format!("`{name}` is not followed by its parameters in `( )`");
            let hint = "an `extern` block declares C functions only, like f64 cbrt(f64 x)";
            self.err("R17.extern_form", pos, msg, Some(hint.into()));
            return None;
        }
        let params = self.extern_params(&name)?;
        if self.is_op("{") {
            let msg = format!("`{name}` has a body, but the function is written in C");
            let hint = "end the line behind the `)`".to_string();
            self.err("R17.extern_form", self.pos(), msg, Some(hint));
            return None;
        }
        if name == "main" {
            let msg = "`main` is where a program starts, not a C function to call";
            self.err("R17.extern_form", pos, msg, Some("remove it".into()));
        }
        let body = Block {
            stmts: Vec::new(),
            pos: self.pos(),
        };
        Some(Func {
            ret,
            recv: None,
            name,
            pos,
            mut_self: None,
            params,
            body,
            tparams: Vec::new(),
            inst: Inst::default(),
            header: Some(header.to_string()),
        })
    }

    fn extern_params(&mut self, function: &str) -> Option<Vec<Param>> {
        let open = self.pos();
        self.mark(open, Mark::List);
        self.bump(); // (
        if self.is_kw("void") && *self.peek_n(1) == Tok::Op(")") {
            let hint = format!("{function}()");
            let msg =
                format!("`void` is in the parameter list of `{function}`, but is not a parameter");
            self.err("S1.empty_params", self.pos(), msg, Some(hint));
            return None;
        }
        let mut params = Vec::new();
        while !self.is_op(")") {
            params.push(self.extern_param(function)?);
            if !self.is_op(",") {
                break;
            }
            self.bump(); // a trailing comma is allowed
        }
        self.close(open, ")").then_some(params)
    }

    fn extern_param(&mut self, function: &str) -> Option<Param> {
        if self.is_op(".") && *self.peek_n(1) == Tok::Op(".") {
            let msg = format!(
                "`{function}` takes any number of arguments (`...`), which cannot be declared yet"
            );
            let hint = "only C functions with a fixed number of parameters can be called";
            self.err("R17.extern_type", self.pos(), msg, Some(hint.into()));
            return None;
        }
        let from = self.pos().offset;
        let ty = self.extern_type(&[",", ")"])?;
        if self.is_op(",") || self.is_op(")") {
            let written = flat(self.text(from, self.last_end));
            let msg = format!("the parameter `{written}` of `{function}` has no name");
            let hint = format!("write a name behind the type: {written} x");
            self.err("R17.extern_form", self.pos(), msg, Some(hint));
            return None;
        }
        let (name, pos) = self.name()?;
        self.no_default(
            &format!("the C function `{function}`"),
            "remove the default; a function of this file can have the option and call it",
        );
        Some(Param {
            ty,
            name,
            pos,
            mut_pos: None,
            default: None,
        })
    }

    /// The type before a name, which `ends` follow. The forms of C and those that are pointers in
    /// C get their message here; what the type of a name is, only the checker knows.
    fn extern_type(&mut self, ends: &[&str]) -> Option<TypeRef> {
        let start = self.i;
        let mut end = start;
        while !matches!(self.t[end].tok, Tok::Nl | Tok::Eof | Tok::Semi)
            && !matches!(self.t[end].tok, Tok::Op(o) if ends.contains(&o))
        {
            end += 1;
        }
        let name_at = end.saturating_sub(1).max(start);
        let span = |from: usize, to: usize| match to > from {
            true => self.text(self.t[from].pos.offset, self.t[to - 1].end),
            false => "",
        };
        let (written, name) = (span(start, name_at), span(name_at, end));
        let Some((msg, hint)) = self.word_of_c(start..end, written, name, span(start, end)) else {
            return Some(self.type_ref());
        };
        self.err("R17.extern_type", self.pos(), msg, Some(hint));
        None
    }

    /// Message and hint for the type `written` before `name`, if only C writes it so; `all` is both.
    fn word_of_c(
        &self,
        tokens: std::ops::Range<usize>,
        written: &str,
        name: &str,
        all: &str,
    ) -> Option<(String, String)> {
        let (written, name, all) = (&flat(written), &flat(name), &flat(all));
        let words = |text: &str| WORDS_OF_C.iter().find(|w| w.0 == text).map(|w| w.1);
        let has = |tok: Tok| self.t[tokens.clone()].iter().any(|t| t.tok == tok);
        Some(if has(Tok::Op("*")) {
            let msg = format!("`{written}` is a pointer, which cannot go to C or come back yet");
            (msg, C_VALUES.to_string())
        } else if has(Tok::Kw("mut")) {
            let msg = format!("`mut` makes `{name}` a pointer in C, which cannot go to C yet");
            (
                msg,
                "remove mut, if the C function takes the value itself".into(),
            )
        } else if has(Tok::Kw("struct")) || has(Tok::Kw("enum")) {
            let msg = format!("`{written}` is neither a number nor `bool`, so it cannot go to C");
            (msg, C_VALUES.to_string())
        } else if let Some(word) = NO_TYPES
            .iter()
            .find(|w| written.split(' ').any(|v| v == **w))
        {
            let msg = format!("`{word}` is a word of C, which says nothing about a call");
            (msg, format!("remove {word}"))
        } else if let Some(ty) = words(all) {
            let msg = format!("`{all}` is a type of C; here it is called `{ty}`");
            (msg, format!("{ty} x"))
        } else if let Some(ty) = words(written) {
            let msg = format!("`{written}` is a type of C; here it is called `{ty}`");
            (msg, format!("{ty} {name}"))
        } else {
            let word = MISSING_TYPES.iter().find(|w| **w == written)?;
            let msg = format!("`{word}` is a type of C that has no partner in difficulty yet");
            (msg, C_VALUES.to_string())
        })
    }
}
