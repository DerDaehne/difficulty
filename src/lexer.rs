//! Lexer (spec §1). Produces tokens with positions, the `Nl` token for statement
//! ends (§1.3) and lexical diagnostics L1–L8.

use crate::diag::{Diag, Fix, Pos};

mod span;
pub use span::{int_text, unit_size};

/// The unit of a span of time (§1.4): `s` in `5s`. The value next to it is in nanoseconds.
pub type Unit = Option<&'static str>;

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Ident(String),
    Kw(&'static str),
    Int(u128, Unit),
    Float(String),
    /// A rune literal: one Unicode code point (§1.4).
    Rune(u32),
    Str(Vec<StrPart>),
    Op(&'static str),
    Semi,
    Nl,
    Eof,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StrPart {
    Lit(String),
    /// Tokens of an interpolation `{expr}`, ending with `Eof`.
    Expr(Vec<Token>),
    /// `{expr:format}`, a removed form (§1.4) kept for its message.
    Fmt(Vec<Token>, Fmt),
}

/// The removed format of an interpolation `{x:spec}` (§1.4), kept only so the checker can
/// report it with the method that replaces it (`S1.format_spec`).
#[derive(Debug, Clone, PartialEq)]
pub struct Fmt {
    /// The `:`.
    pub pos: Pos,
    /// The expression before `:`, trimmed, and the text after it.
    pub expr: String,
    pub spec: String,
    /// Offsets of the expression's first byte and of the closing `}`: what a fix replaces.
    pub from: u32,
    pub to: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub tok: Tok,
    pub pos: Pos,
    /// Byte offset just after the token.
    pub end: u32,
}

/// Keywords, reserved words and reserved literals (spec §1.5): never names.
pub const KEYWORDS: &[&str] = &[
    "const", "struct", "enum", "if", "else", "while", "for", "in", "break", "continue", "return",
    "switch", "case", "default", "try", "or", "mut", "use", "pub", "test", "extern", "void",
    "self", "defer", "true", "false", "none", "some", "ok", "err",
];

/// Operators and punctuation, longest first.
const OPS: &[&str] = &[
    "<<=", ">>=", "+%", "-%", "*%", "<<", ">>", "==", "!=", "<=", ">=", "&&", "||", "??", "+=",
    "-=", "*=", "/=", "%=", "&=", "|=", "^=", "++", "--", "+", "-", "*", "/", "%", "&", "|", "^",
    "~", "!", "?", "<", ">", "=", "(", ")", "[", "]", "{", "}", ",", ".", ":",
];

/// A line that ends with one of these continues on the next line (§1.3, rule 2).
const CONTINUES: &[&str] = &[
    "+", "-", "*", "/", "%", "+%", "-%", "*%", "&", "|", "^", "<<", ">>", "==", "!=", "<", "<=",
    ">", ">=", "&&", "||", "??", "=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=",
    ",",
];

/// Turns raw bytes into text; UTF-16 with a byte order mark and invalid UTF-8 are `L1`.
pub fn decode(bytes: &[u8]) -> Result<&str, Diag> {
    // `FF FE 00 00` marks UTF-32; its encoding is not guessed
    if matches!(bytes, [0xFF, 0xFE, ..] | [0xFE, 0xFF, ..]) && !bytes.starts_with(b"\xFF\xFE\0\0") {
        let start = Pos {
            line: 1,
            col: 1,
            offset: 0,
        };
        let msg = "this file is UTF-16, source files are UTF-8";
        return Err(Diag::new("L1.utf16", start, msg).hint("save the file as UTF-8"));
    }
    std::str::from_utf8(bytes).map_err(|e| {
        let at = e.valid_up_to();
        let before = &bytes[..at];
        let line = before.iter().filter(|&&b| b == b'\n').count() as u32 + 1;
        let line_start = before
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |i| i + 1);
        let col = String::from_utf8_lossy(&before[line_start..])
            .chars()
            .count() as u32
            + 1;
        Diag::new(
            "L1.invalid_utf8",
            Pos {
                line,
                col,
                offset: at as u32,
            },
            format!("byte 0x{:02X} is not valid UTF-8", bytes[at]),
        )
        .hint("save the file as UTF-8")
    })
}

/// Is a number, as it is written, one without the prefix of another base?
pub(crate) fn is_decimal(written: &str) -> bool {
    !["0x", "0o", "0b"].iter().any(|p| written.starts_with(p))
}

pub fn lex(src: &str) -> (Vec<Token>, Vec<Diag>) {
    let mut lx = Lexer::new(
        src,
        Pos {
            line: 1,
            col: 1,
            offset: 0,
        },
        false,
    );
    lx.run();
    (lx.toks, lx.diags)
}

/// The byte ranges of the comments of `src` in source order, without the line end.
pub fn comments(src: &str) -> Vec<(usize, usize)> {
    let start = Pos {
        line: 1,
        col: 1,
        offset: 0,
    };
    let mut lx = Lexer::new(src, start, false);
    lx.run();
    (lx.comments.iter())
        .map(|&(from, to)| (from as usize, to as usize))
        .map(|(from, to)| (from, from + src[from..to].trim_end_matches('\r').len()))
        .collect()
}

struct Lexer<'a> {
    src: &'a str,
    chars: Vec<(usize, char)>,
    i: usize,
    line: u32,
    col: u32,
    base: u32,
    /// Inside an interpolation: no `Nl` tokens.
    fragment: bool,
    brackets: Vec<char>,
    /// Names with non-ASCII letters already reported (L1).
    foreign_words: Vec<String>,
    toks: Vec<Token>,
    diags: Vec<Diag>,
    comments: Vec<(u32, u32)>,
}

impl<'a> Lexer<'a> {
    fn new(src: &'a str, start: Pos, fragment: bool) -> Self {
        Lexer {
            src,
            chars: src.char_indices().collect(),
            i: 0,
            line: start.line,
            col: start.col,
            base: start.offset,
            fragment,
            brackets: Vec::new(),
            foreign_words: Vec::new(),
            toks: Vec::new(),
            diags: Vec::new(),
            comments: Vec::new(),
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.i).map(|&(_, c)| c)
    }

    fn peek_at(&self, n: usize) -> Option<char> {
        self.chars.get(self.i + n).map(|&(_, c)| c)
    }

    fn byte(&self) -> u32 {
        self.chars.get(self.i).map_or(self.src.len(), |&(b, _)| b) as u32 + self.base
    }

    fn pos(&self) -> Pos {
        Pos {
            line: self.line,
            col: self.col,
            offset: self.byte(),
        }
    }

    fn adv(&mut self) {
        if let Some(c) = self.peek() {
            self.i += 1;
            if c == '\n' {
                self.line += 1;
                self.col = 1;
            } else {
                self.col += 1;
            }
        }
    }

    fn push(&mut self, tok: Tok, pos: Pos) {
        let end = self.byte();
        self.toks.push(Token { tok, pos, end });
    }

    /// The source from the byte offset `from` up to here.
    fn text_from(&self, from: u32) -> &'a str {
        &self.src[(from - self.base) as usize..(self.byte() - self.base) as usize]
    }

    /// Attaches a fix to the diagnostic just reported.
    fn fix_last(&mut self, offset: u32, end: u32, text: impl Into<String>) {
        if let Some(d) = self.diags.last_mut() {
            d.fix = Some(Box::new(Fix {
                offset,
                end,
                text: text.into(),
            }));
        }
    }

    fn err(&mut self, code: &'static str, pos: Pos, msg: impl Into<String>, hint: Option<&str>) {
        let mut d = Diag::new(code, pos, msg);
        if let Some(h) = hint {
            d = d.hint(h);
        }
        self.diags.push(d);
    }

    fn run(&mut self) {
        while let Some(c) = self.peek() {
            match c {
                '\n' => self.newline(),
                ' ' | '\t' | '\r' => self.adv(),
                '/' if self.peek_at(1) == Some('/') => {
                    // exactly three slashes; `////` is an ordinary comment
                    let doc = self.peek_at(2) == Some('/') && self.peek_at(3) != Some('/');
                    if self.fragment && !doc {
                        // the comment would swallow the rest of the expression
                        let p = self.pos();
                        self.err(
                            "L2.interp_comment",
                            p,
                            "this comment is inside the `{…}` of a string, which takes only a value",
                            Some("remove the comment; write it on its own line outside the string"),
                        );
                    }
                    if doc {
                        let p = self.pos();
                        // inside an interpolation `//` would swallow the rest of the
                        // expression, so there the slashes go and nothing is fixed
                        let hint = if self.fragment {
                            "the `{…}` of a string takes only a value; remove the slashes"
                        } else {
                            "documentation is the // block directly above the declaration"
                        };
                        let msg = "`///` does not exist: every comment starts with `//`";
                        self.err("L2.doc_comment", p, msg, Some(hint));
                        if !self.fragment {
                            self.fix_last(p.offset, p.offset + 3, "//");
                        }
                    }
                    self.line_comment();
                }
                '/' if self.peek_at(1) == Some('*') => self.block_comment(),
                '"' => self.string(),
                '`' => self.raw_string(),
                '\'' => self.rune(),
                '0'..='9' => self.number(),
                c if c.is_alphabetic() || c == '_' => self.ident(),
                ';' => {
                    let p = self.pos();
                    self.adv();
                    self.push(Tok::Semi, p);
                }
                _ => self.op(),
            }
        }
        let p = self.pos();
        self.push(Tok::Eof, p);
        self.split_spans();
    }

    fn line_comment(&mut self) {
        let from = self.byte();
        while !matches!(self.peek(), None | Some('\n')) {
            self.adv();
        }
        self.comments.push((from, self.byte()));
    }

    fn newline(&mut self) {
        let p = self.pos();
        self.adv();
        self.line_end(p);
    }

    /// The end of a line at `p`: an `Nl` token unless §1.3 continues the line.
    fn line_end(&mut self, p: Pos) {
        if self.fragment || matches!(self.brackets.last(), Some('(') | Some('[')) {
            return;
        }
        match self.toks.last() {
            None => return,
            Some(t) if t.tok == Tok::Nl => return,
            Some(Token {
                tok: Tok::Op(o), ..
            }) if CONTINUES.contains(o) => return,
            _ => {}
        }
        if self.next_line_starts_with_dot() {
            return;
        }
        self.toks.push(Token {
            tok: Tok::Nl,
            pos: p,
            end: p.offset + 1,
        });
    }

    fn next_line_starts_with_dot(&self) -> bool {
        let mut j = self.i;
        while let Some(&(_, c)) = self.chars.get(j) {
            match c {
                ' ' | '\t' | '\r' | '\n' => j += 1,
                '/' if self.chars.get(j + 1).map(|&(_, c)| c) == Some('/') => {
                    while !matches!(self.chars.get(j).map(|&(_, c)| c), None | Some('\n')) {
                        j += 1;
                    }
                }
                '.' => return true,
                _ => return false,
            }
        }
        false
    }

    fn block_comment(&mut self) {
        let p = self.pos();
        self.err(
            "L2.block_comment",
            p,
            "block comments `/* … */` do not exist",
            Some(if self.fragment {
                "the `{…}` of a string takes only a value; remove the comment"
            } else {
                "use // for comments"
            }),
        );
        if !self.src[self.chars[self.i].0..].contains("*/") {
            // never closed: it ends with its line instead of swallowing the file
            self.line_comment();
            return;
        }
        self.adv();
        self.adv();
        let mut line_break = None;
        while let Some(c) = self.peek() {
            if c == '*' && self.peek_at(1) == Some('/') {
                self.adv();
                self.adv();
                break;
            }
            if c == '\n' && line_break.is_none() {
                line_break = Some(self.pos());
            }
            self.adv();
        }
        self.comments.push((p.offset, self.byte()));
        // a comment over several lines ends its line like a line break
        if let Some(q) = line_break {
            self.line_end(q);
        }
    }

    /// A word. Letters outside ASCII are `L1` once per word; the word stays one token.
    fn ident(&mut self) {
        let p = self.pos();
        let start = self.i;
        let mut foreign = None;
        while let Some(c) = self.peek().filter(|&c| c.is_alphanumeric() || c == '_') {
            if !c.is_ascii() && foreign.is_none() {
                foreign = Some((c, self.pos()));
            }
            self.adv();
        }
        let text: String = self.chars[start..self.i].iter().map(|&(_, c)| c).collect();
        if let Some((c, q)) = foreign {
            // a name is reported where it first occurs, not at every use
            if !self.foreign_words.contains(&text) {
                self.foreign_words.push(text.clone());
                self.err(
                    "L1.non_ascii",
                    q,
                    format!("the name `{text}` contains `{c}`, which is not an ASCII letter"),
                    Some("names use ASCII letters, digits and _"),
                );
            }
        }
        let tok = match KEYWORDS.iter().find(|&&k| k == text) {
            Some(k) => Tok::Kw(k),
            None => Tok::Ident(text),
        };
        self.push(tok, p);
    }

    /// Number literals exactly as in spec §1.4; every other form is `L8` and still
    /// one token, so the parser sees no follow-up error.
    fn number(&mut self) {
        let p = self.pos();
        let start = self.i;
        if self.peek() == Some('0')
            && matches!(self.peek_at(1), Some('x' | 'X' | 'o' | 'O' | 'b' | 'B'))
        {
            let mark = self.peek_at(1).unwrap_or('x');
            let (radix, prefix, kind) = match mark.to_ascii_lowercase() {
                'x' => (16, "0x", "a hex"),
                'o' => (8, "0o", "an octal"),
                _ => (2, "0b", "a binary"),
            };
            self.adv();
            self.adv();
            let underscore = self.peek() == Some('_');
            let digits = self.take_digits(|c| c.is_digit(radix));
            if self.unit_behind_prefix(p, &digits, radix, kind) || self.bad_tail(p, kind) {
                return;
            }
            if digits.is_empty() {
                let msg = format!(
                    "`{}` is not a number: it has no digits",
                    self.text_from(p.offset)
                );
                self.err("L8.prefix_no_digits", p, msg, None);
            } else if mark.is_ascii_uppercase() || underscore {
                let msg = format!(
                    "`{}` does not start with `{prefix}` and a digit",
                    self.text_from(p.offset)
                );
                let hint = format!("write {prefix}{}", digits.to_lowercase());
                self.err("L8.prefix_case", p, msg, Some(&hint));
                let text = format!("{prefix}{}", digits.to_lowercase());
                self.fix_last(p.offset, self.byte(), text);
            }
            self.push_int(&digits, radix, p);
            return;
        }
        let int_part = self.take_digits(|c| c.is_ascii_digit());
        let mut text = int_part.clone();
        let mut float = false;
        if self.peek() == Some('.') && matches!(self.peek_at(1), Some(c) if c.is_ascii_digit()) {
            float = true;
            self.adv();
            text.push('.');
            text.push_str(&self.take_digits(|c| c.is_ascii_digit()));
        }
        let exp_digit = |c: Option<char>| matches!(c, Some(c) if c.is_ascii_digit());
        if matches!(self.peek(), Some('e' | 'E'))
            && (exp_digit(self.peek_at(1))
                || (matches!(self.peek_at(1), Some('+' | '-')) && exp_digit(self.peek_at(2))))
        {
            float = true;
            self.adv();
            text.push('e');
            if let Some(s @ ('+' | '-')) = self.peek() {
                text.push(s);
                self.adv();
            }
            while let Some(c) = self.peek().filter(|c| c.is_ascii_digit()) {
                text.push(c);
                self.adv();
            }
            if self.peek() == Some('_') {
                self.skip_word();
                self.exponent_underscore(p);
                self.push(Tok::Float(text), p);
                return;
            }
        }
        if self.unit(p) || self.bad_tail(p, "decimal") {
            return;
        }
        if self.peek() == Some('.')
            && matches!(self.peek_at(1), Some(c) if c.is_alphabetic() || c == '_')
        {
            let raw: String = self.chars[start..self.i].iter().map(|&(_, c)| c).collect();
            let word: String = self.chars[self.i + 1..]
                .iter()
                .map(|&(_, c)| c)
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            let hint = format!("write ({raw}).{word}()");
            let msg = format!("`{raw}.{word}` needs parentheses around the number");
            self.err("L8.method_on_literal", p, msg, Some(&hint));
        }
        if float {
            self.push(Tok::Float(text), p);
            return;
        }
        let raw: String = self.chars[start..self.i].iter().map(|&(_, c)| c).collect();
        if raw.len() > 1 && raw.starts_with('0') {
            let trimmed = int_part.trim_start_matches('0');
            let decimal = if trimmed.is_empty() { "0" } else { trimmed };
            let hint = match u64::from_str_radix(trimmed, 8) {
                Ok(_) => format!("write {decimal}, or 0o{trimmed} for an octal number"),
                Err(_) => format!("write {decimal}"),
            };
            let msg = format!("the number `{raw}` starts with a zero");
            self.err("L8.leading_zero", p, msg, Some(&hint));
        }
        self.push_int(&int_part, 10, p);
    }

    /// `1e1_0`, read up to its end.
    fn exponent_underscore(&mut self, p: Pos) {
        let raw = self.text_from(p.offset);
        let msg = format!("`{raw}` has a `_` in its exponent");
        let (number, exponent) = raw.split_at(raw.find(['e', 'E']).unwrap_or(0));
        let digits = exponent.replace('_', "");
        let hint = (!digits.contains(|c: char| c.is_alphabetic() && !c.eq_ignore_ascii_case(&'e')))
            .then(|| format!("write {number}{digits}"));
        self.err("L8.exponent_underscore", p, msg, hint.as_deref());
    }

    /// Letters, digits or `_` directly after a number: one `L8` for the whole word.
    fn bad_tail(&mut self, p: Pos, kind: &str) -> bool {
        let Some(c) = self.peek().filter(|&c| c.is_alphanumeric() || c == '_') else {
            return false;
        };
        let exponent = kind == "decimal" && matches!(c, 'e' | 'E');
        self.skip_word();
        if exponent && matches!(self.peek(), Some('+' | '-')) {
            self.adv();
        }
        let raw = self.text_from(p.offset);
        let (id, msg) = if exponent {
            (
                "L8.exponent_digits",
                format!("`{raw}` is not a number: no digit follows the `{c}`"),
            )
        } else if kind != "decimal" && c.is_ascii_alphanumeric() {
            (
                "L8.bad_digit",
                format!("`{raw}` contains `{c}`, which is not {kind} digit"),
            )
        } else {
            (
                "L8.number_tail",
                format!("`{raw}` is not a number: `{c}` directly follows the digits"),
            )
        };
        self.err(id, p, msg, None);
        self.push(Tok::Int(0, None), p);
        true
    }

    fn skip_word(&mut self) {
        while matches!(self.peek(), Some(c) if c.is_alphanumeric() || c == '_') {
            self.adv();
        }
    }

    /// Digits accepted by `ok`, with `_` separators removed.
    fn take_digits(&mut self, ok: impl Fn(char) -> bool) -> String {
        let mut s = String::new();
        while let Some(c) = self.peek() {
            if ok(c) {
                s.push(c);
            } else if c != '_' {
                break;
            }
            self.adv();
        }
        s
    }

    fn push_int(&mut self, digits: &str, radix: u32, p: Pos) {
        let mut v: u128 = 0;
        let mut too_big = false;
        for c in digits.chars() {
            v = v * radix as u128 + c.to_digit(radix).unwrap_or(0) as u128;
            if v > u64::MAX as u128 {
                too_big = true;
                v = 0;
                break;
            }
        }
        if too_big {
            let msg = format!(
                "the number `{}` is larger than 2^64 - 1, the largest value of any integer type",
                self.text_from(p.offset)
            );
            self.err("L4.int_too_big", p, msg, None);
        }
        self.push(Tok::Int(v, None), p);
    }

    fn string(&mut self) {
        let p = self.pos();
        self.adv();
        let mut parts = Vec::new();
        let mut lit = String::new();
        loop {
            match self.peek() {
                None | Some('\n') => {
                    self.err(
                        "L5.string_unclosed",
                        p,
                        "string is not closed on this line",
                        Some("add `\"` at the end of the string"),
                    );
                    // the line ends here: brackets opened on it cannot hold the next lines
                    while matches!(self.brackets.last(), Some('(' | '[')) {
                        self.brackets.pop();
                    }
                    break;
                }
                Some('"') => {
                    self.adv();
                    break;
                }
                Some('\\') => self.escape(&mut lit),
                Some('{') => {
                    if !lit.is_empty() {
                        parts.push(StrPart::Lit(std::mem::take(&mut lit)));
                    }
                    match self.interpolation() {
                        Some((toks, Some(f))) => parts.push(StrPart::Fmt(toks, f)),
                        Some((toks, None)) => parts.push(StrPart::Expr(toks)),
                        None => {}
                    }
                }
                Some('}') => {
                    let q = self.pos();
                    self.err(
                        "L6.single_rbrace",
                        q,
                        "single `}` in a string",
                        Some("write \\} for a literal brace"),
                    );
                    self.adv();
                    self.fix_last(q.offset, q.offset + 1, "\\}");
                }
                Some(c) => {
                    lit.push(c);
                    self.adv();
                }
            }
        }
        if !lit.is_empty() {
            parts.push(StrPart::Lit(lit));
        }
        self.push(Tok::Str(parts), p);
    }

    /// A raw string `` `…` `` (§1.4): no escapes, no interpolation. A line break right
    /// after the opening backtick makes it a block; its closing backtick stands alone
    /// and its indentation is cut from every line. One that closes on its line is `L10`
    /// with the plain string as fix.
    fn raw_string(&mut self) {
        let p = self.pos();
        self.adv();
        let mut text = String::new();
        if self.peek() == Some('\n') || (self.peek() == Some('\r') && self.peek_at(1) == Some('\n'))
        {
            if self.peek() == Some('\r') {
                self.adv();
            }
            self.adv();
            let Some(v) = self.raw_block(p) else {
                self.push(Tok::Str(vec![]), p);
                return;
            };
            text = v;
        } else {
            let mut closed = false;
            while let Some(c) = self.peek() {
                if c == '\n' || (c == '\r' && self.peek_at(1) == Some('\n')) {
                    break;
                }
                self.adv();
                if c == '`' {
                    closed = true;
                    break;
                }
                text.push(c);
            }
            if !closed {
                self.err(
                    "L10.raw_unclosed",
                    p,
                    "raw string is not closed on this line",
                    Some("add a backtick at the end of the string"),
                );
                while matches!(self.brackets.last(), Some('(' | '[')) {
                    self.brackets.pop();
                }
            } else {
                let mut plain = String::from('"');
                for c in text.chars() {
                    if matches!(c, '\\' | '"' | '{' | '}') {
                        plain.push('\\');
                    }
                    plain.push(c);
                }
                plain.push('"');
                self.err(
                    "L10.raw_single_line",
                    p,
                    "this raw string is on one line, but a raw string starts with a line break",
                    Some(&plain),
                );
                let end = self.byte();
                self.fix_last(p.offset, end, plain);
            }
        }
        let parts = if text.is_empty() {
            vec![]
        } else {
            vec![StrPart::Lit(text)]
        };
        self.push(Tok::Str(parts), p);
    }

    /// The lines of a block raw string up to the closing backtick; `None` if it never closes.
    fn raw_block(&mut self, p: Pos) -> Option<String> {
        let mut lines: Vec<(Pos, String)> = Vec::new();
        let indent = loop {
            if self.peek().is_none() {
                self.err(
                    "L10.raw_unclosed",
                    p,
                    "raw string is not closed",
                    Some("put a closing backtick alone on its own line"),
                );
                return None;
            }
            let at = self.pos();
            let mut line = String::new();
            while let Some(c) = self.peek_at(line.chars().count()).filter(|&c| c != '\n') {
                line.push(c);
            }
            let n = line.chars().count();
            if line.ends_with('\r') {
                line.pop();
            }
            // the closing backtick: only blanks before it; `.`, `)` or `,` may follow it
            if let Some((ind, tail)) = line.split_once('`') {
                if ind.chars().all(|c| c == ' ' || c == '\t')
                    && (tail.is_empty() || tail.starts_with(['.', ')', ',']))
                {
                    let ind = ind.to_string();
                    for _ in 0..=ind.chars().count() {
                        self.adv();
                    }
                    break ind;
                }
            }
            for _ in 0..n {
                self.adv();
            }
            self.adv();
            lines.push((at, line));
        };
        let mut out = String::new();
        let mut reported = false;
        for (at, line) in lines {
            if let Some(rest) = line.strip_prefix(indent.as_str()) {
                out.push_str(rest);
            } else if !line.chars().all(|c| c == ' ' || c == '\t') && !reported {
                reported = true;
                let lead: String = line
                    .chars()
                    .take_while(|&c| c == ' ' || c == '\t')
                    .collect();
                let found = if lead.is_empty() {
                    "none".to_string()
                } else {
                    describe_indent(&lead)
                };
                self.err(
                    "L10.raw_indent",
                    at,
                    format!(
                        "this line does not begin with the indentation of the closing backtick (expected {}, found {found})",
                        describe_indent(&indent)
                    ),
                    Some("begin every line with exactly the same tabs or spaces as the closing backtick, or move the backtick left"),
                );
            }
            out.push('\n');
        }
        Some(out)
    }

    /// `'a'`, `'\n'`, `'\u{1F600}'`: one code point (§1.4, L9).
    fn rune(&mut self) {
        let p = self.pos();
        self.adv();
        let mut lit = String::new();
        let mut empty = false;
        match self.peek() {
            None | Some('\n') => {}
            Some('\'') => empty = true,
            Some('\\') => self.escape(&mut lit),
            Some(c) => {
                lit.push(c);
                self.adv();
            }
        }
        if self.peek() == Some('\'') {
            self.adv();
            if empty {
                let hint = "write a character between the quotes: 'a'";
                let msg = "`''` holds no character, but a rune is exactly one";
                self.err("L9.rune_empty", p, msg, Some(hint));
            }
        } else if let Some(inside) = self.to_closing_quote() {
            for _ in 0..=inside {
                self.adv();
            }
            let raw = self.text_from(p.offset);
            let hint = format!("write a string: {}", as_string(&raw[1..raw.len() - 1]));
            let msg = format!("`{raw}` holds more than one character, but a rune is exactly one");
            self.err("L9.rune_many", p, msg, Some(&hint));
        } else {
            while !matches!(self.peek(), None | Some('\n')) {
                self.adv();
            }
            let msg = "rune literal is not closed";
            self.err("L9.rune_unclosed", p, msg, Some("add ' at the end"));
        }
        let v = lit.chars().next().map_or(0, |c| c as u32);
        self.push(Tok::Rune(v), p);
    }

    /// How many characters stand before the `'` that closes the rune literal on this line.
    fn to_closing_quote(&self) -> Option<usize> {
        let mut escaped = false;
        self.chars[self.i..]
            .iter()
            .take_while(|(_, c)| *c != '\n')
            .position(|&(_, c)| {
                let closes = c == '\'' && !escaped;
                escaped = c == '\\' && !escaped;
                closes
            })
    }

    fn escape(&mut self, lit: &mut String) {
        let p = self.pos();
        self.adv();
        let c = match self.peek() {
            Some('n') => '\n',
            Some('t') => '\t',
            Some('r') => '\r',
            Some('0') => '\0',
            Some(c @ ('\\' | '"' | '\'' | '{' | '}')) => c,
            Some('u') if self.peek_at(1) == Some('{') => {
                self.adv();
                self.adv();
                let mut hex = String::new();
                while let Some(c) = self.peek().filter(|c| c.is_ascii_hexdigit()) {
                    hex.push(c);
                    self.adv();
                }
                if self.peek() == Some('}') && !hex.is_empty() {
                    self.adv();
                    match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                        Some(c) => lit.push(c),
                        None => {
                            let msg = format!(
                                "`{}` is not a Unicode character",
                                self.text_from(p.offset)
                            );
                            self.err("L6.not_unicode", p, msg, None);
                        }
                    }
                } else {
                    while !matches!(self.peek(), None | Some('\n' | '"' | '}')) {
                        self.adv();
                    }
                    if self.peek() == Some('}') {
                        self.adv();
                    }
                    let msg = format!("`{}` names no character", self.text_from(p.offset));
                    let hint = "write hex digits in braces: \\u{1F600}";
                    self.err("L6.bad_unicode_escape", p, msg, Some(hint));
                }
                return;
            }
            None | Some('\n') => return, // the caller reports the open string (L5)
            Some(c) => {
                self.err(
                    "L6.unknown_escape",
                    p,
                    format!("unknown escape `\\{c}`"),
                    Some("known escapes: \\n \\t \\r \\\\ \\\" \\' \\{ \\} \\0 \\u{…}"),
                );
                return;
            }
        };
        lit.push(c);
        self.adv();
    }

    /// Lexes `{expr}` into its own token list (§1.4).
    fn interpolation(&mut self) -> Option<(Vec<Token>, Option<Fmt>)> {
        let open = self.pos();
        self.adv();
        let start = self.pos();
        let from = self.i;
        loop {
            match self.peek() {
                Some('}') => break,
                None | Some('\n') => return None, // reported as L5 by the caller
                Some('"') if !self.rest_of_line_has('}') => {
                    // the string ends here; the `{` was meant literally or never closed
                    self.err(
                        "L6.brace_unclosed",
                        open,
                        "`{` in a string is not closed",
                        Some("close it with `}`, or write \\{ for a literal brace"),
                    );
                    return None;
                }
                Some(c @ ('"' | '{' | '`')) => {
                    let q = self.pos();
                    self.err(
                        "S1.interp_forbidden",
                        q,
                        format!(
                            "`{}` cannot be used inside the `{{…}}` of a string",
                            if c == '`' { '"' } else { c }
                        ),
                        Some("compute the value in a variable first"),
                    );
                    while !matches!(self.peek(), None | Some('\n') | Some('}')) {
                        self.adv();
                    }
                    if self.peek() == Some('}') {
                        self.adv();
                    }
                    return None;
                }
                Some(_) => self.adv(),
            }
        }
        let a = self.chars[from].0;
        let b = self.chars[self.i].0;
        let mut text = &self.src[a..b];
        self.adv();
        // the earliest of `//`, `/*` and `:` wins: a comment start before any colon makes the
        // whole text an expression with a comment, not an expression with a format
        let comment = [text.find("//"), text.find("/*")]
            .into_iter()
            .flatten()
            .min();
        if comment.is_some_and(|c| format_colon(text).is_none_or(|k| c < k)) {
            let mut sub = Lexer::new(text, start, true);
            sub.run();
            self.diags.extend(sub.diags);
            self.comments.extend(sub.comments);
            return None;
        }
        // a format after `:` no longer exists; it is kept for the checker's message
        let mut fmt = None;
        if let Some(k) = format_colon(text) {
            fmt = Some(Fmt {
                pos: Pos {
                    line: start.line,
                    col: start.col + text[..k].chars().count() as u32,
                    offset: start.offset + k as u32,
                },
                expr: text[..k].trim().to_string(),
                spec: text[k + 1..].to_string(),
                from: start.offset,
                to: start.offset + text.len() as u32,
            });
            text = &text[..k];
        }
        if text.trim().is_empty() {
            self.err(
                "S1.empty_interp",
                open,
                "the `{}` in this string holds no value",
                Some("write \\{\\} for literal braces"),
            );
            return None;
        }
        let mut sub = Lexer::new(text, start, true);
        sub.run();
        self.diags.extend(sub.diags);
        self.comments.extend(sub.comments);
        Some((sub.toks, fmt))
    }

    fn op(&mut self) {
        let p = self.pos();
        let rest = &self.src[self.chars[self.i].0..];
        if let Some(op) = OPS.iter().find(|o| rest.starts_with(**o)) {
            for _ in 0..op.chars().count() {
                self.adv();
            }
            match *op {
                "(" => self.brackets.push('('),
                "[" => self.brackets.push('['),
                "{" => self.brackets.push('{'),
                ")" if self.brackets.last() == Some(&'(') => {
                    self.brackets.pop();
                }
                "]" if self.brackets.last() == Some(&'[') => {
                    self.brackets.pop();
                }
                "}" => {
                    // also closes `(`/`[` left open inside the block
                    while let Some(b) = self.brackets.pop() {
                        if b == '{' {
                            break;
                        }
                    }
                }
                _ => {}
            }
            self.push(Tok::Op(op), p);
            return;
        }
        let c = self.peek().unwrap_or(' ');
        self.adv();
        let space = c.is_whitespace() || self.holds_apart(p);
        let (id, msg, hint) = if is_invisible(c) {
            let hint = match c {
                '\u{FEFF}' if p.offset == 0 => "save the file as UTF-8 without BOM",
                _ if space => "replace it with a normal space",
                _ => "remove it",
            };
            let msg = format!(
                "invisible character U+{:04X} is only allowed in strings and comments",
                c as u32
            );
            ("L1.invisible", msg, Some(hint))
        } else if c.is_ascii() {
            (
                "L1.unexpected_char",
                format!("`{c}` is not used in difficulty"),
                (c == '#').then_some("comments start with //"),
            )
        } else {
            (
                "L1.non_ascii",
                format!("`{c}` is used in the code, but is only allowed in strings and comments"),
                matches!(c, '“' | '”' | '„').then_some("write a string with the plain quote \""),
            )
        };
        self.err(id, p, msg, hint);
        if id == "L1.invisible" {
            let text = if space { " " } else { "" };
            self.fix_last(p.offset, p.offset + c.len_utf8() as u32, text);
        }
    }

    /// Does the invisible character at `p` alone keep two signs from being one token or the
    /// edge of a comment? Parts of a word or number stand like one, so they may join.
    fn holds_apart(&self, p: Pos) -> bool {
        let before = &self.src[..(p.offset - self.base) as usize];
        let before = before.chars().rfind(|&c| !is_invisible(c));
        let mut behind = self.chars[self.i..].iter().map(|&(_, c)| c);
        let behind = behind.find(|&c| !is_invisible(c));
        let Some(pair) = before.zip(behind).map(|(a, b)| String::from_iter([a, b])) else {
            return false;
        };
        OPS.contains(&pair.as_str()) || matches!(pair.as_str(), "//" | "/*" | "*/")
    }

    fn rest_of_line_has(&self, want: char) -> bool {
        self.chars[self.i..]
            .iter()
            .map(|&(_, c)| c)
            .take_while(|&c| c != '\n')
            .any(|c| c == want)
    }
}

/// A character that shows nothing and is no space, tab or line end.
fn is_invisible(c: char) -> bool {
    !matches!(c, ' ' | '\t' | '\r' | '\n')
        && (c.is_whitespace()
            || c.is_control()
            || matches!(c, '\u{200B}'..='\u{200F}' | '\u{2060}' | '\u{FEFF}'))
}

/// The text between the quotes of a rune literal as a string literal. `{expr}` keeps its braces
/// and inserts the value; every other brace is a character.
fn as_string(inner: &str) -> String {
    let mut out = String::from('"');
    let mut rest = inner;
    while let Some(c) = rest.chars().next() {
        let kept = match c {
            '\\' => escape_len(rest),
            '{' => interpolation_len(rest),
            _ => None,
        };
        if kept.is_none() && matches!(c, '"' | '{' | '}') {
            out.push('\\');
        }
        let (text, behind) = rest.split_at(kept.unwrap_or(c.len_utf8()));
        out.push_str(text);
        rest = behind;
    }
    out.push('"');
    out
}

/// The length of the escape `text` starts with: `\n`, `\u{41}`.
fn escape_len(text: &str) -> Option<usize> {
    if text.starts_with("\\u{") {
        return text.find('}').map(|end| end + 1);
    }
    let escaped = text.chars().nth(1)?;
    Some(1 + escaped.len_utf8())
}

/// The length of the `{expr}` `text` starts with, if a string can hold it.
fn interpolation_len(text: &str) -> Option<usize> {
    let len = text.find('}')? + 1;
    let program = format!("void main(): print(\"{}\")", &text[..len]);
    let (toks, lexical) = lex(&program);
    let syntax = crate::parser::marks(&program, &toks, &lexical).diags;
    (lexical.is_empty() && syntax.is_empty()).then_some(len)
}

/// The indentation in words: `1 tab`, `2 tabs`, `4 spaces`, `1 tab and 2 spaces`.
fn describe_indent(ind: &str) -> String {
    let plural = |n: usize, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
    let tabs = ind.chars().filter(|&c| c == '\t').count();
    let spaces = ind.chars().count() - tabs;
    match (tabs, spaces) {
        (0, s) => plural(s, "space"),
        (t, 0) => plural(t, "tab"),
        (t, s) => format!("{} and {}", plural(t, "tab"), plural(s, "space")),
    }
}

/// The `:` that starts the removed format of an interpolation (§1.4): the first one outside
/// brackets and rune literals, so `{f(':')}` and `{xs[i]}` are plain expressions.
fn format_colon(text: &str) -> Option<usize> {
    let mut depth = 0i32;
    let mut chars = text.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '\'' => {
                // a rune literal: up to its closing quote, past an escaped one
                while let Some((_, c)) = chars.next() {
                    match c {
                        '\\' => {
                            chars.next();
                        }
                        '\'' => break,
                        _ => {}
                    }
                }
            }
            ':' if depth == 0 => return Some(i),
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<Tok> {
        lex(src).0.into_iter().map(|t| t.tok).collect()
    }

    fn codes(src: &str) -> Vec<&'static str> {
        lex(src).1.into_iter().map(|d| d.code).collect()
    }

    #[test]
    fn newline_rules() {
        // inside parentheses, after an operator, before a leading dot: no Nl
        assert!(!kinds("f(1,\n2)").contains(&Tok::Nl));
        assert!(!kinds("a +\nb").contains(&Tok::Nl));
        assert!(!kinds("a\n  .b()").contains(&Tok::Nl));
        assert_eq!(kinds("a\nb").iter().filter(|t| **t == Tok::Nl).count(), 1);
        assert_eq!(
            kinds("a\n\n// c\n\nb")
                .iter()
                .filter(|t| **t == Tok::Nl)
                .count(),
            1
        );
    }

    #[test]
    fn lexical_errors() {
        assert_eq!(codes("/* x */"), ["L2"]);
        assert_eq!(codes("x = 1;").len(), 0); // `;` is reported by the parser
        assert_eq!(codes("18446744073709551616"), ["L4"]);
        assert_eq!(codes("18446744073709551615"), [] as [&str; 0]);
        assert_eq!(codes("\"abc"), ["L5"]);
        assert_eq!(codes("\"a\\q\""), ["L6"]);
        assert_eq!(codes("\"a}\""), ["L6"]);
        assert_eq!(codes("010"), ["L8"]);
        assert_eq!(codes("@"), ["L1"]);
        assert_eq!(codes("ä"), ["L1"]);
        // one L1 per word, and the word stays one token
        assert_eq!(codes("größe"), ["L1"]);
        assert_eq!(kinds("größe").len(), 2);
        let d = &lex("\u{FEFF}x").1[0];
        assert!(d.msg.starts_with("invisible character U+FEFF"), "{}", d.msg);
        // \u{…} takes hex digits only
        assert_eq!(codes("\"\\u{1_F600}\""), ["L6"]);
        assert_eq!(codes("\"\\u{1F600}\""), [] as [&str; 0]);
        // an unclosed `{` ends at the string's end, without L5
        assert_eq!(codes("\"a {x\""), ["L6"]);
    }

    #[test]
    fn number_forms() {
        // every form outside the grammar of spec §1.4 is one L8, and one token
        for src in [
            "0X10", "0B11", "0O17", "0x_ff", "0b_1", "0o_7", "0x", "0b", "0o", "0o8", "0o7s",
            "1e1_0", "0b102", "0xfg", "1e", "1e+", "12ab", "0_1", "0_",
        ] {
            assert_eq!(codes(src), ["L8"], "{src}");
            assert_eq!(kinds(src).len(), 2, "{src}");
        }
        for src in [
            "0", "0.5", "1_000", "0xff_ff", "0b1_0", "0o7_7", "1e10", "2.5e-3", "1_0.0_1",
        ] {
            assert_eq!(codes(src), [] as [&str; 0], "{src}");
        }
    }

    #[test]
    fn brackets_close_in_order() {
        // `}` closes a `(` left open in its block, so later lines get their Nl again
        let n = kinds("{ f(\n}\na\nb")
            .iter()
            .filter(|t| **t == Tok::Nl)
            .count();
        assert_eq!(n, 2);
        // an unclosed string ends its line and the brackets opened on it
        let n = kinds("f(\"abc\nb\nc")
            .iter()
            .filter(|t| **t == Tok::Nl)
            .count();
        assert_eq!(n, 2);
    }

    #[test]
    fn raw_strings() {
        let lit = |s: &str| vec![Tok::Str(vec![StrPart::Lit(s.into())])];
        assert_eq!(kinds(r#"`a\"{b}`"#)[..1], lit(r#"a\"{b}"#)[..]);
        assert_eq!(kinds("`\n  a\n\n    b\n  `")[..1], lit("a\n\n  b\n")[..]);
        assert_eq!(kinds("`\r\n  a\r\n\r\n  `")[..1], lit("a\n\n")[..]);
        assert_eq!(kinds("`a\\b`\r\nx")[..1], lit("a\\b")[..]);
        assert_eq!(kinds("`\n  a\n  `.len()")[..1], lit("a\n")[..]);
        assert_eq!(codes("\"{`x\\y`}\""), ["S1"]);
        assert_eq!(codes("`abc`"), ["L10"]);
        assert_eq!(codes("`ab"), ["L10"]);
        assert_eq!(codes("`\n x\n   `"), ["L10"]);
        assert_eq!(kinds("`\n\ta\n\t\tb\n\t`")[..1], lit("a\n\tb\n")[..]);
        assert_eq!(codes("`\n\tx\n\t`"), [] as [&str; 0]);
        assert_eq!(codes("`\n\t\tx\n\ty\n\t\t`"), ["L10"]);
        assert_eq!(codes("`\n    x\n\t`"), ["L10"]);
        let msg = |src: &str| lex(src).1.remove(0).msg;
        assert_eq!(
            msg("`\n        x\n\t\t`"),
            "this line does not begin with the indentation of the closing backtick (expected 2 tabs, found 8 spaces)"
        );
        assert!(msg("`\n\t  x\n      `").ends_with("(expected 6 spaces, found 1 tab and 2 spaces)"));
        assert!(msg("`\nx\n\t`").ends_with("(expected 1 tab, found none)"));
        assert_eq!(codes("`\n    \t\n\t\t`"), [] as [&str; 0]);
        assert_eq!(describe_indent("\t\t"), "2 tabs");
        assert_eq!(describe_indent("    "), "4 spaces");
        assert_eq!(codes("`\n  x"), ["L10"]);
    }

    #[test]
    fn literals_and_interpolation() {
        assert_eq!(
            kinds("1_000 0xff 0b101 2.5 1e3")[..5],
            [
                Tok::Int(1000, None),
                Tok::Int(255, None),
                Tok::Int(5, None),
                Tok::Float("2.5".into()),
                Tok::Float("1e3".into())
            ]
        );
        let toks = kinds("\"fib({i}) = \\{x\\}\"");
        let Tok::Str(parts) = &toks[0] else {
            panic!("no string")
        };
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0], StrPart::Lit("fib(".into()));
        assert!(matches!(&parts[1], StrPart::Expr(t) if t[0].tok == Tok::Ident("i".into())));
        assert_eq!(parts[2], StrPart::Lit(") = {x}".into()));
    }

    #[test]
    fn positions_count_characters() {
        let (toks, _) = lex("\"ä\" x");
        assert_eq!((toks[1].pos.line, toks[1].pos.col), (1, 5));
    }
}
