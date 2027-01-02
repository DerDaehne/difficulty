//! Recursive-descent parser (spec §2, R1–R4, R11, R13 grammar).
//!
//! One cause, one diagnostic (spec §0.1): every statement and declaration is a
//! unit that reports at most its first error; the statements of a block inside it
//! are units of their own. Foreign spellings are recognized as a whole. After an
//! error the rest of the line and a directly following block are skipped. A
//! lexical error that breaks the token stream (L1, L5) silences the parser error
//! it causes in its unit.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::checker::{closest, extra_type_args, flat, is_c_number, STD_MODULES};
use crate::diag::{Diag, Pos};
use crate::files::C_KEY;
use crate::lexer::{int_text, StrPart, Tok, Token};
use crate::std_text;
use crate::value_hint::Unfilled;

pub(crate) mod extern_block;
mod inner_method;
mod marks;
mod missing_use;
pub(crate) mod old_io_err;
mod short;

/// Deepest nesting of blocks and expressions; deeper input is S1, not a stack overflow.
pub(crate) const MAX_DEPTH: u32 = 256;

/// Most binary operators in one expression (a chain is a deep tree as well).
const MAX_OPS: u32 = 1024;

const NUMBER_TYPES: [&str; 9] = ["int", "i8", "i16", "i32", "u8", "u16", "u32", "u64", "f64"];

pub fn parse(src: &str, toks: &[Token], lex: &[Diag]) -> (Module, Vec<Diag>) {
    let (module, diags, _) = parse_in(src, toks, lex, None);
    (module, diags)
}

/// `foreign` holds the generic names of the used modules, `m.max`, once all files are loaded.
pub(crate) fn parse_in(
    src: &str,
    toks: &[Token],
    lex: &[Diag],
    foreign: Option<HashSet<String>>,
) -> (Module, Vec<Diag>, Vec<Unfilled>) {
    let (m, p) = read(src, toks, lex, foreign);
    (m, p.out, p.unfilled)
}

/// The syntax errors, and the places of the forms the tree does not keep (`dif fmt`).
pub(crate) fn marks(src: &str, toks: &[Token], lex: &[Diag]) -> Marks {
    let (_, p) = read(src, toks, lex, None);
    Marks {
        diags: p.out,
        marks: p.marks.into_iter().collect(),
    }
}

/// What the parser tells `dif fmt`.
pub(crate) struct Marks {
    pub diags: Vec<Diag>,
    pub marks: HashMap<u32, Mark>,
}

pub(crate) use marks::{Body, BodyKind, Fits, Gives};

/// What `dif fmt` may write in another way, by the offset of its first token.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Mark {
    /// Parentheses around a whole header or element type.
    Parens,
    /// The bracket before values or parameters that may end with a comma.
    List,
    /// The type before a name in a pattern, as its number of tokens (R10).
    BindType(usize),
    /// The `{` of an `enum` declaration.
    Variants,
    /// The `{` of a block that always spans lines.
    Block,
    /// The `{` or `:` in front of a body that stands on one line if it is short.
    Body(Body),
    /// The `:` of a case with the offset where it ends; `single` if one line may hold it, `inline`
    /// if its value may not stand on a line of its own.
    Case {
        end: u32,
        single: bool,
        inline: bool,
    },
    /// The `(` of `some(x)`, `err(x)` or `ok(x)`, which the word does not need.
    Word { header: bool },
    /// The name of a field whose value is the variable of the same name.
    Field,
    /// A `switch` that gives what its cases return now: `return` belongs in front of it.
    Returned,
    /// The `return` of a case in such a `switch`.
    NeedlessReturn,
    /// The `|` of a type `T|E`, which has no spaces around it.
    ErrorSign,
}

impl Mark {
    /// Is it a call behind a `:` whose type tells whether it is a value?
    pub fn needs_types(&self) -> bool {
        matches!(self, Mark::Body(b) if b.gives == Gives::Unknown)
    }

    pub fn tell(&mut self, value: bool) {
        if let Mark::Body(b) = self {
            if b.gives == Gives::Unknown {
                b.gives = if value {
                    Gives::Value
                } else {
                    Gives::Statement
                };
            }
        }
    }
}

fn read<'a>(
    src: &'a str,
    toks: &'a [Token],
    lex: &[Diag],
    foreign: Option<HashSet<String>>,
) -> (Module, Parser<'a>) {
    let breaks = lex
        .iter()
        .filter(|d| matches!(d.code(), "L1" | "L5"))
        .map(|d| d.pos.offset)
        .collect();
    let mut p = Parser::new(src, toks, breaks);
    p.generics = generic_names(toks);
    p.loaded = foreign.is_some();
    p.generics.extend(foreign.into_iter().flatten());
    (p.types, p.consts) = declared_names(toks);
    (p.modules, p.io_names, p.c_names) = std_names(toks);
    p.own_modules = own_module_names(toks);
    p.modules.extend(p.own_modules.iter().cloned());
    let unbound = missing_use::find(toks, &p.modules);
    p.modules.extend(unbound.modules.iter().cloned());
    p.missing = unbound.modules;
    p.missing_types = RefCell::new(unbound.with_variant);
    let m = p.module();
    p.point_to_the_body();
    (m, p)
}

fn brackets_pair_up(toks: &[Token]) -> bool {
    let mut closers = Vec::new();
    for t in toks {
        match t.tok {
            Tok::Op("(") => closers.push(")"),
            Tok::Op("[") => closers.push("]"),
            Tok::Op("{") => closers.push("}"),
            Tok::Op(c @ (")" | "]" | "}")) if closers.pop() != Some(c) => return false,
            _ => {}
        }
    }
    closers.is_empty()
}

/// The names of the generic declarations: `struct Name[`, `enum Name[` and a function header
/// `T name[…](…) {` at the top level (R27). Found before parsing, because `a[i]` and `Pair[A, B]`
/// read alike until the name is known.
fn generic_names(toks: &[Token]) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut depth = 0i32;
    for (k, t) in toks.iter().enumerate() {
        let at = |j: usize| toks.get(j).map(|t| &t.tok);
        match &t.tok {
            Tok::Op("{") => depth += 1,
            Tok::Op("}") => depth -= 1,
            Tok::Kw("struct" | "enum") if depth == 0 => {
                if let (Some(Tok::Ident(n)), Some(Tok::Op("["))) = (at(k + 1), at(k + 2)) {
                    out.insert(n.clone());
                }
            }
            Tok::Ident(n) if depth == 0 && at(k + 1) == Some(&Tok::Op("[")) => {
                // `name[` … `]` `(` … `)` `{`: a function header
                let mut j = k + 2;
                while !matches!(at(j), Some(Tok::Op("]") | Tok::Nl | Tok::Eof) | None) {
                    j += 1;
                }
                if at(j) != Some(&Tok::Op("]")) || at(j + 1) != Some(&Tok::Op("(")) {
                    continue;
                }
                let mut open = 0;
                j += 1;
                while let Some(tok) = at(j) {
                    match tok {
                        Tok::Op("(") => open += 1,
                        Tok::Op(")") => {
                            open -= 1;
                            if open == 0 {
                                break;
                            }
                        }
                        Tok::Eof => break,
                        _ => {}
                    }
                    j += 1;
                }
                if matches!(at(j + 1), Some(Tok::Op("{" | ":"))) {
                    out.insert(n.clone());
                }
            }
            _ => {}
        }
    }
    out
}

/// The type names (built in, C's `char`, declared, type parameters) and the const names of the
/// file: `[K]V m`, `[N]T a` and `T *p` are told apart from each other and from expressions by them.
fn declared_names(toks: &[Token]) -> (HashSet<String>, HashSet<String>) {
    let builtin = [
        "int", "bool", "str", "rune", "char", "i8", "i16", "i32", "u8", "u16", "u32", "u64", "f32",
        "f64",
    ];
    let mut types: HashSet<String> = builtin.iter().map(|n| n.to_string()).collect();
    let mut consts = HashSet::new();
    let mut depth = 0i32;
    for line in toks.split(|t| t.tok == Tok::Nl) {
        let words: Vec<&Tok> = line.iter().map(|t| &t.tok).collect();
        let mut idents = words.iter().enumerate().filter_map(|(k, t)| match t {
            Tok::Ident(n) => Some((k, n)),
            _ => None,
        });
        match words.first() {
            // on one line the names of fields and values follow, which are no types
            Some(Tok::Kw("struct" | "enum")) => types.extend(
                idents
                    .take_while(|(k, _)| {
                        !words[..*k].iter().any(|t| matches!(t, Tok::Op("{" | "(")))
                    })
                    .map(|(_, n)| n.clone()),
            ),
            Some(Tok::Ident(w)) if depth == 0 && w == "typedef" => {
                types.extend(idents.next_back().map(|(_, n)| n.clone()))
            }
            Some(Tok::Ident(w))
                if depth == 0 && w == "type" && words.get(2) == Some(&&Tok::Op("=")) =>
            {
                types.extend(idents.nth(1).map(|(_, n)| n.clone()))
            }
            Some(Tok::Kw("const")) => consts.extend(
                idents
                    .take_while(|(k, _)| !words[..*k].contains(&&Tok::Op("=")))
                    .last()
                    .map(|(_, n)| n.clone()),
            ),
            // only a header at the top level has type parameters: `fs[i](x)` has none
            _ if depth == 0 => {
                let header = words.split(|t| **t == Tok::Op("{")).next();
                types.extend(header.map(type_params).unwrap_or_default());
            }
            _ => {}
        }
        for t in &words {
            depth += i32::from(**t == Tok::Op("{")) - i32::from(**t == Tok::Op("}"));
        }
    }
    (types, consts)
}

/// `T` and `U` of a generic function header `name[T, ordered U](…)` on one line (R27).
fn type_params(words: &[&Tok]) -> Vec<String> {
    let Some(open) = words.iter().position(|t| **t == Tok::Op("[")) else {
        return Vec::new();
    };
    let Some(close) = words.iter().position(|t| **t == Tok::Op("]")) else {
        return Vec::new();
    };
    // without a name before it, `[N](int|str)` is a type
    let named = matches!(words.get(open.wrapping_sub(1)), Some(Tok::Ident(_)));
    if !named || close < open || words.get(close + 1) != Some(&&Tok::Op("(")) {
        return Vec::new();
    }
    (open + 1..close)
        .filter(|k| matches!(words[k + 1], Tok::Op("," | "]")))
        .filter_map(|k| match words[k] {
            Tok::Ident(n) => Some(n.clone()),
            _ => None,
        })
        .collect()
}

/// What a `[` in a type starts: `[]T`, a length `[N]T`, a list `[T]` or a map `[K]V` written
/// the way of other languages.
#[derive(Clone, Copy, PartialEq)]
enum Bracket {
    Plain,
    Length,
    List,
    Map,
}

/// What one written type holds of other languages: reported once, for the whole type.
#[derive(Default)]
struct Forms {
    /// The first `[` of a list or map form, and whether one is a map.
    at: Option<Pos>,
    map: bool,
    /// The `R5.array_type` to report, and whether its fix loses only the length.
    array: Option<(Diag, bool)>,
    /// A fix of the whole type would lose a length or a second mark.
    lossy: bool,
    /// How many lengths the type writes, in front of or behind its elements.
    lengths: usize,
    /// A `[]` suffix behind `?` or a map value: it may belong inside or outside.
    ambiguous: bool,
    /// The signs that stand for the `|` of `T|E`, each with its end.
    signs: Vec<(Pos, u32)>,
}

impl Forms {
    fn found(&mut self, at: Pos) {
        if self.at.is_none_or(|first| at.offset < first.offset) {
            self.at = Some(at);
        }
    }
}

/// A function header, read ahead to compare a prototype with the definition.
struct Header<'a> {
    /// The receiver and the name.
    name: Vec<&'a Tok>,
    /// Token offset of the name and of the token after `)`.
    name_at: usize,
    end: usize,
    /// Every token of the header except the parameter names.
    signature: Vec<&'a Tok>,
}

/// How deep `[X] Y` forms are looked into. Beyond it such a form is not recognised and gets the
/// messages of an expression.
const MAX_BRACKET_DEPTH: u8 = 8;

/// A type as it is written, on one line and without its comments.
pub(crate) fn type_written(text: &str) -> String {
    let code = |line: &str| line.split("//").next().unwrap_or(line).trim().to_string();
    text.lines().map(code).collect::<Vec<_>>().join(" ")
}

fn list_form(written: &str) -> String {
    let written = type_written(written);
    format!("`{written}` is not how a list is written: `[]` goes in front of the element type")
}

fn map_form(written: &str) -> String {
    let written = type_written(written);
    format!("`{written}` is not how a map is written: a map type starts with `map`")
}

const ASSIGN_OPS: &[&str] = &[
    "=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=",
];

/// The subject and what stands in the braces of a `switch`.
type SwitchParts<B> = (Expr, Cases<B>);

/// The cases and the default of a `switch`.
type Cases<B> = (Vec<Case<B>>, Option<(B, Pos)>);

/// Reads the `:` behind `case` or `default` and what belongs to it.
type CaseBody<'a, B> = fn(&mut Parser<'a>, &str) -> Option<B>;

const COMPARISONS: &[&str] = &["==", "!=", "<", "<=", ">", ">="];

const FOREIGN_FUNC: &[&str] = &["def", "fn", "function", "func"];

const FOREIGN_VAR: &[&str] = &["var", "let", "auto"];

/// Whether `e + 1` adds to all of `e`.
fn binds_like_plus(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Binary(op, ..) => level(op) >= level("+"),
        ExprKind::IfExpr(..) | ExprKind::SwitchExpr(_) => false,
        _ => true,
    }
}

fn level(op: &str) -> Option<u8> {
    Some(match op {
        "??" => 1,
        "||" => 2,
        "&&" => 3,
        "==" | "!=" | "<" | "<=" | ">" | ">=" => 4,
        "|" => 5,
        "^" => 6,
        "&" => 7,
        "<<" | ">>" => 8,
        "+" | "-" | "+%" | "-%" => 9,
        "*" | "/" | "%" | "*%" => 10,
        _ => return None,
    })
}

/// The method that replaced a wrapping operator (L7).
fn wrap_method(op: &str) -> Option<&'static str> {
    Some(match op {
        "+%" => "wrap_add",
        "-%" => "wrap_sub",
        "*%" => "wrap_mul",
        _ => return None,
    })
}

fn is_binary(e: &Expr, ops: &[&str]) -> bool {
    matches!(&e.kind, ExprKind::Binary(op, _, _, _) if ops.contains(op))
}

/// The function or test around the block being read.
struct Outer {
    /// `None` for a test.
    name: Option<String>,
    /// Blanks before its header.
    indent: usize,
    /// The token at which its body starts.
    body: usize,
}

/// Where `int a[10]` stands.
enum ArrayPlace {
    Variable,
    /// A variable or const at the top level.
    Global,
    /// A field of the named struct.
    Field(String),
}

struct Parser<'a> {
    src: &'a str,
    t: &'a [Token],
    i: usize,
    last_end: u32,
    /// Inside the header of `if`/`while`/`for`/`switch`: `T {` starts the body (R3).
    header: bool,
    /// Behind the `in` of a loop: `..` ends the operand, see `dot_range`.
    dots_end: bool,
    /// Where the first form stands that `dif fmt` cannot lay out yet.
    /// The next type is the one of a variable or constant, so a value may follow its name.
    declaring: bool,
    /// Offsets of lexical errors that break the token stream.
    breaks: Vec<u32>,
    /// First error of each open unit, with the offset up to which it was seen.
    frames: Vec<Option<(Diag, u32)>>,
    /// Above 0 while a top-level statement is parsed: only its R1 counts.
    silent: u32,
    depth: u32,
    too_deep: bool,
    /// Operators in the current top-level expression and its nesting level.
    ops: u32,
    expr_level: u32,
    unclosed: bool,
    /// Where the statement behind the last `defer` starts.
    deferred: Option<u32>,
    /// The function or test that holds the block being read.
    outer: Option<Outer>,
    /// Reserved words already reported as names; their uses are not reported again.
    reserved: Vec<&'static str>,
    /// Reading the return type of a function literal: a `(` after it is its parameter list.
    no_fn: bool,
    /// Names of the generic functions, structs and enums of the module (R27): after such a name
    /// a `[` opens type arguments.
    generics: HashSet<String>,
    /// Read with the generic names of the used modules in `generics` (`parse_in`).
    loaded: bool,
    types: HashSet<String>,
    consts: HashSet<String>,
    /// The first token of the type `type_ref` reads.
    type_start: usize,
    /// What the type `type_ref` reads holds of other languages.
    forms: Forms,
    /// Reading an ambiguous `[]` suffix the other way round, around the whole type.
    outward: bool,
    /// The function headers with a body, collected for the first prototype.
    definitions: Option<std::rc::Rc<Vec<Header<'a>>>>,
    /// Nesting of the look ahead into `[X]`.
    looking: std::cell::Cell<u8>,
    /// All `{} () []` pair up. Without that nobody knows where a `pub` stands, so it gets no
    /// message of its own (R16) and the bracket message stands alone.
    balanced: bool,
    /// The names a standard type may be qualified with.
    modules: HashSet<String>,
    /// The names bound to modules of the program, and the `pub` declarations read so far.
    own_modules: HashSet<String>,
    public: HashSet<String>,
    /// The names that stand like a module before a type but have no `use` line, and those of
    /// them the file names a type of.
    missing: HashSet<String>,
    missing_types: RefCell<HashSet<String>>,
    /// Those of them that stand for `std.io`.
    io_names: HashSet<String>,
    /// The functions of the `extern` blocks read last, and the headers of all.
    extern_fns: Vec<Decl>,
    headers: Vec<CHeader>,
    second_names: Vec<SecondName>,
    /// The names bound to `std.c`.
    c_names: HashSet<String>,
    out: Vec<Diag>,
    /// The hints that wait for the value of their type (`value_hint::fill`).
    unfilled: Vec<Unfilled>,
    /// The names declared with `*` in this declaration and reported there, with the offset.
    pointers: HashMap<String, u32>,
    /// Declarations (by that offset) whose `*name` went unreported.
    silenced: HashMap<u32, String>,
    /// For `marks`; of two at one offset the later counts.
    marks: Vec<(u32, Mark)>,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str, t: &'a [Token], breaks: Vec<u32>) -> Self {
        Parser {
            src,
            t,
            i: 0,
            last_end: 0,
            header: false,
            dots_end: false,
            declaring: false,
            breaks,
            frames: Vec::new(),
            silent: 0,
            pointers: HashMap::new(),
            silenced: HashMap::new(),
            marks: Vec::new(),
            depth: 0,
            too_deep: false,
            ops: 0,
            expr_level: 0,
            unclosed: false,
            deferred: None,
            outer: None,
            reserved: Vec::new(),
            no_fn: false,
            generics: HashSet::new(),
            loaded: false,
            types: HashSet::new(),
            consts: HashSet::new(),
            type_start: 0,
            forms: Forms::default(),
            outward: false,
            definitions: None,
            looking: Default::default(),
            balanced: brackets_pair_up(t),
            modules: HashSet::new(),
            own_modules: HashSet::new(),
            public: HashSet::new(),
            missing: HashSet::new(),
            missing_types: RefCell::default(),
            io_names: HashSet::new(),
            c_names: HashSet::new(),
            extern_fns: Vec::new(),
            headers: Vec::new(),
            second_names: Vec::new(),
            out: Vec::new(),
            unfilled: Vec::new(),
        }
    }

    // ---- tokens ----

    fn tok(&self, n: usize) -> &'a Token {
        &self.t[(self.i + n).min(self.t.len() - 1)]
    }

    fn peek(&self) -> &'a Tok {
        &self.tok(0).tok
    }

    fn peek_n(&self, n: usize) -> &'a Tok {
        &self.tok(n).tok
    }

    fn pos(&self) -> Pos {
        self.tok(0).pos
    }

    fn bump(&mut self) {
        let tok = self.tok(0);
        if tok.tok != Tok::Eof {
            self.i += 1;
            self.last_end = tok.end;
        }
    }

    fn mark(&mut self, at: Pos, mark: Mark) {
        self.marks.push((at.offset, mark));
    }

    fn is_op(&self, s: &str) -> bool {
        matches!(self.peek(), Tok::Op(o) if *o == s)
    }

    fn is_kw(&self, s: &str) -> bool {
        matches!(self.peek(), Tok::Kw(k) if *k == s)
    }

    fn word_at(&self, n: usize, words: &[&str]) -> bool {
        matches!(self.peek_n(n), Tok::Ident(w) if words.contains(&w.as_str()))
    }

    /// Whether the token behind this one starts an expression that no `(` opens.
    fn condition_follows(&self) -> bool {
        matches!(
            self.peek_n(1),
            Tok::Ident(_)
                | Tok::Int(..)
                | Tok::Float(..)
                | Tok::Str(..)
                | Tok::Rune(..)
                | Tok::Op("!")
                | Tok::Kw("true" | "false" | "some" | "err" | "none" | "try")
        )
    }

    fn skip_nl(&mut self) {
        while *self.peek() == Tok::Nl {
            self.bump();
        }
    }

    fn text(&self, from: u32, to: u32) -> &'a str {
        self.src.get(from as usize..to as usize).unwrap_or("")
    }

    fn expr_text(&self, e: &Expr) -> &'a str {
        self.text(e.pos.offset, e.end)
    }

    fn missing(&self, pos: Pos) -> Expr {
        Expr {
            kind: ExprKind::Missing,
            pos,
            end: pos.offset,
        }
    }

    // ---- diagnostics ----

    fn err(&mut self, code: &'static str, pos: Pos, msg: impl Into<String>, hint: Option<String>) {
        let mut d = Diag::new(code, pos, msg);
        d.hint = hint;
        self.report(d);
    }

    /// Keeps the first error of the current unit; outside a unit it is emitted.
    fn report(&mut self, d: Diag) {
        let seen = self.tok(0).end;
        match self.frames.last_mut() {
            Some(f) => {
                if f.is_none() {
                    *f = Some((d, seen));
                }
            }
            None => self.emit(d),
        }
    }

    fn emit(&mut self, d: Diag) {
        if self.silent == 0 {
            self.out.push(d);
        }
    }

    /// Parses one statement or declaration, reports at most its first error and
    /// ends its line (§0.1).
    fn unit<T>(&mut self, f: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let start = self.pos().offset;
        self.frames.push(None);
        let r = f(self);
        if matches!(self.frames.last(), Some(Some(_))) {
            self.recover();
        }
        self.end_of_stmt();
        if let Some((d, seen)) = self.frames.pop().flatten() {
            if !self.breaks.iter().any(|&b| b >= start && b < seen) {
                self.emit(d);
            }
        }
        r
    }

    /// Skips to the end of the line at bracket depth 0 (not past the `}` of the
    /// enclosing block), then a block that directly follows on the next line.
    fn recover(&mut self) {
        let mut depth = 0usize;
        loop {
            match self.peek() {
                Tok::Eof => return,
                Tok::Nl if depth == 0 => break,
                Tok::Op("}") if depth == 0 => return,
                Tok::Op("(" | "[" | "{") => depth += 1,
                Tok::Op(")" | "]" | "}") => depth = depth.saturating_sub(1),
                _ => {}
            }
            self.bump();
        }
        if *self.peek_n(1) == Tok::Op("{") {
            self.bump();
            self.skip_block();
        }
    }

    fn skip_block(&mut self) {
        if !self.is_op("{") {
            return;
        }
        let mut depth = 0usize;
        loop {
            match self.peek() {
                Tok::Eof => return,
                Tok::Op("{") => depth += 1,
                Tok::Op("}") => {
                    depth -= 1;
                    if depth == 0 {
                        self.bump();
                        return;
                    }
                }
                _ => {}
            }
            self.bump();
        }
    }

    /// After a statement: end of line, `}` or end of file.
    fn end_of_stmt(&mut self) {
        if self.i > 0 && self.t[self.i - 1].tok == Tok::Nl {
            return; // the line already ended (a block closed early)
        }
        match self.peek() {
            Tok::Nl => {}
            Tok::Eof | Tok::Op("}") => return,
            Tok::Semi => {
                let d = self.semicolon("statements end at the end of the line");
                self.report(d);
                self.recover();
            }
            t => {
                let p = self.pos();
                if can_start_stmt(t) {
                    let hint = "put each statement on its own line".to_string();
                    self.err(
                        "R3.two_statements",
                        p,
                        "two statements on one line",
                        Some(hint),
                    );
                } else {
                    let hint = match t {
                        Tok::Op("=") => Some(
                            "an assignment has no value; assign each variable on its own line"
                                .into(),
                        ),
                        Tok::Op(")" | "]") => {
                            Some("it has no matching opening bracket; remove it".into())
                        }
                        Tok::Kw("or") => Some(
                            "or belongs to try: write try before the call that can fail".into(),
                        ),
                        _ => None,
                    };
                    self.err(
                        "S1.unexpected_token",
                        p,
                        format!(
                            "unexpected {} after {}",
                            describe(t),
                            describe(&self.t[self.i.saturating_sub(1)].tok)
                        ),
                        hint,
                    );
                }
                self.recover();
            }
        }
        self.skip_nl();
    }

    /// The message for the `;` at the cursor.
    fn semicolon(&self, hint: &str) -> Diag {
        let p = self.pos();
        let d = Diag::new("L3.semicolon", p, "`;` is not used in difficulty").hint(hint);
        match self.peek_n(1) {
            Tok::Nl | Tok::Eof => d.fix(p.offset, self.tok(0).end, ""),
            _ => d,
        }
    }

    /// `int n;` in a struct and `A, B;` in an enum: the line ends there anyway.
    fn semicolon_behind_member(&mut self) {
        if *self.peek() == Tok::Semi && *self.peek_n(1) == Tok::Nl {
            let d = self.semicolon("a field or variant ends at the end of the line");
            self.emit(d);
            self.bump();
        }
    }

    fn enter(&mut self) -> bool {
        self.depth += 1;
        if self.depth <= MAX_DEPTH {
            return true;
        }
        if !self.too_deep {
            self.too_deep = true;
            let p = self.pos();
            let hint = "move inner parts into functions or variables".to_string();
            self.err(
                "S1.too_deep",
                p,
                format!("nesting is deeper than {MAX_DEPTH} levels"),
                Some(hint),
            );
        }
        false
    }

    /// Too deep inside an expression: skips the rest of the operand, up to the end
    /// of the line, a `{`, or a closing bracket of an enclosing level.
    fn skip_operand(&mut self) {
        let mut depth = 0usize;
        loop {
            match self.peek() {
                Tok::Eof => return,
                Tok::Nl | Tok::Op("{" | ")" | "]" | "}") if depth == 0 => return,
                Tok::Op("(" | "[") => depth += 1,
                Tok::Op(")" | "]") => depth -= 1,
                _ => {}
            }
            self.bump();
        }
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    fn expect_op(&mut self, s: &str) -> bool {
        if self.is_op(s) {
            self.bump();
            return true;
        }
        let p = self.pos();
        let found = describe(self.peek());
        self.err(
            "S1.expected_op",
            p,
            format!("expected `{s}`, found {found}"),
            None,
        );
        false
    }

    /// The closing bracket of `open`; a missing one is reported at the opening one
    /// when the next token is on a later line.
    fn close(&mut self, open: Pos, c: &str) -> bool {
        if self.is_op(c) {
            self.bump();
            return true;
        }
        let prev_line = self.t[self.i.saturating_sub(1)].pos.line;
        if *self.peek() == Tok::Eof || self.pos().line > prev_line {
            let o = if c == ")" { "(" } else { "[" };
            self.err(
                "S1.unclosed_bracket",
                open,
                format!("`{o}` is never closed"),
                Some(format!("add `{c}`")),
            );
        } else {
            self.expect_op(c);
        }
        false
    }

    /// A name, or a reserved word in the place of a name (`bool ok = true`).
    fn name(&mut self) -> Option<(String, Pos)> {
        let p = self.pos();
        match self.peek() {
            Tok::Ident(n) => {
                self.bump();
                Some((n.clone(), p))
            }
            Tok::Kw(k) if !matches!(*k, "in" | "or") => {
                let k = *k;
                self.bump();
                let msg = format!("`{k}` is a reserved word and cannot be a name");
                self.err(
                    "S1.reserved_name",
                    p,
                    msg,
                    Some("choose another name".into()),
                );
                if !self.reserved.contains(&k) {
                    self.reserved.push(k);
                }
                Some((k.to_string(), p))
            }
            other => {
                let msg = format!("expected a name, found {}", describe(other));
                self.err("S1.expected_name", p, msg, None);
                None
            }
        }
    }

    /// Is there a name at `n` (or a reserved word used as one, see `name`)?
    fn name_at(&self, n: usize) -> bool {
        match self.peek_n(n) {
            Tok::Ident(_) => true,
            Tok::Kw(k) => {
                !matches!(*k, "in" | "or")
                    && matches!(self.peek_n(n + 1), Tok::Op("=" | "(" | "," | ")"))
            }
            _ => false,
        }
    }

    /// Number of tokens of a type written here (`T`, `?T`, `T|E`, `[]T`, `[N]T`,
    /// `map[K]V`, …), 0 if none. Only looks; `type_ref` reads (and reports malformed types).
    fn type_len(&self) -> usize {
        self.type_end(0).unwrap_or(0)
    }

    fn type_end(&self, start: usize) -> Option<usize> {
        self.type_end_in(start, false)
    }

    /// `inner`: the type stands inside `( … )` or a parameter list, so a function type there
    /// is followed by `)` or `,` instead of a name.
    fn type_end_in(&self, start: usize, inner: bool) -> Option<usize> {
        let mut k = start;
        while k < start + 2 && matches!(self.peek_n(k), Tok::Op("?" | "??")) {
            k += 1;
        }
        k = if k > start && *self.peek_n(k) == Tok::Op("(") {
            self.elem_end(k)?
        } else {
            self.value_end(k)?
        };
        while self.error_sign_at(k, start) {
            match self.base_end(k + 1) {
                Some(e) => k = e,
                None => break,
            }
        }
        Some(self.fn_type_end(k, inner).unwrap_or(k))
    }

    /// Does the `|` of a type `T|E` stand at `k`, or a sign somebody may write for it, where the
    /// type starts at `start`? `a || b` joins two conditions unless `a` is the name of a type.
    fn error_sign_at(&self, k: usize, start: usize) -> bool {
        match self.peek_n(k) {
            Tok::Op("|" | "!") => true,
            Tok::Op("||") => self.type_at(start),
            _ => false,
        }
    }

    /// Is the `T|E` at `start`, whose tokens end at `end`, a calculation in the place of a value?
    /// A type is no operand, so the name of a type on either side decides.
    fn is_bit_or(&self, start: usize, end: usize) -> bool {
        let mut depth = 0;
        for k in start..end {
            match self.peek_n(k) {
                Tok::Op("[" | "(") => depth += 1,
                Tok::Op("]" | ")") => depth -= 1,
                Tok::Op("|") if depth == 0 => {
                    return !self.names_type(start) && !self.names_type(k + 1);
                }
                _ => {}
            }
        }
        false
    }

    /// `type_at`, where a small letter behind the name of a module is no type: `bits.mask`.
    fn names_type(&self, k: usize) -> bool {
        match (self.peek_n(k), self.peek_n(k + 2)) {
            (Tok::Ident(m), Tok::Ident(n)) if self.modules.contains(m) && self.qualified_at(k) => {
                could_be_variant(n)
            }
            _ => self.type_at(k),
        }
    }

    /// The end of a function type `(T1, mut T2)` after its return type that is followed by a
    /// name, as in `int(int) f`; `k` is at the `(`.
    fn fn_type_end(&self, k: usize, inner: bool) -> Option<usize> {
        if *self.peek_n(k) != Tok::Op("(") {
            return None;
        }
        let mut j = k + 1;
        while *self.peek_n(j) != Tok::Op(")") {
            if *self.peek_n(j) == Tok::Kw("mut") {
                j += 1;
            }
            j = self.type_end_in(j, true)?;
            match self.peek_n(j) {
                Tok::Op(",") => j += 1,
                Tok::Op(")") => {}
                _ => return None,
            }
        }
        let next = self.peek_n(j + 1);
        if *next == Tok::Op("(") {
            // `int(int)(int)`: the function type is the return type of another one
            return self.fn_type_end(j + 1, inner);
        }
        (matches!(next, Tok::Ident(_)) || inner && matches!(next, Tok::Op(")" | "," | "]")))
            .then_some(j + 1)
    }

    fn base_end(&self, k: usize) -> Option<usize> {
        match self.peek_n(k) {
            // `[]` costs one step; `[X] Y` looks into both, so the cost doubles per level
            Tok::Op("[") if *self.peek_n(k + 1) == Tok::Op("]") => self.elem_end(k + 2),
            Tok::Op("[") => self.look_into(k),
            Tok::Ident(m) if m == "map" && *self.peek_n(k + 1) == Tok::Op("[") => {
                let j = self.elem_end(k + 2)?;
                if *self.peek_n(j) != Tok::Op("]") {
                    return None;
                }
                self.elem_end(j + 1)
            }
            Tok::Ident(m) if self.modules.contains(m) && self.qualified_at(k) => {
                let targs = self.is_file(m) && self.module_targs(k + 3);
                Some(self.targs_end(k + 3).filter(|_| targs).unwrap_or(k + 3))
            }
            Tok::Ident(n) if self.generics.contains(n) => {
                Some(self.targs_end(k + 1).unwrap_or(k + 1))
            }
            Tok::Ident(_) | Tok::Kw("void") => Some(k + 1),
            _ => None,
        }
    }

    fn elem_end(&self, k: usize) -> Option<usize> {
        let start_k = k;
        if *self.peek_n(k) == Tok::Op("(") {
            let j = self.type_end_in(k + 1, true)?;
            return (*self.peek_n(j) == Tok::Op(")")).then_some(j + 1);
        }
        let k = if matches!(self.peek_n(k), Tok::Op("?")) {
            k + 1
        } else {
            k
        };
        if k > start_k && *self.peek_n(k) == Tok::Op("(") {
            return self.elem_end(k);
        }
        self.value_end(k)
    }

    /// The form of the `[` at `k` and the offset of its `]`.
    fn bracket(&self, k: usize) -> Option<(Bracket, usize)> {
        let closed = |j: usize, form| (*self.peek_n(j) == Tok::Op("]")).then_some((form, j));
        let j = k + 1;
        match (self.peek_n(j), self.peek_n(j + 1)) {
            (Tok::Op("]"), _) => return Some((Bracket::Plain, j)),
            (Tok::Int(..), _) => return closed(j + 1, Bracket::Length),
            (Tok::Op("-"), Tok::Int(..)) => return closed(j + 2, Bracket::Length),
            _ => {}
        }
        let e = self.type_end_in(j, true)?;
        // before looking behind the `]`: without one the look ahead would run down the line
        if *self.peek_n(e) != Tok::Op("]") {
            return None;
        }
        let name_only = e == j + 1 && !self.type_at(j);
        // `[N](int|Err)`: no name follows a `(`, but a `const` in brackets is a length
        let const_length = name_only
            && matches!(self.peek_n(j), Tok::Ident(n) if self.consts.contains(n))
            && *self.peek_n(e + 1) == Tok::Op("(");
        let form = if const_length {
            Bracket::Length
        } else if !self.element_at(e + 1) {
            Bracket::List
        } else if name_only {
            Bracket::Length
        } else {
            Bracket::Map
        };
        Some((form, e))
    }

    /// Does an element type stand at `k`: one that a name follows, or a known type in a list
    /// of types?
    fn element_at(&self, k: usize) -> bool {
        self.type_end_in(k, true).is_some_and(|e| {
            // `[int][] xs)`: the `[]` before a parameter name makes it no element type
            let mut base = k;
            while matches!(self.peek_n(base), Tok::Op("[" | "]" | "?" | "??")) {
                base += 1;
            }
            self.name_at(e)
                || matches!(self.peek_n(e), Tok::Op("," | ")" | "]")) && self.type_at(base)
        })
    }

    /// Does a type start at `k`, as far as its first token tells?
    fn type_at(&self, k: usize) -> bool {
        match self.peek_n(k) {
            Tok::Op("[" | "?" | "??" | "(") | Tok::Kw("void") => true,
            Tok::Ident(n) => {
                self.types.contains(n)
                    || n == "map" && *self.peek_n(k + 1) == Tok::Op("[")
                    || self.modules.contains(n) && self.qualified_at(k)
            }
            _ => false,
        }
    }

    /// `base_end` with the forms of other languages behind it: `T[]`, `T[3]`, `T *`.
    fn value_end(&self, k: usize) -> Option<usize> {
        let base = self.base_end(k)?;
        let e = self.suffix_end(k, base).unwrap_or(base);
        let mut s = e;
        while *self.peek_n(s) == Tok::Op("*") {
            s += 1;
        }
        let named = self.name_at(s) || matches!(self.peek_n(s), Tok::Op("," | ")"));
        Some(if s > e && named && self.type_at(k) {
            s
        } else {
            e
        })
    }

    /// The end of the `[]` or `[3]` groups at `from`, behind the type at `k`.
    fn suffix_end(&self, k: usize, from: usize) -> Option<usize> {
        let mut j = from;
        for _ in 0..MAX_BRACKET_DEPTH {
            if *self.peek_n(j) != Tok::Op("[") {
                break;
            }
            let Some(width) = self.group_width(j) else {
                break;
            };
            if width == 3 && !self.type_at(k) {
                break;
            }
            j += width;
        }
        let follows =
            self.name_at(j) || matches!(self.peek_n(j), Tok::Op("," | ")" | "]" | "*" | "|" | "!"));
        (j > from && follows).then_some(j)
    }

    /// The number of tokens of the `[]` or `[3]` or `[N]` whose `[` is at `k`.
    fn group_width(&self, k: usize) -> Option<usize> {
        match (self.peek_n(k + 1), self.peek_n(k + 2)) {
            (Tok::Op("]"), _) => Some(2),
            (Tok::Int(..) | Tok::Ident(_), Tok::Op("]")) => Some(3),
            _ => None,
        }
    }

    /// The end of the `[X] …` type at `k`; nobody writes one that nests deeper than the bound.
    fn look_into(&self, k: usize) -> Option<usize> {
        if self.looking.get() == MAX_BRACKET_DEPTH {
            return None;
        }
        self.looking.set(self.looking.get() + 1);
        let end = match self.bracket(k) {
            Some((Bracket::List, close)) => Some(close + 1),
            Some((_, close)) => self.elem_end(close + 1),
            None => None,
        };
        self.looking.set(self.looking.get() - 1);
        end
    }

    /// A key of the AST as the source writes it, for hints and fixes.
    fn written(&self, key: &str) -> String {
        let io = self.io_names.iter().min().map_or("io", String::as_str);
        let c = self.c_names.iter().min().map_or("c", String::as_str);
        written_as(key, io, c)
    }

    /// The one place a written `M.T` is resolved, by what `use` binds `M` to: the standard type
    /// is `io.Err` under any name, a type of a module of the program stays `M.T`; anything
    /// else is `_.M.T`, which names no type and which no source can write. The checker and the
    /// emitter read these as they are.
    fn type_key(&self, module: &str, name: &str) -> String {
        if self.c_names.contains(module) {
            format!("{C_KEY}{name}")
        } else if name == "Err" && self.io_names.contains(module) {
            "io.Err".into()
        // with `std.io` in the file, `io.Err` is its key and no module's
        } else if self.own_modules.contains(module)
            && (module, name, self.io_names.is_empty()) != ("io", "Err", false)
        {
            format!("{module}.{name}")
        } else {
            if self.missing.contains(module) {
                self.missing_types.borrow_mut().insert(module.into());
            }
            format!("_.{module}.{name}")
        }
    }

    /// Is `module` a module of the program, with or without its `use` line?
    fn is_file(&self, module: &str) -> bool {
        self.own_modules.contains(module) || self.missing.contains(module)
    }

    /// `io.Err`: a module name, a dot and a name.
    fn qualified_at(&self, k: usize) -> bool {
        *self.peek_n(k + 1) == Tok::Op(".") && matches!(self.peek_n(k + 2), Tok::Ident(_))
    }

    /// The end of type arguments `[T, U]` starting at the `[` at `k` (R27).
    fn targs_end(&self, k: usize) -> Option<usize> {
        if *self.peek_n(k) != Tok::Op("[") {
            return None;
        }
        let mut j = k + 1;
        loop {
            j = self.type_end_in(j, true)?;
            match self.peek_n(j) {
                Tok::Op(",") => j += 1,
                Tok::Op("]") => return Some(j + 1),
                _ => return None,
            }
        }
    }

    /// Can the type arguments at the `[` at `k` be an index too, `[n]` or `[f(n)]`? After a name
    /// of a module only the whole program tells, so this decides the first reading of a file.
    fn index_like(&self, k: usize) -> bool {
        let end = self.targs_end(k).unwrap_or(k);
        let mut depth = 0;
        for j in k..end {
            let next = self.peek_n(j + 1);
            match self.peek_n(j) {
                Tok::Op("[") if *next == Tok::Op("]") => return false,
                Tok::Ident(m) if m == "map" && *next == Tok::Op("[") => return false,
                Tok::Op("?" | "!") | Tok::Kw("void") => return false,
                Tok::Op(",") if depth == 1 => return false,
                Tok::Op("[" | "(") => depth += 1,
                Tok::Op("]" | ")") => depth -= 1,
                _ => {}
            }
        }
        true
    }

    /// `T name` at the start of a statement: a declaration.
    fn decl_start(&self) -> bool {
        let k = self.type_len();
        k > 0 && self.name_at(k) && !self.assert_unopened()
    }

    /// `assert x`, where no type of the program is called `assert`.
    fn assert_unopened(&self) -> bool {
        self.word_at(0, &["assert"]) && !self.types.contains("assert") && self.condition_follows()
    }

    /// `T name(` starts a function; inside a block that means a missing `}`.
    fn func_start(&self) -> bool {
        let k = self.type_len();
        k > 0
            && !self.word_at(0, FOREIGN_FUNC)
            && !self.assert_unopened()
            && matches!(self.peek_n(k), Tok::Ident(_))
            && *self.peek_n(k + 1) == Tok::Op("(")
    }

    /// Remembers the outermost function or test, whose body starts here.
    fn enclose(&mut self, header: u32, name: Option<&str>) {
        if self.outer.is_some() {
            return;
        }
        self.outer = Some(Outer {
            name: name.map(str::to_string),
            indent: self.indent(header),
            body: self.i,
        });
    }

    /// The blanks at the start of the line that holds `offset`.
    fn indent(&self, offset: u32) -> usize {
        let before = &self.src[..offset as usize];
        let line = &self.src[before.rfind('\n').map_or(0, |i| i + 1)..];
        line.len() - line.trim_start_matches([' ', '\t']).len()
    }

    /// A function written inside a function is one message and is read past. Without this
    /// shape a `func_start` in a block stays a missing `}` (§0.1).
    fn nested_function(&mut self) -> bool {
        if !self.func_start() {
            return false;
        }
        let Some(outer) = &self.outer else {
            return false;
        };
        let k = self.type_len();
        let Tok::Ident(name) = self.peek_n(k) else {
            return false;
        };
        let inside = self.indent(self.pos().offset) > outer.indent
            && self.body_is_closed(outer.body)
            && self.has_body(k + 1);
        if !inside {
            return false;
        }
        let from = match &outer.name {
            Some(outer) => format!("`{outer}`"),
            None => "the test".to_string(),
        };
        let hint = format!(
            "move `{name}` out of {from} and pass the variables it uses as parameters \
             (mut if it changes them)"
        );
        let msg = format!("`{name}` is declared inside {from}, but functions cannot be nested");
        self.emit(Diag::new("S1.nested_function", self.tok(k).pos, msg).hint(hint));
        let _ = self.unit(|p| p.func());
        true
    }

    /// Has the first `{` from token `from` on a matching `}`?
    fn body_is_closed(&self, from: usize) -> bool {
        let braces = self.t[from..].iter().skip_while(|t| t.tok != Tok::Op("{"));
        let mut depth = 0usize;
        for t in braces {
            match t.tok {
                Tok::Op("{") => depth += 1,
                Tok::Op("}") => depth -= 1,
                _ => continue,
            }
            if depth == 0 {
                return true;
            }
        }
        false
    }

    /// Does a `{` follow the parameter list that opens at token `open`, here or on a later line?
    fn has_body(&self, open: usize) -> bool {
        let mut depth = 0usize;
        let mut k = open;
        loop {
            match self.peek_n(k) {
                Tok::Eof => return false,
                Tok::Op("(") => depth += 1,
                Tok::Op(")") => depth -= 1,
                _ => {}
            }
            k += 1;
            if depth == 0 {
                break;
            }
        }
        if *self.peek_n(k) == Tok::Op(":") {
            return true;
        }
        while *self.peek_n(k) == Tok::Nl {
            k += 1;
        }
        *self.peek_n(k) == Tok::Op("{")
    }

    /// `R T.name(` starts a method.
    fn method_start(&self) -> bool {
        let k = self.type_len();
        if k == 0 || !matches!(self.peek_n(k), Tok::Ident(_)) {
            return false;
        }
        let dot = self.type_end(k).unwrap_or(k + 1);
        *self.peek_n(dot) == Tok::Op(".") && self.name_at(dot + 1)
    }

    // ---- module and declarations ----

    fn module(&mut self) -> Module {
        let mut decls = Vec::new();
        self.skip_nl();
        while *self.peek() != Tok::Eof {
            let before = self.i;
            if self.is_op("}") {
                let p = self.pos();
                let msg = "this `}` closes nothing: no block is open here";
                self.err("S1.stray_rbrace", p, msg, Some("remove it".into()));
                self.bump();
                self.skip_nl();
                continue;
            }
            self.unclosed = false;
            self.outer = None;
            self.pointers.clear();
            if let Some(d) = self.unit(|p| p.decl()) {
                decls.push(d);
            }
            decls.append(&mut self.extern_fns);
            if self.i == before {
                self.bump(); // never loop without progress
            }
        }
        Module {
            decls,
            public: std::mem::take(&mut self.public),
            headers: std::mem::take(&mut self.headers),
            second_names: std::mem::take(&mut self.second_names),
            missing: self.missing_types.take(),
        }
    }

    /// `pub` before a `struct`, `enum`, `const` or a function without a receiver
    /// (R16), or before another language's form of one, which gets its own message: reads it
    /// away and reports true.
    fn takes_pub(&mut self) -> bool {
        let pub_at = self.i;
        self.bump();
        let k = self.type_len();
        let head = |n: usize| matches!(self.peek_n(n), Tok::Op("(" | "[" | "{"));
        let function = k > 0 && matches!(self.peek_n(k), Tok::Ident(_)) && head(k + 1);
        let keyword = ["struct", "enum", "const"].iter().any(|w| self.is_kw(w));
        let foreign = self.name_at(1)
            && (self.word_at(0, FOREIGN_FUNC) || self.word_at(0, FOREIGN_VAR))
            || self.at_second_name();
        let taken = keyword || foreign || (function && !(self.balanced && self.method_start()));
        if !taken {
            self.i = pub_at;
        }
        taken
    }

    fn method_behind_pub(&mut self) -> bool {
        let at = self.i;
        self.i += 1;
        let method = self.method_start();
        self.i = at;
        method
    }

    /// A `pub` that may be reported as misplaced.
    fn stray_pub(&self) -> bool {
        self.balanced && self.is_kw("pub")
    }

    /// In column 1 a `pub` is removed only before what can never be public: anything else there
    /// may be a declaration with a typo.
    fn removable_pub(&mut self) -> bool {
        if self.pos().col != 1 {
            return true;
        }
        self.i += 1;
        let never_public = matches!(self.peek(), Tok::Kw("use" | "test" | "extern" | "pub"))
            || self.method_start();
        self.i -= 1;
        never_public
    }

    /// The message for the `pub` at the cursor (R16); its fix removes the word and the blanks
    /// behind it, so a comment stays.
    fn misplaced_pub(&mut self, inner: bool) -> Diag {
        let removable = self.removable_pub();
        let next = describe(self.peek_n(1));
        let (id, msg, hint) = if inner {
            (
                "R16.pub_inner",
                format!("this `pub` is before {next}, but only a declaration at the top level can be public"),
                "fields and methods of a pub type are visible; remove pub",
            )
        } else {
            (
                "R16.pub_target",
                format!("`pub` cannot go before {next}: only a struct, enum, function or const can be public"),
                "remove pub",
            )
        };
        let hint = match self.peek_n(1) {
            Tok::Ident(word) if !removable && !inner && !self.types.contains(word) => {
                closest(word, ["const", "struct", "enum"].into_iter())
                    .map_or(hint.to_string(), |keyword| {
                        format!("did you mean {keyword}?")
                    })
            }
            _ => hint.to_string(),
        };
        let word = self.tok(0);
        let rest = self.text(word.end, self.src.len() as u32);
        let blanks = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        let d = Diag::new(id, word.pos, msg).hint(hint);
        if !removable {
            return d;
        }
        d.fix(word.pos.offset, word.end + blanks as u32, "")
    }

    /// Each `pub` before a field, a variant, a parameter, a case or a loop variable gets its
    /// own message.
    fn drop_inner_pubs(&mut self) -> bool {
        let found = self.stray_pub();
        while self.stray_pub() {
            let d = self.misplaced_pub(true);
            self.emit(d);
            self.bump();
        }
        found
    }

    fn decl(&mut self) -> Option<Decl> {
        let mut public = false;
        while !public && self.is_kw("pub") {
            public = self.takes_pub();
            if !public {
                if !self.balanced {
                    break;
                }
                let method = self.method_behind_pub();
                let d = self.misplaced_pub(method);
                self.report(d);
                self.bump();
            }
        }
        if matches!(self.peek(), Tok::Nl | Tok::Eof) {
            return None; // a `pub` alone on its line
        }
        if public {
            let d = self.decl();
            let name = d.as_ref().map(|d| match d {
                Decl::Const(v) => &v.name,
                Decl::Func(f) => &f.name,
                Decl::Struct(s) => &s.name,
                Decl::Enum(e) => &e.name,
                Decl::Test(t) => &t.name,
                Decl::Use(u) => &u.path[0],
            });
            self.public.extend(name.cloned());
            return d;
        }
        let start = self.pos();
        if self.is_kw("use") {
            return self.use_decl().map(Decl::Use);
        }
        if self.is_kw("extern") {
            self.extern_block();
            return None;
        }
        if self.is_kw("const") {
            return self.var_decl(true).map(Decl::Const);
        }
        if self.word_at(0, FOREIGN_FUNC) && self.name_at(1) {
            self.foreign_func();
            return None;
        }
        if self.word_at(0, FOREIGN_VAR) && self.name_at(1) {
            return self.foreign_var(true).map(Decl::Const);
        }
        if self.is_kw("struct") {
            return self.struct_decl().map(Decl::Struct);
        }
        if self.is_kw("enum") {
            return self.enum_decl().map(Decl::Enum);
        }
        if self.at_second_name() {
            self.second_name();
            return None;
        }
        if self.method_start() {
            return self.func().map(Decl::Func);
        }
        if self.is_kw("test") {
            return self.test_decl().map(Decl::Test);
        }
        if self.decl_start() {
            let k = self.type_len();
            let generic = matches!(self.peek_n(k), Tok::Ident(n) if self.generics.contains(n))
                && *self.peek_n(k + 1) == Tok::Op("[");
            if generic || matches!(self.peek_n(k + 1), Tok::Op("(" | "{")) {
                return self.func().map(Decl::Func);
            }
            let v = self.var_decl(true)?;
            self.global_var(&v);
            return Some(Decl::Const(v));
        }
        // A statement at the top level: its R1 replaces whatever the statement reports, but not
        // the message of a `pub` in front of it.
        self.silent += 1;
        let _ = self.stmt();
        self.silent -= 1;
        let d = Diag::new("R1.stmt_outside_fn", start, "statement outside a function")
            .hint("move it into a function, e.g. void main() { … }");
        if let Some(f) = self.frames.last_mut() {
            if !f.as_ref().is_some_and(|(d, _)| d.code() == "R16") {
                *f = Some((d, start.offset));
            }
        }
        None
    }

    fn at_second_name(&self) -> bool {
        let is_alias = self.name_at(1) && *self.peek_n(2) == Tok::Op("=");
        self.word_at(0, &["typedef"]) || (is_alias && self.word_at(0, &["type"]))
    }

    /// `typedef T Name` or `type Name = T` (R2): noted, and reported with its uses.
    fn second_name(&mut self) {
        let is_typedef = self.word_at(0, &["typedef"]);
        let before = self.i.checked_sub(1).map(|k| &self.t[k]);
        let public = before.filter(|t| t.tok == Tok::Kw("pub"));
        let (is_pub, start) = (public.is_some(), public.map_or(self.pos(), |t| t.pos));
        self.bump();
        let mut name = String::new();
        if !is_typedef {
            name = self.name().unwrap_or_default().0;
            self.bump(); // =
        }
        let ty = self.type_ref();
        let ty_end = self.last_end;
        if is_typedef {
            let Some((written, _)) = self.name() else {
                return;
            };
            name = written;
        }
        let has_parameters = self.is_op("[");
        while has_parameters && !matches!(self.peek(), Tok::Nl | Tok::Eof) {
            self.bump();
        }
        let end = self.last_end;
        self.second_names.push(SecondName {
            ty,
            ty_end,
            name,
            start,
            end,
            is_pub,
            is_typedef,
            has_parameters,
        });
    }

    /// `def/fn/function/func name …`: one R2; the header and its body are skipped,
    /// a `{ … }` body as well as indented lines below it (Python style).
    fn foreign_func(&mut self) {
        let p = self.pos();
        let Tok::Ident(w) = self.peek() else { return };
        let name = match self.peek_n(1) {
            Tok::Ident(name) => name,
            _ => "add",
        };
        let hint = format!("the return type comes first, for example int {name}(int a, int b)");
        let msg = format!("this function starts with `{w}` instead of its return type");
        self.err("R2.foreign_fn_keyword", p, msg, Some(hint));
        while *self.peek() != Tok::Eof && !self.is_op("{") {
            if *self.peek() == Tok::Nl && *self.peek_n(1) != Tok::Op("{") {
                while *self.peek() == Tok::Nl && self.tok(1).pos.col > 1 {
                    self.bump();
                    while !matches!(self.peek(), Tok::Nl | Tok::Eof) {
                        self.bump();
                    }
                }
                return;
            }
            self.bump();
        }
        self.skip_block();
    }

    /// A type: `T`, `?T`, `T|E`, `[]T`, `[N]T`, `map[K]V`, `[](T|E)`; the text of the
    /// type without spaces is its name.
    fn type_ref(&mut self) -> TypeRef {
        let p = self.pos();
        let mut name = String::new();
        let mut nested = false;
        self.type_start = self.i;
        self.forms = Forms::default();
        let (first, before) = (self.i, self.last_end);
        let declaring = std::mem::take(&mut self.declaring);
        if !self.type_top(&mut name, &mut nested) {
            return TypeRef {
                name: "?".into(),
                pos: p,
            };
        }
        self.forms.lossy |= nested;
        if !(declaring && self.length_counts_value(first, &name)) {
            self.keep_length();
        }
        self.report_forms(&name, (first, before), p, nested);
        if nested {
            let hint = "a type has at most one ? and one |E".to_string();
            self.err(
                "S1.type_nested",
                p,
                format!(
                    "`{}` has a `?` or `|E` too many",
                    flat(self.text(p.offset, self.last_end))
                ),
                Some(hint),
            );
            name = "?".into();
        }
        TypeRef {
            name: rewrite_dotted(&name, |module, name| self.type_key(module, name)),
            pos: p,
        }
    }

    /// Is the only length of the type at token `first` the outer one, and does it count the
    /// elements of the list literal behind the declared name?
    fn length_counts_value(&self, mut first: usize, name: &str) -> bool {
        while matches!(self.t[first].tok, Tok::Op("?" | "??")) {
            first += 1;
        }
        // the value of a function type is no list
        let function = name.ends_with(')') && element_name(name.to_string()) != name;
        match self.t.get(first..first + 3) {
            Some([open, length, close]) if !function && self.forms.lengths == 1 => {
                matches!((&open.tok, &length.tok, &close.tok),
                    (Tok::Op("["), Tok::Int(n, _), Tok::Op("]")) if self.literal_len() == Some(*n))
            }
            _ => false,
        }
    }

    /// No fix may drop a length that nothing shows to be the number of values.
    fn keep_length(&mut self) {
        if let Some((array, _)) = &mut self.forms.array {
            array.fix = None;
            self.forms.lossy = true;
        }
    }

    /// The one message for the foreign forms of the type written from `p`, whose name is `name`.
    /// One that is `nested` gets its own message.
    fn report_forms(&mut self, name: &str, start: (usize, u32), p: Pos, nested: bool) {
        let forms = std::mem::take(&mut self.forms);
        if forms.at.is_none() && !nested {
            self.report_error_signs(&forms.signs, name, p);
        }
        let at = match (forms.at, forms.array) {
            (_, Some((array, false))) => return self.report(array),
            (None, Some((array, true))) => return self.report(array),
            (None, None) => return,
            (Some(at), _) => at,
        };
        let written = self.text(p.offset, self.last_end);
        let msg = match forms.map {
            true => map_form(written),
            false => list_form(written),
        };
        let mut hint = name.to_string();
        if forms.ambiguous {
            hint = format!("{hint} or {}", self.read_outward(start));
        }
        let text = self.unglued(name, self.last_end);
        let mut d = Diag::new(
            if forms.map {
                "R5.map_form"
            } else {
                "R5.list_form"
            },
            at,
            msg,
        )
        .hint(hint);
        let unclear = forms.map || forms.ambiguous || forms.lossy;
        if !unclear && !self.has_comment(p.offset, self.last_end) {
            d = d.fix(p.offset, self.last_end, text);
        }
        self.report(d);
    }

    /// One message for all `signs` of the type `name` at `p`; its fix leaves what stands between
    /// them as it is.
    fn report_error_signs(&mut self, signs: &[(Pos, u32)], name: &str, p: Pos) {
        let (Some(&(first, _)), Some(&(_, end))) = (signs.first(), signs.last()) else {
            return;
        };
        let mut fixed = String::new();
        let mut at = first.offset;
        for (sign, behind) in signs {
            fixed.push_str(self.text(at, sign.offset));
            fixed.push('|');
            at = *behind;
        }
        let name = name.replace(',', ", ");
        let written = flat(self.text(p.offset, self.last_end));
        let msg = format!("a type with an error is written `{name}`, not `{written}`");
        let d = Diag::new("R12.error_sign", first, msg).hint(name);
        self.emit(d.fix(first.offset, end, fixed));
    }

    /// `text` to put in front of `end`, with a space where it would run into the next word.
    fn unglued(&self, text: &str, end: u32) -> String {
        let glued = self.src[end as usize..].starts_with(|c: char| c.is_alphanumeric() || c == '_');
        format!("{text}{}", if glued { " " } else { "" })
    }

    /// The type at token `start` once more, its ambiguous suffixes bound around the whole.
    fn read_outward(&mut self, (first, before): (usize, u32)) -> String {
        let (i, last_end) = (self.i, self.last_end);
        (self.i, self.last_end) = (first, before);
        self.outward = true;
        let mut name = String::new();
        self.type_top(&mut name, &mut false);
        self.outward = false;
        self.forms = Forms::default();
        (self.i, self.last_end) = (i, last_end);
        name
    }

    fn has_comment(&self, from: u32, to: u32) -> bool {
        let written = self.text(from, to);
        written.contains("//") || written.contains("/*")
    }

    fn type_top(&mut self, name: &mut String, nested: &mut bool) -> bool {
        if self.is_op("?") || self.is_op("??") {
            *nested |= self.is_op("??");
            self.bump();
            name.push('?');
            if self.is_op("?") || self.is_op("??") {
                *nested = true;
                self.bump();
            }
        }
        if name.starts_with('?') && self.is_op("(") {
            // `?(?int)`: a `?` before a parenthesised `?` is nested too
            if !self.elem_type(name, nested) {
                return false;
            }
            *nested |= name.starts_with("??");
        } else if !self.value_type(name, nested) {
            return false;
        }
        let mut errs = 0;
        while matches!(self.peek(), Tok::Op("|" | "!" | "||")) {
            let at = self.pos();
            let is_bar = self.is_op("|");
            self.bump();
            if is_bar {
                self.mark(at, Mark::ErrorSign);
            } else {
                self.forms.signs.push((at, self.last_end));
            }
            if !matches!(self.peek(), Tok::Ident(_) | Tok::Kw("void") | Tok::Op("[")) {
                let msg = format!(
                    "expected the error type after `|`, found {}",
                    describe(self.peek())
                );
                let hint = "name the type of the error, for example int|str";
                self.err("S1.expected_error_type", at, msg, Some(hint.into()));
                return false;
            }
            errs += 1;
            let mut e = String::new();
            if !self.base_type(&mut e, nested) {
                return false;
            }
            if errs == 1 {
                name.push('|');
                name.push_str(&e);
            } else {
                *nested = true;
            }
        }
        if self.is_op("(") && !self.no_fn {
            // a function type `R(T1, mut T2)` (R26); the checker allows it for parameters only
            if !self.fn_params(name, nested) {
                return false;
            }
            // a further `(` belongs to the type only if all of it reads as one
            while self.fn_type_end(0, true).is_some() {
                if !self.fn_params(name, nested) {
                    return false;
                }
            }
        }
        true
    }

    /// `(T1, mut T2)` of a function type, from the `(`.
    fn fn_params(&mut self, name: &mut String, nested: &mut bool) -> bool {
        let open = self.pos();
        self.mark(open, Mark::List);
        self.bump();
        let mut ps = Vec::new();
        while !self.is_op(")") && *self.peek() != Tok::Eof {
            let m = self.is_kw("mut");
            if m {
                self.bump();
            }
            let mut t = String::new();
            if !self.type_top(&mut t, nested) {
                return false;
            }
            self.no_default(
                "a function type",
                "remove the default; a function with options fits too, and they take their defaults",
            );
            ps.push(format!("{}{t}", if m { "mut " } else { "" }));
            if !self.is_op(",") {
                break;
            }
            self.bump();
        }
        if !self.close(open, ")") {
            return false;
        }
        name.push_str(&format!("({})", ps.join(",")));
        true
    }

    /// `type_top` for a type inside `( … )` or `[ … ]`, where a `(` is a function type again
    /// even in the return type of a function literal.
    fn type_within(&mut self, name: &mut String, nested: &mut bool) -> bool {
        let outer = std::mem::replace(&mut self.no_fn, false);
        let read = self.type_top(name, nested);
        self.no_fn = outer;
        read
    }

    fn base_type(&mut self, name: &mut String, nested: &mut bool) -> bool {
        match self.peek() {
            Tok::Op("[") => match self.bracket(0) {
                Some((form @ (Bracket::List | Bracket::Map), _)) => {
                    self.bracket_form(form, name, nested)
                }
                _ => self.array_type(name, nested),
            },
            Tok::Ident(m) if m == "map" && *self.peek_n(1) == Tok::Op("[") => {
                self.bump();
                self.bump();
                name.push_str("map[");
                if !self.elem_type(name, nested) || !self.expect_op("]") {
                    return false;
                }
                name.push(']');
                self.elem_type(name, nested)
            }
            Tok::Ident(n) if self.generics.contains(n) && *self.peek_n(1) == Tok::Op("[") => {
                name.push_str(n);
                self.bump();
                self.type_args(name, nested)
            }
            Tok::Ident(n) => {
                name.push_str(n);
                let qualified = self.modules.contains(n) && self.qualified_at(0);
                let own = self.is_file(n);
                self.bump();
                if qualified {
                    self.bump();
                    if let Tok::Ident(q) = self.peek() {
                        name.push('.');
                        name.push_str(q);
                    }
                    self.bump();
                    if own && self.module_targs(0) {
                        return self.type_args(name, nested);
                    }
                }
                true
            }
            Tok::Kw("void") => {
                name.push_str("void");
                self.bump();
                true
            }
            other => {
                let msg = format!("expected a type, found {}", describe(other));
                self.err("S1.expected_type", self.pos(), msg, None);
                false
            }
        }
    }

    /// `[T, U]` after the name of a generic type.
    fn type_args(&mut self, name: &mut String, nested: &mut bool) -> bool {
        let open = self.pos();
        self.bump(); // [
        name.push('[');
        let mut first = true;
        while !self.is_op("]") && *self.peek() != Tok::Eof {
            if !first {
                name.push(',');
            }
            first = false;
            let mut arg = String::new();
            if !self.type_within(&mut arg, nested) {
                return false;
            }
            name.push_str(&arg);
            if !self.is_op(",") {
                break;
            }
            self.bump();
        }
        if !self.close(open, "]") {
            return false;
        }
        name.push(']');
        true
    }

    /// Do type arguments start at `k`, after a type of a module? `[]` and `[3]` are lists.
    fn module_targs(&self, k: usize) -> bool {
        self.targs_end(k).is_some()
    }

    /// `[]T`, and the removed `[N]T` (R5): read as `[]T`, with one message and `[]` as fix.
    fn array_type(&mut self, name: &mut String, nested: &mut bool) -> bool {
        let open = self.pos();
        let from = name.len();
        self.bump();
        let negative = self.is_op("-") && matches!(self.peek_n(1), Tok::Int(..));
        if negative {
            self.bump();
        }
        // a fix only where dropping the length loses nothing but the length
        let (fixable, unknown) = match self.peek() {
            Tok::Int(..) => (self.type_at(2) || self.element_at(2), None),
            Tok::Ident(n) if self.consts.contains(n) => (true, None),
            Tok::Ident(n) => (false, Some(n.clone())),
            _ => (false, None),
        };
        let sized = matches!(self.peek(), Tok::Int(..) | Tok::Ident(_));
        if sized {
            self.bump();
        }
        if !self.expect_op("]") {
            return false;
        }
        let close = self.last_end;
        name.push_str("[]");
        if !self.elem_type(name, nested) {
            return false;
        }
        if sized {
            self.forms.lengths += 1;
            self.note_array(open, close, &name[from..], unknown, fixable);
        }
        true
    }

    /// Keeps the `R5.array_type` of this type; one without a fix outweighs one with.
    fn note_array(
        &mut self,
        open: Pos,
        close: u32,
        list: &str,
        unknown: Option<String>,
        fixable: bool,
    ) {
        self.forms.lossy |= !fixable;
        if self
            .forms
            .array
            .as_ref()
            .is_some_and(|(_, f)| !f || fixable)
        {
            return;
        }
        // a name that is neither type nor const may be the key type of a map
        let hint = match unknown {
            Some(key) => format!("use a list: {list}, or a map: map[{key}]{}", &list[2..]),
            None => format!("use a list: {list}"),
        };
        let msg = format!(
            "`{}` is an array of fixed size, which does not exist",
            type_written(self.text(open.offset, self.last_end))
        );
        let mut d = Diag::new("R5.array_type", open, msg).hint(hint);
        if fixable && !self.has_comment(open.offset, close) {
            d = d.fix(open.offset, close, "[]");
        }
        self.forms.array = Some((d, fixable));
    }

    /// `[T]` for a list and `[K]V` for a map: one message for the whole type.
    fn bracket_form(&mut self, form: Bracket, name: &mut String, nested: &mut bool) -> bool {
        self.forms.found(self.pos());
        self.forms.map |= form == Bracket::Map;
        self.bump();
        self.bracket_parts(form, name, nested)
    }

    fn bracket_parts(&mut self, form: Bracket, name: &mut String, nested: &mut bool) -> bool {
        let mut first = String::new();
        let read = if self.is_op("(") {
            self.elem_type(&mut first, nested)
        } else {
            self.type_within(&mut first, nested)
        };
        if !read || !self.expect_op("]") {
            return false;
        }
        let first = element_name(first);
        if form == Bracket::List {
            name.push_str("[]");
            name.push_str(&first);
            return true;
        }
        name.push_str(&format!("map[{first}]"));
        self.elem_type(name, nested)
    }

    /// `base_type` and the forms of other languages behind it.
    fn value_type(&mut self, name: &mut String, nested: &mut bool) -> bool {
        let from = name.len();
        if !self.base_type(name, nested) {
            return false;
        }
        self.suffix_type(name, from);
        self.pointer_type(name);
        true
    }

    /// Reads `[]`, `[3]`, … and returns the length token of each group.
    fn groups(&mut self) -> Vec<Option<&'a Tok>> {
        let mut out = Vec::new();
        while self.is_op("[") {
            let Some(width) = self.group_width(0) else {
                break;
            };
            out.push((width == 3).then(|| self.peek_n(1)));
            for _ in 0..width {
                self.bump();
            }
        }
        out
    }

    /// `int[]`, `int[3]` behind the type that starts at `from` in `name`.
    fn suffix_type(&mut self, name: &mut String, from: usize) {
        if !self.is_op("[") || self.group_width(0).is_none() {
            return;
        }
        self.forms.found(self.pos());
        let lengths = self.groups();
        // `?int[]` and `map[str]int[]` read two ways, unless the `?` and the map are bounded
        let context = open_bracket(&name[..from]);
        let prefix = &name[context..from];
        // only `map[K](V)[]` leaves a suffix behind a whole map: a bare `V` takes it itself
        let behind_map = name[from..].starts_with("map[");
        let ambiguous = behind_map || prefix.contains('?') || prefix.contains("map[");
        let in_list = prefix.contains("[]");
        let inner = match behind_map {
            true => name.len() - unwrapped(&name[from..]).len(),
            false => from,
        };
        self.forms.ambiguous |= ambiguous;
        let at = if self.outward { context } else { inner };
        name.insert_str(at, &"[]".repeat(lengths.len()));
        let kept = match lengths.as_slice() {
            [Some(Tok::Int(n, _))] => !in_list && self.literal_len() == Some(*n),
            all => all.iter().all(Option::is_none),
        };
        self.forms.lossy |= !kept;
        self.forms.lengths += lengths.iter().flatten().count();
    }

    /// The number of elements if the rest of the line is `name = [a, b, c]`.
    fn literal_len(&self) -> Option<u128> {
        if *self.peek_n(1) != Tok::Op("=") || *self.peek_n(2) != Tok::Op("[") {
            return None;
        }
        let (mut depth, mut count, mut j) = (0usize, 0u128, 3);
        let mut element = false;
        loop {
            match self.peek_n(j) {
                Tok::Op("]") if depth == 0 => break,
                Tok::Op(",") if depth == 0 => element = false,
                Tok::Eof => return None,
                t => {
                    count += u128::from(!element && *t != Tok::Nl);
                    element |= *t != Tok::Nl;
                    depth += usize::from(matches!(t, Tok::Op("(" | "[" | "{")));
                    depth -= usize::from(matches!(t, Tok::Op(")" | "]" | "}")) && depth > 0);
                }
            }
            j += 1;
        }
        matches!(
            self.peek_n(j + 1),
            Tok::Nl | Tok::Eof | Tok::Semi | Tok::Op("}")
        )
        .then_some(count)
    }

    /// `int xs[]`, `int xs[10]` in a parameter list, as in C.
    fn param_suffix(&mut self, ty: &mut TypeRef, name: &str) {
        if !self.is_op("[") || self.group_width(0).is_none() {
            return;
        }
        let open = self.pos();
        let lengths = self.groups();
        let lists = "[]".repeat(lengths.len());
        ty.name = format!("{lists}{}", element_name(std::mem::take(&mut ty.name)));
        let text = format!("{} {name}", self.written(&ty.name));
        let written = self.text(ty.pos.offset, self.last_end);
        let mut d = Diag::new("R5.list_form", open, list_form(written)).hint(text.clone());
        // C ignores the first length of a parameter; any further one is part of the type
        let lossy = lengths.iter().skip(1).any(Option::is_some);
        if !lossy && !self.has_comment(ty.pos.offset, self.last_end) {
            d = d.fix(
                ty.pos.offset,
                self.last_end,
                self.unglued(&text, self.last_end),
            );
        }
        self.report(d);
    }

    /// `T *p` (R17): the pointer is dropped, with the message of its place and no fix.
    fn pointer_type(&mut self, ty: &str) {
        if !self.is_op("*") {
            return;
        }
        let at = self.pos();
        let mut stars = 0;
        while self.is_op("*") {
            self.bump();
            stars += 1;
        }
        let hint = self.pointer_hint(ty, stars);
        // only the first error of a statement is reported
        let reported = self.silent == 0 && self.frames.last().is_none_or(Option::is_none);
        let msg = format!(
            "`{}{}` is a pointer, and pointers do not exist",
            self.written(ty),
            "*".repeat(stars)
        );
        self.report(Diag::new("R17.pointer", at, msg).hint(hint));
        // a `(` or `.` behind the name makes it a function
        if let (true, Tok::Ident(name)) = (reported, self.peek()) {
            if !matches!(self.peek_n(1), Tok::Op("(" | ".")) {
                self.pointers.insert(name.clone(), at.offset);
            }
        }
    }

    /// The messages at the declarations say what to do with the `*p` they stand for.
    fn point_to_the_body(&mut self) {
        for d in self.out.iter_mut().filter(|d| d.id == "R17.pointer") {
            let Some(name) = self.silenced.get(&d.pos.offset) else {
                continue;
            };
            if let Some(hint) = &mut d.hint {
                hint.push_str(&format!("; in the body write {name}, not *{name}"));
            }
        }
    }

    /// What to write instead of the pointer to `ty`; the next token is the declared name.
    fn pointer_hint(&self, ty: &str, stars: usize) -> String {
        let name = match self.peek() {
            Tok::Ident(n) => n.as_str(),
            _ => "",
        };
        if ty == "char" && stars == 1 {
            return format!("str {name}").trim_end().to_string();
        }
        if ty == "void" || stars > 1 {
            return "pass the value itself".into();
        }
        if name.is_empty() {
            return format!("write {ty}");
        }
        match (self.peek_n(1), self.peek_n(2)) {
            (Tok::Op("("), _) => return format!("return the value: {ty} {name}(…)"),
            (Tok::Op("."), Tok::Ident(method)) => {
                return format!("return the value: {ty} {name}.{method}(…)")
            }
            _ => {}
        }
        let before = self.type_start.checked_sub(1).map(|j| &self.t[j].tok);
        if matches!(before, Some(Tok::Op("(" | ",") | Tok::Kw("mut"))) {
            return format!(
                "{ty} {name}, or mut {ty} {name} if the function changes the caller's variable (called with mut)"
            );
        }
        let target = ty.trim_start_matches('?');
        match self.enclosing_struct() {
            Some(s) if s == target => {
                format!("keep linked values in a list: []{target} {name} = []")
            }
            Some(_) => format!("{ty} {name}"),
            None => format!(
                "a variable holds its own value: {}",
                self.own_value(ty, name)
            ),
        }
    }

    /// `T p = value` for the declaration at the name: the whole initialiser without its `&`.
    fn own_value(&self, ty: &str, name: &str) -> String {
        if *self.peek_n(1) != Tok::Op("=") {
            return format!("{ty} {name} = …");
        }
        let first = 2 + usize::from(*self.peek_n(2) == Tok::Op("&"));
        let (mut j, mut depth) = (first, 0i32);
        loop {
            match self.peek_n(j) {
                Tok::Eof => break,
                Tok::Nl | Tok::Semi if depth == 0 => break,
                Tok::Op("}" | ",") if depth == 0 => break,
                Tok::Op("(" | "[" | "{") => depth += 1,
                Tok::Op(")" | "]" | "}") => depth -= 1,
                _ => {}
            }
            j += 1;
        }
        if j == first {
            return format!("{ty} {name} = …");
        }
        match one_line(self.text(self.tok(first).pos.offset, self.tok(j - 1).end)) {
            "NULL" | "nullptr" | "null" => format!("?{} {name} = none", ty.trim_start_matches('?')),
            value => format!("{ty} {name} = {value}"),
        }
    }

    /// The name of the `struct` whose braces the current type stands in.
    fn enclosing_struct(&self) -> Option<&'a str> {
        let mut depth = 0;
        for j in (0..self.type_start).rev() {
            match self.t[j].tok {
                Tok::Op("}") => depth += 1,
                Tok::Op("{") if depth > 0 => depth -= 1,
                Tok::Op("{") => {
                    let header = self.t[..j].iter().rev().take_while(|t| t.tok != Tok::Nl);
                    let words: Vec<&'a Tok> = header.map(|t| &t.tok).collect();
                    return match words.as_slice() {
                        [.., Tok::Ident(n), Tok::Kw("struct")] => Some(n),
                        _ => None,
                    };
                }
                _ => {}
            }
        }
        None
    }

    /// The element type of a list, array or map: `?T`, `T` or `(type)`.
    fn elem_type(&mut self, name: &mut String, nested: &mut bool) -> bool {
        if self.is_op("(") {
            let open = self.pos();
            self.bump();
            let mut inner = String::new();
            if !self.type_within(&mut inner, nested) || !self.close(open, ")") {
                return false;
            }
            if !inner.contains(['|', '(']) {
                self.mark(open, Mark::Parens);
            }
            // only `|E` needs the parentheses; `[](?int)` is `[]?int`
            if inner.contains('|') || inner.contains('(') {
                inner = format!("({inner})");
            }
            name.push_str(&inner);
            return true;
        }
        if self.is_op("?") || self.is_op("??") {
            *nested |= self.is_op("??");
            self.bump();
            name.push('?');
        }
        if name.ends_with('?') && self.is_op("(") {
            let at = name.len();
            let ok = self.elem_type(name, nested);
            *nested |= name[at..].starts_with('?');
            return ok;
        }
        self.value_type(name, nested)
    }

    /// `[T, ordered U]` after the name of a function, struct or enum (R27).
    fn tparams(&mut self, name: &str) -> Vec<TParam> {
        let mut out = Vec::new();
        if !self.is_op("[") {
            return out;
        }
        let open = self.pos();
        self.bump();
        if self.is_op("]") {
            self.bump();
            let msg = no_type_params(name);
            let d = Diag::new("R27.empty_type_params", open, msg);
            self.emit(d.fix(open.offset, self.last_end, ""));
            return out;
        }
        self.mark(open, Mark::List);
        while !self.is_op("]") && *self.peek() != Tok::Eof {
            let Some((first, fpos)) = self.name() else {
                break;
            };
            let (name, pos, bound) = match self.peek() {
                Tok::Ident(_) => {
                    let Some((n, p)) = self.name() else { break };
                    (n, p, Some((first, fpos)))
                }
                _ => (first, fpos, None),
            };
            out.push(TParam { name, pos, bound });
            if !self.is_op(",") {
                break;
            }
            self.bump();
        }
        self.close(open, "]");
        out
    }

    /// The function header at the current token, without consuming it.
    fn header(&self) -> Option<Header<'a>> {
        let ret = self.type_end(0)?;
        let mut k = ret;
        if let Some(r) = self
            .type_end(k)
            .filter(|&r| *self.peek_n(r) == Tok::Op("."))
        {
            k = r + 1;
        }
        let name_at = k;
        if !matches!(self.peek_n(name_at), Tok::Ident(_)) {
            return None;
        }
        let mut open = name_at + 1;
        while !matches!(self.peek_n(open), Tok::Op("(" | "{") | Tok::Nl | Tok::Eof) {
            open += 1;
        }
        if *self.peek_n(open) != Tok::Op("(") {
            return None;
        }
        let name = (ret..=name_at).map(|j| self.peek_n(j)).collect();
        let mut signature: Vec<&Tok> = (0..=open).map(|j| self.peek_n(j)).collect();
        let end = self.parameters(open + 1, &mut signature)?;
        Some(Header {
            name,
            name_at,
            end,
            signature,
        })
    }

    /// The offset behind the `)` of the parameter list whose first token is at `j`; everything
    /// but the parameter names goes into `signature`.
    fn parameters(&self, mut j: usize, signature: &mut Vec<&'a Tok>) -> Option<usize> {
        let (mut depth, mut param) = (1, true);
        while depth > 0 {
            if param {
                j = self.unnamed_type(j, signature);
            }
            match self.peek_n(j) {
                Tok::Op("(" | "[" | "{") => depth += 1,
                Tok::Op(")" | "]" | "}") => depth -= 1,
                Tok::Eof => return None,
                _ => {}
            }
            param = depth == 1 && *self.peek_n(j) == Tok::Op(",");
            if *self.peek_n(j) != Tok::Nl {
                signature.push(self.peek_n(j));
            }
            j += 1;
        }
        Some(j)
    }

    /// Takes `[mut] T` of a named parameter at `j` and returns the offset behind the name;
    /// `j` itself if the parameter has none.
    fn unnamed_type(&self, j: usize, signature: &mut Vec<&'a Tok>) -> usize {
        let first = j + usize::from(*self.peek_n(j) == Tok::Kw("mut"));
        let named = self
            .type_end(first)
            .filter(|&e| matches!(self.peek_n(e), Tok::Ident(_)));
        let Some(e) = named else { return j };
        signature.extend((j..e).map(|i| self.peek_n(i)));
        e + 1
    }

    /// The headers at the top level that have a body.
    fn definitions(&mut self) -> std::rc::Rc<Vec<Header<'a>>> {
        if let Some(found) = &self.definitions {
            return found.clone();
        }
        let here = self.i;
        let mut found = Vec::new();
        let mut depth = 0usize;
        for k in 0..self.t.len() {
            let line_start = k == 0 || self.t[k - 1].tok == Tok::Nl;
            match self.t[k].tok {
                Tok::Op("{") => depth += 1,
                Tok::Op("}") => depth = depth.saturating_sub(1),
                _ => {}
            }
            if depth > 0 || !line_start {
                continue;
            }
            self.i = k;
            let Some(h) = self.header() else { continue };
            let mut j = h.end;
            while *self.peek_n(j) == Tok::Nl {
                j += 1;
            }
            if matches!(self.peek_n(j), Tok::Op("{" | ":")) {
                found.push(h);
            }
        }
        self.i = here;
        let found = std::rc::Rc::new(found);
        self.definitions = Some(found.clone());
        found
    }

    /// `int f(int n);` next to the definition of `f`: one `R3.prototype`, whose fix removes the
    /// line if the definition says the same and the line holds nothing else.
    fn prototype(&mut self) -> bool {
        let Some(h) = self.header() else { return false };
        let ends = match self.peek_n(h.end) {
            Tok::Semi | Tok::Eof => true,
            Tok::Nl => *self.peek_n(h.end + 1) != Tok::Op("{"),
            _ => false,
        };
        if !ends {
            return false;
        }
        let all = self.definitions();
        let mut same = all.iter().filter(|d| d.name == h.name).peekable();
        if same.peek().is_none() {
            return false;
        }
        let start = self.pos().offset as usize;
        let at = self.tok(h.name_at).pos;
        let first = self.tok(h.name_at + 1 - h.name.len()).pos.offset;
        let name = self.text(first, self.tok(h.name_at).end);
        for _ in 0..h.end {
            self.bump();
        }
        if *self.peek() == Tok::Semi {
            self.bump();
        }
        let hint = "remove this line: functions may be used before they are declared";
        let msg = format!("`{name}` is declared twice, and here it has no body");
        let mut d = Diag::new("R3.prototype", at, msg).hint(hint);
        let line = self.removable_line(start);
        if let Some((from, to)) = line.filter(|_| same.any(|d| d.signature == h.signature)) {
            d = d.fix(from, to, "");
        }
        self.report(d);
        true
    }

    /// The bytes of the lines from `start` to the last token, if they hold nothing else.
    fn removable_line(&self, start: usize) -> Option<(u32, u32)> {
        let line = self.src[..start].rfind('\n').map_or(0, |i| i + 1);
        let rest = self.last_end as usize;
        let next = self.src[rest..]
            .find('\n')
            .map_or(self.src.len(), |i| rest + i + 1);
        let text = &self.src[line..next];
        // `} int f();` and `$ int f();` hold more than the prototype
        let alone = self.src[line..start].trim().is_empty()
            && matches!(self.peek(), Tok::Nl | Tok::Eof)
            && !text.contains("//")
            && !text.contains("/*");
        alone.then_some((line as u32, next as u32))
    }

    fn func(&mut self) -> Option<Func> {
        if self.prototype() {
            return None;
        }
        let header = self.pos().offset;
        let mut ret = self.type_ref();
        let recv = if self
            .type_end(0)
            .is_some_and(|e| *self.peek_n(e) == Tok::Op("."))
        {
            let t = self.type_ref();
            self.bump(); // .
            Some(t)
        } else {
            None
        };
        let (name, pos) = self.name()?;
        let tparams = self.tparams(&name);
        let mut params = Vec::new();
        let mut mut_self = None;
        if self.is_op("{") {
            let p = self.pos();
            let hint = format!("{}() {{", self.text(header, self.last_end));
            self.err(
                "S1.fn_needs_params",
                p,
                format!("function `{name}` needs a parameter list"),
                Some(hint),
            );
        } else {
            let open = self.pos();
            self.mark(open, Mark::List);
            self.bump(); // (
            if self.is_kw("void") && *self.peek_n(1) == Tok::Op(")") {
                let p = self.pos();
                let hint = format!("{}() {{", self.text(header, open.offset));
                let msg =
                    format!("`void` is in the parameter list of `{name}`, but is not a parameter");
                self.err("S1.empty_params", p, msg, Some(hint));
                self.bump();
            }
            // `name: T` and `-> T` from other languages: one R2 with the whole header
            let mut foreign: Option<(Pos, &'static str, String)> = None;
            while !self.is_op(")") {
                if self.drop_inner_pubs() {
                    continue;
                }
                if self.is_kw("mut") && *self.peek_n(1) == Tok::Kw("self") {
                    let p = self.pos();
                    if recv.is_some() && params.is_empty() && mut_self.is_none() {
                        mut_self = Some(p);
                    } else {
                        let (msg, hint) = match &recv {
                            Some(t) => (
                                format!("`mut self` is a parameter of `{name}`, but not the first one"),
                                format!("write it first: {}.{name}(mut self, …)", self.written(&t.name)),
                            ),
                            None => (
                                format!("`{name}` has `mut self`, but is not a method"),
                                format!("a method has its type in front of the name: T.{name}(mut self, …)"),
                            ),
                        };
                        self.err("R7.mut_self_position", p, msg, Some(hint));
                    }
                    self.bump();
                    self.bump();
                    if !self.is_op(",") {
                        break;
                    }
                    self.bump();
                    continue;
                }
                let mut_pos = self.is_kw("mut").then(|| self.pos());
                if mut_pos.is_some() {
                    self.bump();
                }
                if matches!(self.peek(), Tok::Ident(_)) && *self.peek_n(1) == Tok::Op(":") {
                    let (n, p) = self.name()?;
                    let msg = format!(
                        "the type of `{n}` comes after its name, but belongs in front of it"
                    );
                    foreign.get_or_insert((p, "R2.type_first", msg));
                    self.bump(); // :
                    let ty = self.type_ref();
                    params.push(Param {
                        ty,
                        name: n,
                        pos: p,
                        mut_pos,
                        default: None,
                    });
                } else {
                    let mut ty = self.type_ref();
                    let (n, p) = self.name()?;
                    self.param_suffix(&mut ty, &n);
                    let default = self.param_default();
                    params.push(Param {
                        ty,
                        name: n,
                        pos: p,
                        mut_pos,
                        default,
                    });
                }
                if !self.is_op(",") {
                    break;
                }
                self.bump(); // a trailing comma is allowed
            }
            if !self.close(open, ")") {
                return None;
            }
            if self.is_op("-") && *self.peek_n(1) == Tok::Op(">") {
                let msg = format!(
                    "the return type of `{name}` comes after the parameters, but belongs in front of the name"
                );
                foreign.get_or_insert((self.pos(), "R2.return_first", msg));
                self.bump();
                self.bump();
                ret = self.type_ref();
            }
            if let Some((p, id, msg)) = foreign {
                let list: Vec<String> = params
                    .iter()
                    .map(|q| format!("{} {}", self.written(&q.ty.name), q.name))
                    .collect();
                let ret = self.written(&ret.name);
                let hint = format!("{ret} {name}({}) {{", list.join(", "));
                self.err(id, p, msg, Some(hint));
            }
        }
        self.enclose(header, Some(&name));
        let body = if self.is_op(":") {
            self.short_function(&ret, header)?
        } else {
            self.body("function", header)?
        };
        self.mark_function(&body, &ret, header);
        Some(Func {
            ret,
            recv,
            name,
            pos,
            mut_self,
            params,
            body,
            tparams,
            inst: Inst::default(),
            header: None,
        })
    }

    fn empty_type_args(&self) -> bool {
        self.is_op("[") && *self.peek_n(1) == Tok::Op("]")
    }

    /// `[const] T name = value`. Only at the top level a hint keeps the `const`; inside a function
    /// the checker reports it.
    fn var_decl(&mut self, top: bool) -> Option<VarDecl> {
        let is_const = self.is_kw("const");
        if is_const {
            self.bump();
        }
        self.declaring = true;
        let ty = self.type_ref();
        let (name, pos) = self.name()?;
        if top && self.empty_type_args() && *self.peek_n(2) == Tok::Op(".") {
            // `int P[].get()`: the receiver of a method
            let open = self.pos();
            self.bump();
            self.bump();
            let d = Diag::new("R27.empty_type_params", open, no_type_params(&name));
            self.report(d.fix(open.offset, self.last_end, ""));
            return None;
        }
        if self.c_array_ahead() {
            let place = match top {
                true => ArrayPlace::Global,
                false => ArrayPlace::Variable,
            };
            let (ty, value) = self.c_array(ty, &name, place)?;
            let value = value.unwrap_or_else(|| self.missing(pos));
            return Some(VarDecl {
                is_const,
                ty,
                name,
                pos,
                value,
            });
        }
        if !self.is_op("=") {
            // a global that may change is reported for that, not for its value
            if is_const || !top {
                self.needs_value(&ty, &name, pos, top);
            }
            let value = self.missing(pos);
            return Some(VarDecl {
                is_const,
                ty,
                name,
                pos,
                value,
            });
        }
        self.bump();
        let value = self.expr();
        Some(VarDecl {
            is_const,
            ty,
            name,
            pos,
            value,
        })
    }

    fn needs_value(&mut self, ty: &TypeRef, name: &str, pos: Pos, top: bool) {
        let c = if top { "const " } else { "" };
        let before = format!("give it a value: {c}{} {name} = ", self.written(&ty.name));
        let hint = format!("{before}…");
        // nobody means a constant that is `0`: a const keeps the `…`
        if !top {
            self.unfilled.push(Unfilled {
                at: pos,
                before,
                ty: ty.name.clone(),
                lengths: Vec::new(),
                owner: None,
            });
        }
        let msg = format!("`{name}` needs a value");
        self.err("R2.needs_value", pos, msg, Some(hint));
    }

    /// A variable at the top level: only `const` is global (R4).
    fn global_var(&mut self, v: &VarDecl) {
        let value = match self.is_constant(&v.value) {
            true => one_line(self.expr_text(&v.value)),
            false => "…",
        };
        let hint = format!(
            "if it never changes: const {} {} = {value}; else declare it in main and pass it with mut",
            self.written(&v.ty.name),
            v.name
        );
        let msg = format!("variable `{}` outside a function", v.name);
        self.err("R4.var_outside_fn", v.pos, msg, Some(hint));
    }

    /// Whether the value can be that of a global const. A call other than a conversion and a
    /// struct literal cannot.
    fn is_constant(&self, e: &Expr) -> bool {
        let all = |es: &[Expr]| es.iter().all(|e| self.is_constant(e));
        match &e.kind {
            ExprKind::Int(..)
            | ExprKind::Float(_)
            | ExprKind::Rune(_)
            | ExprKind::Bool(_)
            | ExprKind::NoneVal => true,
            ExprKind::Str(parts) => parts.iter().all(|p| matches!(p, StrSeg::Lit(_))),
            ExprKind::Ident(n) => self.consts.contains(n),
            // a variant or a const of a module
            ExprKind::Field(..) => true,
            ExprKind::Unary(_, x) | ExprKind::Paren(x) | ExprKind::SomeVal(x) => {
                self.is_constant(x)
            }
            ExprKind::Binary(_, a, b, _) => self.is_constant(a) && self.is_constant(b),
            ExprKind::ListLit(es) => all(es),
            ExprKind::MapLit(es) => {
                (es.iter()).all(|(k, v)| self.is_constant(k) && self.is_constant(v))
            }
            ExprKind::Call(f, args) => {
                matches!(&f.kind, ExprKind::Ident(n) if NUMBER_TYPES.contains(&n.as_str()))
                    && all(args)
            }
            _ => false,
        }
    }

    /// `name[3]`, `name[]`, `name[3][4]` behind the name of a variable or field: groups that
    /// close on their line, then a value or the end of the declaration.
    fn c_array_ahead(&self) -> bool {
        let mut k = 0;
        while *self.peek_n(k) == Tok::Op("[") {
            let mut depth = 0;
            loop {
                match self.peek_n(k) {
                    Tok::Op("[") => depth += 1,
                    Tok::Op("]") => depth -= 1,
                    Tok::Nl | Tok::Eof => return false,
                    _ => {}
                }
                k += 1;
                if depth == 0 {
                    break;
                }
            }
        }
        k > 0
            && matches!(
                self.peek_n(k),
                Tok::Nl | Tok::Eof | Tok::Semi | Tok::Op("=" | "}")
            )
    }

    /// The C form `int a[10]` (R5): one message with the list declaration, read on as that list.
    fn c_array(
        &mut self,
        mut ty: TypeRef,
        name: &str,
        place: ArrayPlace,
    ) -> Option<(TypeRef, Option<Expr>)> {
        let open = self.pos();
        let mut lengths = Vec::new();
        while self.is_op("[") {
            lengths.push(self.array_length()?);
        }
        let end = self.last_end;
        let element = std::mem::take(&mut ty.name);
        let lists = "[]".repeat(lengths.len());
        ty.name = format!("{lists}{}", element_name(element.clone()));
        let is_char = element == "char";
        let typed = match is_char {
            true => "str".to_string(),
            false => self.written(&ty.name),
        };
        let c = match place {
            ArrayPlace::Global => "const ",
            _ => "",
        };
        let before = format!("{c}{typed} {name} = ");

        let (text, value) = if self.is_op("=") {
            self.bump();
            self.array_value(&element, lengths.len(), &place)
        } else if is_char && matches!(place, ArrayPlace::Variable | ArrayPlace::Field(_)) {
            ("\"\"".to_string(), None)
        } else {
            let text = self.unfilled_list(open, &before, element, &lengths, &place);
            (text.to_string(), None)
        };
        let fixable = !is_char
            && value
                .as_ref()
                .is_some_and(|v| self.keeps_length(v, &lengths));

        let written = self.text(ty.pos.offset, end);
        let msg = match is_char {
            true => format!("`{written}` is not how text is declared: its type is `str`"),
            false => list_form(written),
        };
        let mut d = Diag::new("R5.list_form", open, msg).hint(format!("{before}{text}"));
        if fixable && !self.has_comment(ty.pos.offset, end) {
            let written = format!("{typed} {name}");
            d = d.fix(ty.pos.offset, end, self.unglued(&written, end));
        }
        self.report(d);
        Some((ty, value))
    }

    /// The value behind `=` as the hint writes it, and as read unless it is C's braces.
    fn array_value(
        &mut self,
        element: &str,
        levels: usize,
        place: &ArrayPlace,
    ) -> (String, Option<Expr>) {
        if self.is_op("{") {
            return (self.brace_list(element, levels), None);
        }
        let value = self.expr();
        let text = match element == "char" && matches!(value.kind, ExprKind::Str(_)) {
            true => one_line(self.expr_text(&value)).to_string(),
            false => self.list_text(&value, place),
        };
        (text, Some(value))
    }

    /// One `[…]`; the length as written, `None` for `[]`.
    fn array_length(&mut self) -> Option<Option<(String, Option<u128>)>> {
        self.bump(); // [
        if self.is_op("]") {
            self.bump();
            return Some(None);
        }
        let number = match self.peek() {
            Tok::Int(n, _) if *self.peek_n(1) == Tok::Op("]") => Some(*n),
            _ => None,
        };
        let length = self.expr();
        let text = self.expr_text(&length).to_string();
        self.expect_op("]").then_some(Some((text, number)))
    }

    /// The value of a list declaration that has none: `repeat` with the lengths, filled in
    /// later, and `[]` where a length is missing. A const and a global take neither.
    fn unfilled_list(
        &mut self,
        at: Pos,
        before: &str,
        element: String,
        lengths: &[Option<(String, Option<u128>)>],
        place: &ArrayPlace,
    ) -> &'static str {
        if matches!(place, ArrayPlace::Global) {
            return "…";
        }
        let written: Option<Vec<String>> = (lengths.iter())
            .map(|l| l.as_ref().map(|(text, _)| text.clone()))
            .collect();
        let Some(lengths) = written else {
            return "[]";
        };
        let owner = match place {
            ArrayPlace::Field(owner) => Some(owner.clone()),
            _ => None,
        };
        self.unfilled.push(Unfilled {
            at,
            before: before.to_string(),
            ty: element,
            lengths,
            owner,
        });
        "[]"
    }

    /// No fix may drop a length that the value does not show.
    fn keeps_length(&self, value: &Expr, lengths: &[Option<(String, Option<u128>)>]) -> bool {
        let unsized_form = lengths.iter().all(Option::is_none);
        match (&value.kind, lengths) {
            (ExprKind::ListLit(es), [Some((_, Some(n)))]) => *n == es.len() as u128,
            (ExprKind::ListLit(_), _) => unsized_form,
            (ExprKind::Ident(_) | ExprKind::Call(..) | ExprKind::Field(..), _) => unsized_form,
            _ => false,
        }
    }

    /// The written value behind `name =`; `…` where it cannot stand there as it is.
    fn list_text(&self, value: &Expr, place: &ArrayPlace) -> String {
        let could_be_list = matches!(
            value.kind,
            ExprKind::ListLit(_) | ExprKind::Ident(_) | ExprKind::Call(..) | ExprKind::Field(..)
        );
        let at_top = matches!(place, ArrayPlace::Global);
        if !could_be_list || (at_top && !self.is_constant(value)) {
            return "…".to_string();
        }
        one_line(self.expr_text(value)).to_string()
    }

    /// C's `{1, 2, 3}` as `[1, 2, 3]`: plain values in as many levels as there are lengths,
    /// else `…`. Reads the braces, so that nothing else is reported for them.
    fn brace_list(&mut self, element: &str, levels: usize) -> String {
        let scalar = NUMBER_TYPES.contains(&element) || matches!(element, "bool" | "str" | "rune");
        let (mut depth, mut deepest, mut plain) = (0, 0, scalar);
        let mut text = String::new();
        loop {
            let token = self.tok(0);
            match &token.tok {
                Tok::Op("{") => {
                    depth += 1;
                    deepest = deepest.max(depth);
                    text.push('[');
                }
                Tok::Op("}") => {
                    depth -= 1;
                    let kept = text.trim_end_matches(", ").len();
                    text.truncate(kept);
                    text.push(']');
                }
                Tok::Op(",") => text.push_str(", "),
                Tok::Nl => {}
                Tok::Eof => return "…".to_string(),
                Tok::Int(..)
                | Tok::Float(_)
                | Tok::Rune(_)
                | Tok::Str(_)
                | Tok::Ident(_)
                | Tok::Kw("true" | "false")
                | Tok::Op("-") => text.push_str(self.text(token.pos.offset, token.end)),
                _ => plain = false,
            }
            self.bump();
            if depth == 0 {
                break;
            }
        }
        let empty = text == "[]";
        match plain && (deepest == levels || empty) {
            true => text,
            false => "…".to_string(),
        }
    }

    /// The type a value shows by itself: a literal, `Point{…}`, `Shape.Rect(1, 2)`. `Shape.Rect`
    /// without values may also be the function that makes one.
    fn shown_type(&self, value: &Expr) -> Option<String> {
        let name = match &value.kind {
            ExprKind::Int(..) => "int",
            ExprKind::Float(_) => "f64",
            ExprKind::Bool(_) => "bool",
            ExprKind::Str(_) => "str",
            ExprKind::StructLit(name, _) => name,
            ExprKind::Call(f, _) => self.enum_before(f)?,
            _ => return None,
        };
        // a generic type does not show its type arguments, and only a loaded module tells
        // whether its type is generic
        let unsure = self.generics.contains(name) || name.contains('.') && !self.loaded;
        (!unsure).then(|| self.written(name))
    }

    /// `Shape` of `Shape.Rect`.
    fn enum_before<'e>(&self, f: &'e Expr) -> Option<&'e str> {
        let ExprKind::Field(of, _) = &f.kind else {
            return None;
        };
        match &of.kind {
            ExprKind::Ident(name) if self.types.contains(name) => Some(name),
            _ => None,
        }
    }

    /// `assert x == 1`, as Python writes it: reported and read as the call.
    fn bare_assert(&mut self) -> Option<Stmt> {
        let start = self.pos();
        self.bump();
        let cond = self.expr();
        let end = self.last_end;
        let call = format!("assert({})", one_line(self.expr_text(&cond)));
        let msg = "`assert` needs parentheses around its condition";
        let mut d = Diag::new("S1.assert_parens", start, msg.to_string()).hint(call);
        // anything more on the line, as Python's message, leaves nothing safe to write
        if matches!(self.peek(), Tok::Nl | Tok::Eof | Tok::Semi | Tok::Op("}")) {
            let text = self.text(cond.pos.offset, end);
            d = d.fix(start.offset, end, format!("assert({text})"));
        } else if self.is_op(",") {
            self.bump();
            self.expr();
        }
        self.report(d);
        let callee = Expr {
            kind: ExprKind::Ident("assert".into()),
            pos: start,
            end: start.offset + "assert".len() as u32,
        };
        Some(Stmt::Call(Expr {
            kind: ExprKind::Call(Box::new(callee), vec![cond]),
            pos: start,
            end,
        }))
    }

    /// `var/let/auto x = v`: R2 with the derived type; it still counts as a declaration.
    fn foreign_var(&mut self, top: bool) -> Option<VarDecl> {
        let start = self.pos();
        self.bump();
        let word = self.text(start.offset, self.last_end);
        let (name, pos) = self.name()?;
        if !self.expect_op("=") {
            return None;
        }
        let value = self.expr();
        let ty = self.shown_type(&value);
        let c = if top { "const " } else { "" };
        let v = self.expr_text(&value);
        // a const holds no struct
        let in_main = top && matches!(value.kind, ExprKind::StructLit(..));
        let hint = match &ty {
            Some(t) if in_main => format!("declare it in main: {t} {name} = {v}"),
            Some(t) => {
                let vowel = t.to_lowercase().starts_with(['a', 'e', 'i', 'o']);
                let a = if vowel || t == "f64" { "an" } else { "a" };
                format!("the value is {a} {t}, so write {c}{t} {name} = {v}")
            }
            None => format!("write its type: {c}T {name} = {v}"),
        };
        let msg = format!("`{name}` has no type: `{word}` does not say which one");
        let mut d = Diag::new("R2.decl_needs_type", start, msg).hint(hint);
        if let Some(t) = ty.as_ref().filter(|_| !in_main) {
            d = d.fix(start.offset, value.pos.offset, format!("{c}{t} {name} = "));
        }
        self.report(d);
        let ty = TypeRef {
            name: ty.unwrap_or("?".into()),
            pos: start,
        };
        Some(VarDecl {
            is_const: false,
            ty,
            name,
            pos,
            value,
        })
    }

    // ---- blocks and statements ----

    /// The body of a header; it must start on the header's line (R3).
    fn body(&mut self, what: &str, header_start: u32) -> Option<Block> {
        if self.is_op("=") && matches!(what, "if" | "else if" | "while") {
            let head = self.text(header_start, self.last_end);
            let p = self.pos();
            self.bump();
            let rhs = self.expr();
            let hint = format!("{head} == {} {{", self.expr_text(&rhs));
            let d = Diag::new("S1.assign_in_cond", p, "`=` assigns; compare with `==`")
                .hint(hint)
                .fix(p.offset, p.offset + 1, "==");
            self.report(d);
        }
        if self.is_op(":") && what != "test" {
            return self.short_body(what, header_start);
        }
        if self.is_op("{") {
            let block = self.block();
            return Some(block);
        }
        let p = self.pos();
        let head = self.text(header_start, self.last_end);
        if *self.peek() == Tok::Nl && *self.peek_n(1) == Tok::Op("{") {
            let msg = format!(
                "the `{{` of {} is on the next line, but belongs at the end of this one",
                named_head(what)
            );
            let d = Diag::new("R3.body_next_line", p, msg)
                .hint(format!("{head} {{"))
                .fix(self.last_end, self.tok(1).pos.offset, " ");
            self.report(d);
            self.bump();
            return Some(self.block());
        }
        let msg = format!(
            "expected `{{` to start the body of {}, found {}",
            named_head(what),
            describe(self.peek())
        );
        self.err(
            "R3.body_expected_brace",
            p,
            msg,
            Some(format!("put the body in braces: {head} {{ … }}")),
        );
        None
    }

    fn block(&mut self) -> Block {
        let pos = self.pos();
        self.mark(pos, Mark::Block);
        let mut stmts = Vec::new();
        if !self.enter() {
            self.skip_block();
            self.leave();
            return Block { stmts, pos };
        }
        self.bump(); // {
        self.skip_nl();
        let mut cut = false; // the last statement was reported
        loop {
            let before = self.i;
            if self.is_op("}") {
                self.bump();
                break;
            }
            if self.nested_function() {
                cut = false;
                continue;
            }
            if *self.peek() == Tok::Eof || self.func_start() {
                // a statement cut off by the end of the file was reported already
                if !(cut && *self.peek() == Tok::Eof) {
                    self.never_closed(pos);
                }
                break;
            }
            let n = self.out.len();
            if let Some(s) = self.unit(|p| p.stmt()) {
                stmts.push(s);
            }
            cut = self.out.len() > n;
            if self.i == before {
                self.bump(); // never loop without progress
            }
        }
        self.leave();
        Block { stmts, pos }
    }

    /// Reported once, at the innermost open block; the outer ones share the cause.
    fn never_closed(&mut self, pos: Pos) {
        if self.unclosed {
            return;
        }
        self.unclosed = true;
        // a statement cut off by the end of the file was already reported there
        if *self.peek() == Tok::Eof && self.out.last().is_some_and(|d| d.pos == self.pos()) {
            return;
        }
        let hint = match self.peek() {
            Tok::Eof => "add `}`".to_string(),
            _ => format!("add `}}` before line {}", self.pos().line),
        };
        self.emit(Diag::new("S1.block_unclosed", pos, "this block is never closed").hint(hint));
    }

    fn stmt(&mut self) -> Option<Stmt> {
        let p = self.pos();
        match self.peek() {
            Tok::Kw("pub") if self.balanced => self.pub_stmt(),
            Tok::Kw("if") => self.if_stmt(),
            Tok::Kw("switch") => self.switch_stmt(),
            Tok::Kw("while") => {
                self.bump();
                let cond = self.head_expr();
                let body = self.body("while", p.offset)?;
                self.mark_statement(&body, p.offset, true);
                Some(Stmt::While { cond, body, pos: p })
            }
            Tok::Kw("for") => self.for_stmt(),
            Tok::Kw("break") => {
                self.bump();
                Some(Stmt::Break(p))
            }
            Tok::Kw("continue") => {
                self.bump();
                Some(Stmt::Continue(p))
            }
            Tok::Kw("return") => {
                self.bump();
                let value = match self.peek() {
                    Tok::Nl | Tok::Eof | Tok::Semi | Tok::Op("}") => None,
                    _ => Some(self.expr()),
                };
                Some(Stmt::Return(value, p))
            }
            Tok::Kw("defer") => self.defer_stmt(),
            Tok::Kw("const") => self.var_decl(false).map(Stmt::Var),
            Tok::Kw("else") => {
                let hint = "write it directly after the `}` of an if: if … { … } else { … }";
                let msg = "this `else` has no `if` in front of it";
                self.err("S1.else_without_if", p, msg, Some(hint.into()));
                None
            }
            Tok::Ident(w) if w == "_" && *self.peek_n(1) == Tok::Op("=") => {
                self.bump();
                self.bump();
                let e = self.expr();
                Some(Stmt::Discard(e, p))
            }
            _ if self.elif_at(0) => {
                self.report_elif();
                None
            }
            _ if self.word_at(0, FOREIGN_VAR) && self.name_at(1) => {
                self.foreign_var(false).map(Stmt::Var)
            }
            _ if self.word_at(0, FOREIGN_FUNC) && self.name_at(1) => {
                self.foreign_func();
                None
            }
            Tok::Kw("extern") if matches!(self.peek_n(1), Tok::Str(..)) => {
                let hint = "move it out of the function".to_string();
                let msg =
                    "this `extern` block is inside a function, but blocks stand at the top level";
                self.err("R17.extern_form", p, msg, Some(hint));
                self.extern_block();
                None
            }
            Tok::Kw("test") => {
                let hint = "move it out of the function".to_string();
                self.err(
                    "R18.test_nested",
                    p,
                    "this test is inside a function, but tests belong at the top level",
                    Some(hint),
                );
                let _ = self.test_decl();
                None
            }
            _ if self.assert_unopened() => self.bare_assert(),
            _ if self.decl_start() => self.var_decl(false).map(Stmt::Var),
            _ => self.expr_stmt(),
        }
    }

    /// `defer X` (R23): any other statement than a call is reported.
    fn defer_stmt(&mut self) -> Option<Stmt> {
        let pos = self.pos();
        self.bump();
        let at = self.pos();
        if matches!(self.peek(), Tok::Nl | Tok::Eof | Tok::Semi | Tok::Op("}")) {
            let hint = "write the call on the same line: defer f(…)".to_string();
            self.err(
                "R23.not_a_call",
                pos,
                "defer takes a call, and none follows",
                Some(hint),
            );
            return None;
        }
        if self.is_op("{") {
            self.skip_block();
            self.not_a_call(at, "a block");
            return None;
        }
        let first = describe(self.peek());
        self.deferred = Some(at.offset);
        let what = match self.stmt()? {
            s @ (Stmt::Call(_) | Stmt::Discard(..)) if is_deferrable(&s) => {
                return Some(Stmt::Defer(Box::new(s), pos));
            }
            Stmt::Var(_) | Stmt::Assign { .. } | Stmt::Call(_) | Stmt::Discard(..) => {
                format!("`{}`", flat(self.text(at.offset, self.last_end)))
            }
            _ => first,
        };
        self.not_a_call(at, &what);
        None
    }

    /// `defer x`, `defer void() { … }`, `defer void() { … }()`.
    fn deferred_value(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Ident(n) => {
                let msg = format!("defer takes a call, not `{n}`");
                let hint = format!("to call it, write defer {n}(…)");
                self.err("R23.not_a_call", e.pos, msg, Some(hint));
            }
            ExprKind::FuncLit(_) => self.not_a_call(e.pos, "a function literal"),
            ExprKind::Call(..) => self.not_a_call(e.pos, "the call of a function literal"),
            _ => self.not_a_call(e.pos, &format!("`{}`", flat(self.expr_text(e)))),
        }
    }

    fn not_a_call(&mut self, at: Pos, what: &str) {
        let hint = "put the statements in a function and defer its call".to_string();
        let msg = format!("defer takes a call, not {what}");
        self.err("R23.not_a_call", at, msg, Some(hint));
    }

    /// `pub` inside a block: reported, then the statement behind it is read as without it.
    fn pub_stmt(&mut self) -> Option<Stmt> {
        while self.is_kw("pub") {
            let d = self.misplaced_pub(true);
            self.report(d);
            self.bump();
        }
        if matches!(self.peek(), Tok::Nl | Tok::Eof | Tok::Op("}")) {
            return None;
        }
        self.stmt()
    }

    fn if_stmt(&mut self) -> Option<Stmt> {
        let pos = self.pos();
        self.bump();
        let cond = self.head_expr();
        let short = self.is_op(":");
        let colon = self.pos().offset;
        let head = flat(self.text(pos.offset, self.last_end));
        let body = self.body("if", pos.offset)?;
        self.mark_statement(&body, pos.offset, false);
        let braces = || format!("put both bodies in braces: {head} {{ … }} else {{ … }}");
        if short && self.no_else_behind(braces(), Some(colon)).is_none() {
            return None;
        }
        let mut branches = vec![(cond, body)];
        let mut otherwise = None;
        loop {
            if *self.peek() == Tok::Nl && (*self.peek_n(1) == Tok::Kw("else") || self.elif_at(1)) {
                if *self.peek_n(1) == Tok::Kw("else") {
                    let p = self.tok(1).pos;
                    let hint = "} else {".to_string();
                    let d = Diag::new(
                        "R3.else_next_line",
                        p,
                        "this `else` is on a new line, but belongs after the `}` of the line before",
                    )
                    .hint(hint)
                    .fix(self.last_end, p.offset, " ");
                    self.report(d);
                }
                self.skip_nl();
            }
            let p = self.pos();
            if self.elif_at(0) {
                self.report_elif();
                self.bump();
                let c = self.head_expr();
                let b = self.body("else if", p.offset)?;
                branches.push((c, b));
                continue;
            }
            if !self.is_kw("else") {
                break;
            }
            self.bump();
            if self.is_kw("if") {
                self.bump();
                let c = self.head_expr();
                let b = self.body("else if", p.offset)?;
                branches.push((c, b));
            } else {
                otherwise = Some(self.body("else", p.offset)?);
                break;
            }
        }
        if let ([(_, body)], None) = (&branches[..], &otherwise) {
            self.mark_statement(body, pos.offset, false);
        } else {
            let bodies = branches.iter().map(|b| &b.1).chain(&otherwise);
            self.mark_else_chain(bodies, pos.offset);
        }
        Some(Stmt::If {
            branches,
            otherwise,
            pos,
        })
    }

    pub(super) fn elif_at(&self, n: usize) -> bool {
        self.word_at(n, &["elif", "elsif"])
    }

    /// At `elif`: reported, with the fix to `else if`.
    fn report_elif(&mut self) {
        let (p, end) = (self.pos(), self.tok(0).end);
        let word = self.text(p.offset, end);
        let d = Diag::new("R3.elif", p, format!("`{word}` does not exist"))
            .hint("use else if")
            .fix(p.offset, end, "else if");
        self.report(d);
    }

    /// `a..b` and `a..=b` behind `in`, from the dots on: one message with the `range` that gives
    /// the same numbers.
    fn dot_range(&mut self, vars: &[Param], from: &Expr) -> Expr {
        let dots = self.pos();
        self.bump();
        self.bump();
        let inclusive = self.is_op("=");
        if inclusive {
            self.bump();
        }
        let to = self.head_expr();
        let written = flat(self.text(from.pos.offset, self.last_end));
        let end = match (&to.kind, inclusive) {
            (ExprKind::Int(n, None), true) => (n + 1).to_string(),
            (_, true) if binds_like_plus(&to) => format!("{} + 1", self.expr_text(&to)),
            (_, true) => format!("({}) + 1", self.expr_text(&to)),
            _ => self.expr_text(&to).to_string(),
        };
        let range = match from.kind {
            ExprKind::Int(0, _) => format!("range({end})"),
            _ => format!("range({}, {end})", self.expr_text(from)),
        };
        let name = vars.first().map_or("i", |v| v.name.as_str());
        let msg = format!("`{written}` does not exist: `range` gives the numbers of a loop");
        let hint = (!matches!(to.kind, ExprKind::Missing))
            .then(|| format!("for int {name} in {}", flat(&range)));
        self.err("R11.dot_range", dots, msg, hint);
        self.missing(from.pos)
    }

    fn for_stmt(&mut self) -> Option<Stmt> {
        let pos = self.pos();
        self.bump();
        if self.is_op("(") {
            return self.c_for(pos);
        }
        let mut vars = Vec::new();
        let mut untyped = None;
        loop {
            self.drop_inner_pubs();
            let ty = if matches!(self.peek(), Tok::Ident(_))
                && matches!(self.peek_n(1), Tok::Kw("in") | Tok::Op(","))
            {
                untyped.get_or_insert(self.pos());
                TypeRef {
                    name: "?".into(),
                    pos: self.pos(),
                }
            } else {
                self.type_ref()
            };
            let (name, p) = self.name()?;
            vars.push(Param {
                ty,
                name,
                pos: p,
                mut_pos: None,
                default: None,
            });
            if vars.len() == 2 || !self.is_op(",") {
                break;
            }
            self.bump();
        }
        if !self.is_kw("in") {
            let p = self.pos();
            let msg = format!("expected `in`, found {}", describe(self.peek()));
            self.err(
                "S1.expected_in",
                p,
                msg,
                Some("for int i in range(n) { … }".into()),
            );
            return None;
        }
        self.bump();
        self.dots_end = true;
        let mut iter = self.head_expr();
        self.dots_end = false;
        if self.is_op(".") && *self.peek_n(1) == Tok::Op(".") {
            iter = self.dot_range(&vars, &iter);
        }
        if let Some(p) = untyped {
            let range = matches!(&iter.kind, ExprKind::Call(f, _)
                if matches!(&f.kind, ExprKind::Ident(n) if n == "range"));
            let list: Vec<String> = vars
                .iter()
                .map(|v| match v.ty.name.as_str() {
                    "?" if range => format!("int {}", v.name),
                    "?" => format!("T {}", v.name),
                    t => format!("{} {}", self.written(t), v.name),
                })
                .collect();
            let mut hint = format!("for {} in {}", list.join(", "), self.expr_text(&iter));
            if list.iter().any(|v| v.starts_with("T ")) {
                hint.push_str(", with the type of the values for T");
            }
            let untyped = vars.iter().find(|v| v.ty.name == "?");
            let name = untyped.map_or("", |v| v.name.as_str());
            let msg = format!("the loop variable `{name}` has no type");
            self.err("R2.loop_var_type", p, msg, Some(hint));
        }
        let body = self.body("for", pos.offset)?;
        self.mark_statement(&body, pos.offset, true);
        Some(Stmt::For {
            vars,
            iter,
            body,
            pos,
        })
    }

    /// `for (init; cond; step) { … }`: one R11 with the matching `range` form.
    fn c_for(&mut self, pos: Pos) -> Option<Stmt> {
        let open = self.i;
        let mut depth = 0usize;
        let mut closed = false;
        loop {
            match self.peek() {
                // an unclosed header ends before the next block or line
                Tok::Eof | Tok::Nl | Tok::Op("{" | "}") => break,
                Tok::Op("(") => depth += 1,
                Tok::Op(")") => {
                    depth -= 1;
                    if depth == 0 {
                        self.bump();
                        closed = true;
                        break;
                    }
                }
                _ => {}
            }
            self.bump();
        }
        let end = if closed { self.i - 1 } else { self.i };
        let inner: Vec<&Tok> = self.t[open + 1..end].iter().map(|t| &t.tok).collect();
        let msg = "`for (…)` is the loop of C: `for` goes through a range or a list";
        self.err("R11.c_for", pos, msg, Some(c_for_hint(&inner)));
        self.skip_block();
        None
    }

    fn expr_stmt(&mut self) -> Option<Stmt> {
        let e = self.expr();
        if let Tok::Op(op) = self.peek() {
            if ASSIGN_OPS.contains(op) {
                let op = *op;
                let pos = self.pos();
                self.bump();
                let value = self.expr();
                return self.assignment(e, op, value, pos);
            }
        }
        match &e.kind {
            ExprKind::Call(f, _)
                if matches!(f.kind, ExprKind::FuncLit(_))
                    && self.deferred == Some(e.pos.offset) =>
            {
                self.deferred_value(&e);
                None
            }
            ExprKind::Call(..) => Some(Stmt::Call(e)),
            ExprKind::FuncLit(l) if l.alt.is_some() => Some(Stmt::Call(e)),
            ExprKind::Try(x, _) if matches!(x.kind, ExprKind::Call(..)) => Some(Stmt::Call(e)),
            ExprKind::Missing => None,
            _ if self.deferred == Some(e.pos.offset) => {
                self.deferred_value(&e);
                None
            }
            kind => {
                let text = self.expr_text(&e);
                let hint = match kind {
                    ExprKind::Ident(n) => format!("to call it, write {n}(…)"),
                    ExprKind::Binary("==", a, b, _) => {
                        format!(
                            "to assign, write {} = {}",
                            self.expr_text(a),
                            self.expr_text(b)
                        )
                    }
                    _ => "use the value: assign it, pass it to a function, or return it".into(),
                };
                let msg = format!("`{text}` does nothing as a statement");
                self.err("S4.no_effect", e.pos, msg, Some(hint));
                None
            }
        }
    }

    /// `place op value`, both read already.
    fn assignment(&mut self, place: Expr, op: &'static str, value: Expr, pos: Pos) -> Option<Stmt> {
        if matches!(place.kind, ExprKind::Missing) {
            return None; // already reported
        }
        if !is_place(&place) {
            let msg = format!(
                "cannot assign to `{}`: it is not a variable, field or element",
                flat(self.expr_text(&place))
            );
            self.err("S1.assign_target", place.pos, msg, None);
            return None;
        }
        Some(Stmt::Assign {
            place,
            op,
            value,
            pos,
        })
    }

    // ---- expressions ----

    fn expr(&mut self) -> Expr {
        self.expr_level += 1;
        if self.expr_level == 1 {
            self.ops = 0;
        }
        let e = self.binary(1);
        self.expr_level -= 1;
        e
    }

    fn binary(&mut self, min: u8) -> Expr {
        let p = self.pos();
        if !self.enter() {
            self.leave();
            self.skip_operand();
            return self.missing(p);
        }
        let first = self.unary();
        let e = self.operators(first, min);
        self.leave();
        e
    }

    /// The operators of at least the level `min` behind `lhs`, with their right sides.
    fn operators(&mut self, mut lhs: Expr, min: u8) -> Expr {
        while let Tok::Op(o) = self.peek() {
            let (op, lvl) = match level(o) {
                Some(l) if l >= min => (*o, l),
                _ => break,
            };
            let opos = self.pos();
            // a long chain is a deep tree for every later pass: bounded like nesting
            self.ops += 1;
            if self.ops > MAX_OPS {
                if self.ops == MAX_OPS + 1 {
                    let msg = format!("this expression has more than {MAX_OPS} operators");
                    let hint = "split it into several variables".to_string();
                    self.err("S1.too_many_ops", opos, msg, Some(hint));
                }
                self.skip_operand();
                break;
            }
            self.bump();
            let rhs = self.binary(if op == "??" { lvl } else { lvl + 1 });
            if let Some(method) = wrap_method(op) {
                self.wrap_operator(op, method, &lhs, &rhs, opos);
            }
            if lvl == 4 && is_binary(&lhs, COMPARISONS) {
                lhs = self.chain(lhs, op, rhs, opos);
                continue;
            }
            if op == "||" && (is_binary(&lhs, &["&&"]) || is_binary(&rhs, &["&&"])) {
                let wrap = |e: &Expr| {
                    if is_binary(e, &["&&"]) {
                        format!("({})", self.expr_text(e))
                    } else {
                        self.expr_text(e).to_string()
                    }
                };
                let hint = format!("add parentheses: {} || {}", wrap(&lhs), wrap(&rhs));
                let msg = "`&&` and `||` are mixed without parentheses";
                self.err("S3.mixed_and_or", opos, msg, Some(hint));
            }
            let pos = lhs.pos;
            let end = rhs.end;
            lhs = Expr {
                kind: ExprKind::Binary(op, Box::new(lhs), Box::new(rhs), opos),
                pos,
                end,
            };
        }
        lhs
    }

    /// `a +% b` (L7): the method form is the hint and the fix.
    fn wrap_operator(&mut self, op: &str, method: &str, lhs: &Expr, rhs: &Expr, opos: Pos) {
        let recv = self.expr_text(lhs);
        let recv = match lhs.kind {
            ExprKind::Ident(_)
            | ExprKind::SelfRef
            | ExprKind::Call(..)
            | ExprKind::Field(..)
            | ExprKind::Index(..)
            | ExprKind::Paren(_) => recv.to_string(),
            _ => format!("({recv})"),
        };
        let text = format!("{recv}.{method}({})", self.expr_text(rhs));
        let mut d = Diag::new("L7.wrap_operator", opos, format!("`{op}` does not exist"));
        d.hint = Some(text.clone());
        self.report(d.fix(lhs.pos.offset, rhs.end, text));
    }

    fn unary(&mut self) -> Expr {
        if self.is_kw("try") {
            return self.try_expr();
        }
        let p = self.pos();
        let op = match self.peek() {
            Tok::Op(o @ ("-" | "!" | "~" | "++" | "--")) => *o,
            Tok::Op(o @ ("&" | "*")) if self.pointer_prefix(o) => return self.pointer_expr(o),
            _ => return self.postfix(),
        };
        self.bump();
        if !self.enter() {
            self.leave();
            self.skip_operand();
            return self.missing(p);
        }
        let e = self.unary();
        self.leave();
        let end = e.end;
        if op == "++" || op == "--" {
            self.inc_dec(op, p, &e);
            return Expr {
                kind: ExprKind::Missing,
                pos: p,
                end,
            };
        }
        Expr {
            kind: ExprKind::Unary(op, Box::new(e)),
            pos: p,
            end,
        }
    }

    /// Is the `&` or `*` here C's address or dereference? A line that starts with an operator
    /// is a broken continuation unless it assigns through `*name`.
    fn pointer_prefix(&self, op: &str) -> bool {
        let before = self.i.checked_sub(1).map(|j| &self.t[j].tok);
        let line_start = matches!(before, Some(Tok::Nl | Tok::Op("{")));
        let mut k = 1;
        if op == "&" {
            let operand = matches!(self.peek_n(k), Tok::Ident(_) | Tok::Kw("mut" | "self"));
            return operand && !line_start;
        }
        while *self.peek_n(k) == Tok::Op("*") {
            k += 1;
        }
        if !matches!(self.peek_n(k), Tok::Ident(_) | Tok::Kw("self")) {
            return false;
        }
        if line_start {
            return matches!(self.peek_n(k + 1), Tok::Op(o) if ASSIGN_OPS.contains(o));
        }
        // the second `*` of `x ** y` is no dereference
        let glued = |t: &Token| t.tok == Tok::Op("*") && t.end == self.pos().offset;
        !self.i.checked_sub(1).is_some_and(|j| glued(&self.t[j]))
    }

    /// `&x`, `&mut x`, `*p` (R17): one message; the operand stands in for the whole.
    fn pointer_expr(&mut self, op: &str) -> Expr {
        let at = self.pos();
        self.bump();
        while op == "*" && self.is_op("*") {
            self.bump();
        }
        if self.is_kw("mut") {
            self.bump();
        }
        let e = self.postfix();
        if let (true, ExprKind::Ident(name)) = (op == "*", &e.kind) {
            if let Some(&declared) = self.pointers.get(name) {
                self.silenced.insert(declared, name.clone());
                return e;
            }
        }
        let text = self.expr_text(&e);
        let hint = if op == "*" {
            format!("write {text}")
        } else {
            format!("mut {text} if the function changes it, else {text}")
        };
        let msg = format!("`{op}{text}` works with a pointer, and pointers do not exist");
        self.report(Diag::new("R17.pointer", at, msg).hint(hint));
        e
    }

    /// `x++`, `++x` (L7).
    fn inc_dec(&mut self, op: &'static str, p: Pos, e: &Expr) {
        let text = self.expr_text(e);
        let hint = if is_place(e) {
            Some(format!("use {text} {}= 1", &op[..1]))
        } else if op == "--" {
            Some(format!("write -(-{text})"))
        } else {
            None
        };
        let mut d = Diag::new("L7.incdec", p, format!("`{op}` does not exist"));
        d.hint = hint;
        let (from, to) = (p.offset.min(e.pos.offset), self.last_end.max(e.end));
        if is_place(e) && self.alone(from) {
            d = d.fix(from, to, format!("{text} {}= 1", &op[..1]));
        }
        self.report(d);
    }

    /// The last consumed tokens, from byte `from`, are a whole statement: the line starts there
    /// and ends right after them.
    fn alone(&self, from: u32) -> bool {
        let first = (0..self.i).rev().find(|&j| self.t[j].pos.offset == from);
        let starts = match first {
            Some(0) => true,
            Some(j) => matches!(self.t[j - 1].tok, Tok::Nl | Tok::Op("{")),
            None => false,
        };
        starts && matches!(self.peek(), Tok::Nl | Tok::Eof | Tok::Op("}") | Tok::Semi)
    }

    fn postfix(&mut self) -> Expr {
        let e = self.primary();
        self.postfix_of(e)
    }

    /// The calls, indices and fields behind `e`.
    fn postfix_of(&mut self, mut e: Expr) -> Expr {
        let start = e.pos;
        loop {
            let open = self.pos();
            let kind = match self.peek() {
                Tok::Op("(") => {
                    self.mark(open, Mark::List);
                    self.bump();
                    let mut args = Vec::new();
                    while !self.is_op(")") {
                        args.push(self.arg());
                        if !self.is_op(",") {
                            break;
                        }
                        self.bump(); // a trailing comma is allowed
                    }
                    let closed = self.close(open, ")");
                    // the call ends at its `)`: a block after it is no part of it (R26)
                    let end = self.last_end;
                    if closed {
                        self.block_arg(&mut args);
                    }
                    e = Expr {
                        kind: ExprKind::Call(Box::new(e), args),
                        pos: start,
                        end,
                    };
                    continue;
                }
                Tok::Op("[")
                    if matches!(e.kind, ExprKind::Ident(_) | ExprKind::Field(..))
                        && self.empty_type_args()
                        && *self.peek_n(2) == Tok::Op("(") =>
                {
                    let hint = format!("write {}(…)", self.expr_text(&e));
                    self.bump();
                    self.bump();
                    let msg = extra_type_args("[]");
                    let d = Diag::new("R27.type_arg_inferred", open, msg).hint(hint);
                    self.report(d.fix(open.offset, self.last_end, ""));
                    continue;
                }
                Tok::Op("[")
                    if self.targs_end(0).is_some()
                        && match &e.kind {
                            ExprKind::Ident(n) if n.contains('.') && !self.loaded => {
                                !self.index_like(0)
                            }
                            ExprKind::Ident(n) => self.generics.contains(n),
                            _ => false,
                        } =>
                {
                    self.bump();
                    let mut targs = Vec::new();
                    while !self.is_op("]") {
                        targs.push(self.type_ref());
                        if !self.is_op(",") {
                            break;
                        }
                        self.bump();
                    }
                    self.close(open, "]");
                    ExprKind::TypeApp(Box::new(e), targs)
                }
                Tok::Op("[") => {
                    self.bump();
                    let header = std::mem::replace(&mut self.header, false);
                    let idx = self.expr();
                    self.header = header;
                    self.close(open, "]");
                    ExprKind::Index(Box::new(e), Box::new(idx), open)
                }
                Tok::Op(".") if self.dots_end && self.header && *self.peek_n(1) == Tok::Op(".") => {
                    return e;
                }
                Tok::Op(".") => {
                    self.bump();
                    let Some((name, _)) = self.name() else {
                        return e;
                    };
                    match &e.kind {
                        // a name of a module is one name, so it is read like any other
                        ExprKind::Ident(m) if self.own_modules.contains(m) => {
                            ExprKind::Ident(format!("{m}.{name}"))
                        }
                        _ => ExprKind::Field(Box::new(e), name),
                    }
                }
                Tok::Op(o @ ("++" | "--")) => {
                    self.bump();
                    self.inc_dec(o, open, &e);
                    return Expr {
                        kind: ExprKind::Missing,
                        pos: start,
                        end: self.last_end,
                    };
                }
                _ => return e,
            };
            e = Expr {
                kind,
                pos: start,
                end: self.last_end,
            };
        }
    }

    fn primary(&mut self) -> Expr {
        let p = self.pos();
        if self.short_lit_in_value() {
            return self.short_lit();
        }
        if let Some(name_only) = self.lit_ahead() {
            return self.func_lit(name_only);
        }
        let kind = match self.peek() {
            Tok::Int(v, unit) => ExprKind::Int(*v, *unit),
            Tok::Float(s) => ExprKind::Float(s.clone()),
            Tok::Rune(c) => ExprKind::Rune(*c),
            Tok::Op("[") => return self.list_lit(),
            Tok::Op("{") if !self.header => return self.map_lit(),
            Tok::Kw("true") => ExprKind::Bool(true),
            Tok::Kw("false") => ExprKind::Bool(false),
            Tok::Ident(_) if *self.peek_n(1) == Tok::Op("{") && self.literal_here(1) => {
                return self.struct_lit();
            }
            // `geo.Point{…}`
            Tok::Ident(m)
                if self.is_file(m)
                    && self.qualified_at(0)
                    && *self.peek_n(3) == Tok::Op("{")
                    // `while p.Ready {}`: only a `use` line makes that a literal
                    && !(self.header && self.missing.contains(m) && *self.peek_n(4) == Tok::Op("}"))
                    && self.literal_here(3) =>
            {
                return self.struct_lit();
            }
            Tok::Kw("self") => ExprKind::SelfRef,
            Tok::Kw("if") => return self.if_expr(),
            Tok::Ident(n) => ExprKind::Ident(n.clone()),
            Tok::Kw(k) if self.reserved.contains(k) => ExprKind::Ident(k.to_string()),
            Tok::Kw("none") => ExprKind::NoneVal,
            Tok::Kw("some" | "err" | "ok") => return self.form_value(),
            Tok::Kw("switch") => return self.switch_value(),
            Tok::Str(parts) => {
                self.bump();
                let segs = self.string_parts(parts);
                return Expr {
                    kind: ExprKind::Str(segs),
                    pos: p,
                    end: self.last_end,
                };
            }
            Tok::Op("(") => {
                self.bump();
                let header = std::mem::replace(&mut self.header, false);
                let inner = self.expr();
                self.header = header;
                self.close(p, ")");
                return Expr {
                    kind: ExprKind::Paren(Box::new(inner)),
                    pos: p,
                    end: self.last_end,
                };
            }
            other => {
                let msg = format!("expected an expression, found {}", describe(other));
                let line_start = self.i > 0 && self.t[self.i - 1].tok == Tok::Nl;
                let hint = match other {
                    Tok::Op(o) if line_start && (level(o).is_some() || ASSIGN_OPS.contains(o)) => {
                        Some("a line that starts with an operator does not continue the line above; put the operator at the end of that line".into())
                    }
                    Tok::Op("{") if self.header && *self.peek_n(2) == Tok::Op(":") => {
                        Some("a map here needs parentheses: ({…})".into())
                    }
                    Tok::Kw("mut") => Some("mut goes only in front of an argument or a parameter; a variable can change without it".into()),
                    _ => None,
                };
                self.err("S1.expected_expr", p, msg, hint);
                return self.missing(p);
            }
        };
        self.bump();
        Expr {
            kind,
            pos: p,
            end: self.last_end,
        }
    }

    /// Reads the value of a `{…}`: it knows the names the code around it knows.
    fn for_value(&self, toks: &'a [Token]) -> Parser<'a> {
        let mut sub = Parser::new(self.src, toks, Vec::new());
        sub.depth = self.depth;
        sub.reserved = self.reserved.clone();
        sub.generics = self.generics.clone();
        sub.loaded = self.loaded;
        sub.types = self.types.clone();
        sub.consts = self.consts.clone();
        sub.modules = self.modules.clone();
        sub.own_modules = self.own_modules.clone();
        sub.missing = self.missing.clone();
        sub.io_names = self.io_names.clone();
        sub.c_names = self.c_names.clone();
        sub
    }

    fn string_parts(&mut self, parts: &[StrPart]) -> Vec<StrSeg> {
        let mut segs = Vec::new();
        for part in parts {
            match part {
                StrPart::Lit(s) => segs.push(StrSeg::Lit(s.clone())),
                StrPart::Expr(toks) | StrPart::Fmt(toks, _) => {
                    let mut sub = self.for_value(toks);
                    let e = match part {
                        StrPart::Fmt(..) if sub.short_if_as_format() => sub.missing(sub.pos()),
                        _ => sub.expr(),
                    };
                    if *sub.peek() != Tok::Eof {
                        let p = sub.pos();
                        let msg = format!(
                            "the `{{…}}` of a string holds one value, but {} follows it",
                            describe(sub.peek())
                        );
                        sub.err("S1.interp_extra", p, msg, None);
                    }
                    self.unfilled.extend(sub.unfilled);
                    let missing = sub.missing_types.into_inner();
                    self.missing_types.borrow_mut().extend(missing);
                    for d in sub.out {
                        self.report(d);
                    }
                    segs.push(match part {
                        StrPart::Fmt(_, f) => StrSeg::Fmt(e, f.clone()),
                        _ => StrSeg::Expr(e),
                    });
                }
            }
        }
        segs
    }
}

/// Part 2a: struct, enum, struct literals, `mut` arguments, `if` as a value, switch.
impl<'a> Parser<'a> {
    /// The expression in the header of `if`/`while`/`for`/`switch`.
    fn head_expr(&mut self) -> Expr {
        let saved = std::mem::replace(&mut self.header, true);
        let e = self.expr();
        self.header = saved;
        let mut whole = &e;
        while let ExprKind::Paren(inner) = &whole.kind {
            self.mark(whole.pos, Mark::Parens);
            whole = inner;
        }
        e
    }

    /// `= value` behind a parameter makes it an option (R25).
    fn param_default(&mut self) -> Option<Box<Expr>> {
        if !self.is_op("=") {
            return None;
        }
        self.bump();
        let saved = std::mem::replace(&mut self.header, false);
        let e = self.expr();
        self.header = saved;
        Some(Box::new(e))
    }

    /// An argument: `mut place`, `name: value` or an expression; never inside a header.
    fn arg(&mut self) -> Expr {
        let saved = std::mem::replace(&mut self.header, false);
        let e = if let (Tok::Ident(n), Tok::Op(":")) = (self.peek().clone(), self.peek_n(1).clone())
        {
            let p = self.pos();
            self.bump();
            self.bump();
            let inner = self.arg();
            let end = inner.end;
            Expr {
                kind: ExprKind::Named(n.to_string(), Box::new(inner)),
                pos: p,
                end,
            }
        } else if self.is_kw("mut") && !self.short_lit_ahead() {
            let p = self.pos();
            self.bump();
            let inner = self.expr();
            let end = inner.end;
            Expr {
                kind: ExprKind::Mut(Box::new(inner)),
                pos: p,
                end,
            }
        } else {
            self.expr()
        };
        self.header = saved;
        e
    }

    /// Skips to the `}` that closes the block we are in, and past it.
    fn skip_rest_of_block(&mut self) {
        let mut depth = 0usize;
        loop {
            match self.peek() {
                Tok::Eof => return,
                Tok::Op("{") => depth += 1,
                Tok::Op("}") if depth == 0 => {
                    self.bump();
                    return;
                }
                Tok::Op("}") => depth -= 1,
                _ => {}
            }
            self.bump();
        }
    }

    fn bail<T>(&mut self) -> Option<T> {
        self.skip_rest_of_block();
        None
    }

    fn struct_decl(&mut self) -> Option<StructDecl> {
        self.bump(); // struct
        let (name, pos) = self.name()?;
        let tparams = self.tparams(&name);
        let open = self.pos();
        if !self.expect_op("{") {
            return None;
        }
        self.mark(open, Mark::Block);
        let mut fields = Vec::new();
        let one_per_line = |p: &mut Self, before: String| {
            let at = p.pos();
            let hint = "put each field on its own line".to_string();
            let msg = format!(
                "{} follows {before} on the same line, but each field needs its own line",
                describe(p.peek())
            );
            p.err("R3.fields_one_per_line", at, msg, Some(hint));
            p.bail::<StructDecl>()
        };
        let around = inner_method::Around {
            word: "struct",
            name: &name,
            tparams: &tparams,
            open,
        };
        let methods = self.inner_methods(&around);
        if self.unclosed_around(&around, &methods) {
            return None;
        }
        self.report_inner(&around, &methods);
        if !self.past_inner(&methods) && !matches!(self.peek(), Tok::Nl) && !self.is_op("}") {
            return one_per_line(self, format!("the `{{` of `{name}`"));
        }
        self.skip_nl();
        while !self.is_op("}") && *self.peek() != Tok::Eof {
            if self.past_inner(&methods) {
                continue;
            }
            if self.drop_inner_pubs() {
                self.skip_nl();
                continue;
            }
            let ty = self.type_ref();
            let Some((fname, fpos)) = self.name() else {
                return self.bail();
            };
            let (ty, default) = if self.c_array_ahead() {
                let Some(list) = self.c_array(ty, &fname, ArrayPlace::Field(name.clone())) else {
                    return self.bail();
                };
                list
            } else if self.is_op("=") {
                self.bump();
                (ty, Some(self.expr()))
            } else {
                (ty, None)
            };
            fields.push(Field {
                ty,
                name: fname,
                pos: fpos,
                default,
            });
            self.semicolon_behind_member();
            if !matches!(self.peek(), Tok::Nl) && !self.is_op("}") {
                let field = fields.last().map_or("", |f| f.name.as_str());
                let before = format!("the field `{field}`");
                return one_per_line(self, before);
            }
            self.skip_nl();
        }
        self.expect_op("}");
        Some(StructDecl {
            name,
            pos,
            fields,
            tparams,
            display: None,
            inst: Inst::default(),
        })
    }

    fn enum_decl(&mut self) -> Option<EnumDecl> {
        self.bump(); // enum
        let (name, pos) = self.name()?;
        let tparams = self.tparams(&name);
        let open = self.pos();
        self.mark(open, Mark::Variants);
        if !self.expect_op("{") {
            return None;
        }
        let around = inner_method::Around {
            word: "enum",
            name: &name,
            tparams: &tparams,
            open,
        };
        let methods = self.inner_methods(&around);
        if self.unclosed_around(&around, &methods) {
            return None;
        }
        self.report_inner(&around, &methods);
        self.skip_nl();
        let mut variants = Vec::new();
        while !self.is_op("}") && *self.peek() != Tok::Eof {
            if self.past_inner(&methods) {
                continue;
            }
            if self.drop_inner_pubs() {
                self.skip_nl();
                continue;
            }
            let Some((vname, vpos)) = self.name() else {
                return self.bail();
            };
            let mut fields = Vec::new();
            if self.is_op("(") {
                let open = self.pos();
                self.bump();
                while !self.is_op(")") {
                    if self.drop_inner_pubs() {
                        continue;
                    }
                    let ty = self.type_ref();
                    let Some((n, p)) = self.name() else {
                        return self.bail();
                    };
                    self.no_default(
                        &format!("the variant `{vname}`"),
                        "remove the default; a struct with field defaults can be the value of a variant",
                    );
                    fields.push(Param {
                        ty,
                        name: n,
                        pos: p,
                        mut_pos: None,
                        default: None,
                    });
                    if !self.is_op(",") {
                        break;
                    }
                    self.bump();
                }
                if !self.close(open, ")") {
                    return self.bail();
                }
            }
            variants.push(Variant {
                name: vname,
                pos: vpos,
                fields,
            });
            self.semicolon_behind_member();
            if self.is_op(",") {
                self.bump();
            } else if !matches!(self.peek(), Tok::Nl) && !self.is_op("}") {
                self.expect_op(",");
                return self.bail();
            }
            self.skip_nl();
        }
        self.expect_op("}");
        Some(EnumDecl {
            name,
            pos,
            variants,
            tparams,
            display: None,
            inst: Inst::default(),
        })
    }

    /// May the `{` at `open` start a struct literal here? Outside headers it does; inside one
    /// only when it clearly is one (`T{name: …` or `T{}`), and then it is reported (R3).
    fn literal_here(&self, open: usize) -> bool {
        !self.header
            || *self.peek_n(open + 1) == Tok::Op("}")
            || (matches!(self.peek_n(open + 1), Tok::Ident(_))
                && match self.peek_n(open + 2) {
                    Tok::Op(":" | ",") => true,
                    Tok::Op("}") => *self.peek_n(open + 3) == Tok::Op("{"),
                    _ => false,
                })
    }

    fn struct_lit(&mut self) -> Expr {
        let p = self.pos();
        let mut name = match self.peek() {
            Tok::Ident(n) => n.clone(),
            _ => String::new(),
        };
        self.bump(); // name
        if self.is_op(".") {
            self.bump();
            if let Tok::Ident(n) = self.peek() {
                name = match self.missing.contains(&name) {
                    true => self.type_key(&name, n),
                    false => format!("{name}.{n}"),
                };
            }
            self.bump();
        }
        let open = self.pos();
        self.mark(open, Mark::List);
        self.bump(); // {
        let in_header = std::mem::replace(&mut self.header, false);
        self.skip_nl();
        let mut inits = Vec::new();
        while !self.is_op("}") && *self.peek() != Tok::Eof {
            let Some((f, fp)) = self.name() else { break };
            let Some(value) = self.field_value(&f, fp) else {
                break;
            };
            inits.push(FieldInit {
                name: f,
                pos: fp,
                value,
            });
            self.skip_nl();
            if !self.is_op(",") {
                break;
            }
            self.bump();
            self.skip_nl();
        }
        self.skip_nl();
        if !self.is_op("}") {
            let found = describe(self.peek());
            self.err(
                "S1.struct_lit_unclosed",
                open,
                format!(
                    "expected `}}` to close `{}{{`, found {found}",
                    self.written(&name)
                ),
                None,
            );
        } else {
            self.bump();
        }
        self.header = in_header;
        let e = Expr {
            kind: ExprKind::StructLit(name, inits),
            pos: p,
            end: self.last_end,
        };
        if in_header {
            let (a, b) = (e.pos.offset as usize, e.end as usize);
            let start = self.src[..a].rfind('\n').map_or(0, |i| i + 1);
            let end = self.src[b..].find('\n').map_or(self.src.len(), |i| b + i);
            let hint = format!(
                "{}({}){}",
                self.src[start..a].trim_start(),
                &self.src[a..b],
                &self.src[b..end]
            );
            let name = self.src[a..b].split('{').next().unwrap_or_default();
            let msg =
                format!("`{name}{{…}}` needs parentheses here: its `{{` would start the block");
            let d = Diag::new("S1.struct_lit_header", p, msg).hint(hint).fix(
                a as u32,
                b as u32,
                format!("({})", &self.src[a..b]),
            );
            self.report(d);
        }
        e
    }

    /// `if c { … } else if … else { … }` in an expression (R15).
    fn if_expr(&mut self) -> Expr {
        let p = self.pos();
        self.bump(); // if
        let mut branches = Vec::new();
        loop {
            let c = self.head_expr();
            let Some(b) = self.value_block() else {
                return self.missing(p);
            };
            branches.push((c, b));
            if *self.peek() == Tok::Nl && self.elif_at(1) {
                self.skip_nl();
            }
            if self.elif_at(0) {
                self.report_elif();
                self.bump();
                continue;
            }
            if *self.peek() == Tok::Nl && *self.peek_n(1) == Tok::Kw("else") {
                let at = self.tok(1).pos;
                let braces = self.text(self.last_end - 1, self.last_end) == "}";
                let (before, hint) = match braces {
                    true => ("after the `}` of the line before", "} else {"),
                    false => ("behind the value of the line before", "if …: … else: …"),
                };
                let msg = format!("this `else` is on a new line, but belongs {before}");
                let d = Diag::new("R3.else_next_line", at, msg).hint(hint).fix(
                    self.last_end,
                    at.offset,
                    " ",
                );
                self.report(d);
                self.skip_nl();
            }
            if !self.is_kw("else") {
                let text = self.text(p.offset, self.last_end);
                let hint = match self.is_short(&branches) {
                    true => format!("{text} else: …"),
                    false => format!("{text} else {{ … }}"),
                };
                let msg = "this `if` is used as a value, but has none when its condition is false";
                self.err("R15.if_needs_else", p, msg, Some(hint));
                return self.missing(p);
            }
            self.bump();
            if self.is_kw("if") {
                self.bump();
                continue;
            }
            if self.is_short(&branches) && !self.is_op(":") && !self.is_op("{") {
                self.else_without_colon();
                return self.missing(p);
            }
            let Some(last) = self.value_block() else {
                return self.missing(p);
            };
            self.mark_branches(&branches, &last, p.offset);
            return Expr {
                kind: ExprKind::IfExpr(branches, Box::new(last)),
                pos: p,
                end: self.last_end,
            };
        }
    }

    /// A branch of `if` as a value: statements, and an expression as the last line.
    fn value_block(&mut self) -> Option<ValueBlock> {
        let pos = self.pos();
        if self.is_op(":") {
            return self.short_branch();
        }
        if !self.is_op("{") {
            let msg = format!(
                "expected `{{` to start a branch, found {}",
                describe(self.peek())
            );
            let hint = "put the value of each branch in braces: if … { … } else { … }";
            self.err("R3.branch_expected_brace", pos, msg, Some(hint.into()));
            return None;
        }
        if !self.enter() {
            self.skip_block();
            self.leave();
            return None;
        }
        self.bump(); // {
        let header = std::mem::replace(&mut self.header, false);
        let read = self.value_lines("branch of if", pos);
        self.header = header;
        if self.is_op("}") {
            self.bump();
        } else {
            self.expect_op("}");
            self.skip_rest_of_block();
        }
        self.leave();
        let (stmts, value) = read?;
        Some(ValueBlock { stmts, value, pos })
    }

    /// Statements and the value on the last line, up to the `}` or the next `case`. No value if
    /// the last statement leaves.
    fn value_lines(&mut self, what: &str, start: Pos) -> Option<(Vec<Stmt>, Option<Expr>)> {
        self.skip_nl();
        let mut stmts = Vec::new();
        loop {
            if matches!(
                self.peek(),
                Tok::Op("}") | Tok::Kw("case" | "default") | Tok::Eof
            ) {
                if matches!(
                    stmts.last(),
                    Some(Stmt::Return(..) | Stmt::Break(_) | Stmt::Continue(_))
                ) {
                    return Some((stmts, None));
                }
                let msg = format!("this {what} gives no value");
                let part = what.split(' ').next().unwrap_or(what);
                let hint = format!("end the {part} with the value on a line of its own");
                self.err("R15.branch_no_value", start, msg, Some(hint));
                return None;
            }
            if self.last_line() && (self.short_lit_ahead() || !self.statement_line()) {
                let v = self.expr();
                self.skip_nl();
                return Some((stmts, Some(v)));
            }
            let before = self.i;
            if let Some(s) = self.unit(|p| p.stmt()) {
                stmts.push(s);
            }
            if self.i == before {
                self.bump();
            }
        }
    }

    /// Is the line at the cursor the last one before the `}` of its block?
    fn last_line(&self) -> bool {
        let mut depth = 0usize;
        let mut k = 0;
        loop {
            match self.peek_n(k) {
                Tok::Eof => return true,
                Tok::Op("(" | "[" | "{") => depth += 1,
                Tok::Op(")" | "]") => depth = depth.saturating_sub(1),
                Tok::Op("}") if depth == 0 => return true,
                Tok::Op("}") => depth -= 1,
                Tok::Nl if depth == 0 => {
                    while *self.peek_n(k) == Tok::Nl {
                        k += 1;
                    }
                    return matches!(self.peek_n(k), Tok::Op("}") | Tok::Kw("case" | "default"));
                }
                _ => {}
            }
            k += 1;
        }
    }

    /// Does the line at the cursor hold a statement rather than a value?
    fn statement_line(&self) -> bool {
        match self.peek() {
            Tok::Kw(
                "return" | "break" | "continue" | "while" | "for" | "const" | "else" | "defer",
            ) => return true,
            Tok::Kw("if" | "switch") => return false,
            Tok::Ident(w) if w == "_" && *self.peek_n(1) == Tok::Op("=") => return true,
            Tok::Ident(_) | Tok::Kw("void") if self.name_at(1) => return true,
            _ => {}
        }
        let mut depth = 0usize;
        let mut k = 0;
        loop {
            match self.peek_n(k) {
                Tok::Eof | Tok::Nl if depth == 0 => return false,
                Tok::Eof => return false,
                Tok::Op("(" | "[" | "{") => depth += 1,
                Tok::Op(")" | "]" | "}") if depth == 0 => return false,
                Tok::Op(")" | "]" | "}") => depth -= 1,
                Tok::Op(o) if depth == 0 && ASSIGN_OPS.contains(o) => return true,
                _ => {}
            }
            k += 1;
        }
    }

    fn switch_stmt(&mut self) -> Option<Stmt> {
        let pos = self.pos();
        let (subject, (cases, default)) = self.switch_parts(Self::case_body)?;
        Some(Stmt::Switch {
            subject,
            cases,
            default,
            pos,
        })
    }

    /// `switch x { … }`; `body` reads what stands behind `case …:`.
    fn switch_parts<B>(&mut self, body: CaseBody<'a, B>) -> Option<SwitchParts<B>> {
        let pos = self.pos();
        self.bump(); // switch
        let subject = self.head_expr();
        if !self.is_op("{") {
            let msg = format!(
                "expected `{{` to start the body of `switch`, found {}",
                describe(self.peek())
            );
            let head = self.text(pos.offset, self.last_end);
            let head = head.split('\n').next().filter(|l| l.len() == head.len());
            let hint = format!(
                "put the cases in braces: {} {{ … }}",
                head.unwrap_or("switch …")
            );
            self.err("R3.switch_expected_brace", self.pos(), msg, Some(hint));
            return None;
        }
        let open = self.pos();
        if !self.enter() {
            self.skip_block();
            self.leave();
            return None;
        }
        self.bump(); // {
        let read = self.switch_cases(open, body);
        self.leave();
        Some((subject, read?))
    }

    fn switch_cases<B>(&mut self, open: Pos, body: CaseBody<'a, B>) -> Option<Cases<B>> {
        if !matches!(self.peek(), Tok::Nl) && !self.is_op("}") {
            let at = self.pos();
            let msg = format!(
                "{} is on the line of `switch`, but its cases start on the next line",
                describe(self.peek())
            );
            let hint = "break the line after the `{`";
            self.err("R3.case_next_line", at, msg, Some(hint.into()));
            return self.bail();
        }
        self.mark(open, Mark::Block);
        self.skip_nl();
        let mut cases = Vec::new();
        let mut default: Option<(B, Pos)> = None;
        loop {
            if self.drop_inner_pubs() {
                self.skip_nl();
                continue;
            }
            match self.peek() {
                Tok::Op("}") => {
                    self.bump();
                    break;
                }
                Tok::Eof => {
                    self.never_closed(open);
                    break;
                }
                Tok::Kw("case") => {
                    let cpos = self.pos();
                    self.bump();
                    if let Some((_, dpos)) = &default {
                        let msg = format!(
                            "this case comes after the default at {}:{}, which must be the last branch",
                            dpos.line, dpos.col
                        );
                        let hint = "move default to the end of the switch";
                        self.err("R10.default_not_last", cpos, msg, Some(hint.into()));
                        return self.bail();
                    }
                    let mut pats = Vec::new();
                    loop {
                        let Some(pat) = self.pattern() else {
                            return self.bail();
                        };
                        pats.push(pat);
                        if !self.is_op(",") {
                            break;
                        }
                        self.bump();
                    }
                    if !self.is_op(":") {
                        self.expect_op(":");
                        return self.bail();
                    }
                    let Some(body) = body(self, "case") else {
                        return self.bail();
                    };
                    cases.push(Case {
                        pats,
                        body,
                        pos: cpos,
                    });
                }
                Tok::Kw("default") => {
                    let dpos = self.pos();
                    self.bump();
                    if default.is_some() {
                        let hint = "remove one of them".to_string();
                        let msg = "switch has two defaults";
                        self.err("R10.two_defaults", dpos, msg, Some(hint));
                        return self.bail();
                    }
                    if !self.is_op(":") {
                        self.expect_op(":");
                        return self.bail();
                    }
                    let Some(body) = body(self, "default") else {
                        return self.bail();
                    };
                    default = Some((body, dpos));
                }
                other => {
                    let msg = format!("expected `case` or `default`, found {}", describe(other));
                    let at = self.pos();
                    self.err("S1.expected_case", at, msg, None);
                    return self.bail();
                }
            }
        }
        Some((cases, default))
    }

    /// The statements after `case …:` up to the next `case`, `default` or `}`; or the one on its
    /// line.
    fn case_body(&mut self, word: &str) -> Option<Block> {
        self.second_colon(&format!("`{word}`"));
        let colon = self.pos();
        self.bump(); // :
        let pos = self.pos();
        if !matches!(self.peek(), Tok::Nl) {
            let body = self.case_line(word, colon)?;
            self.mark_case_body(colon, &body);
            return Some(body);
        }
        self.skip_nl();
        let mut stmts = Vec::new();
        while !matches!(
            self.peek(),
            Tok::Kw("case" | "default") | Tok::Op("}") | Tok::Eof
        ) {
            if self.nested_function() {
                continue;
            }
            let before = self.i;
            if let Some(s) = self.unit(|p| p.stmt()) {
                stmts.push(s);
            }
            if self.i == before {
                self.bump();
            }
        }
        let body = Block { stmts, pos };
        self.mark_case_body(colon, &body);
        Some(body)
    }

    fn pattern(&mut self) -> Option<Pattern> {
        let p = self.pos();
        match self.peek() {
            Tok::Op("-") if matches!(self.peek_n(1), Tok::Int(..)) => {
                self.bump();
                let (v, unit) = match self.peek() {
                    Tok::Int(v, unit) => (*v as i128, *unit),
                    _ => (0, None),
                };
                self.bump();
                Some(Pattern::Int(-v, unit, p))
            }
            Tok::Int(v, unit) => {
                let (v, unit) = (*v as i128, *unit);
                self.bump();
                Some(Pattern::Int(v, unit, p))
            }
            Tok::Rune(c) => {
                let c = *c;
                self.bump();
                Some(Pattern::Rune(c, p))
            }
            Tok::Str(parts) => {
                let mut text = String::new();
                for part in parts {
                    match part {
                        StrPart::Lit(s) => text.push_str(s),
                        StrPart::Expr(_) | StrPart::Fmt(..) => {
                            let hint = "write \\{ and \\} for literal braces".to_string();
                            let msg = "this case value contains `{…}`, but a case compares with a fixed string";
                            self.err("S1.case_string_interp", p, msg, Some(hint));
                            return None;
                        }
                    }
                }
                self.bump();
                Some(Pattern::Str(text, p))
            }
            Tok::Kw("ok" | "err" | "some" | "none") => self.result_pattern(),
            Tok::Ident(ty) if *self.peek_n(1) == Tok::Op(".") => {
                let mut ty = ty.clone();
                self.bump();
                self.bump();
                let (mut name, _) = self.name()?;
                // `geo.LIMIT`: a const of a module, not a variant
                if self.own_modules.contains(&ty) && !self.is_op(".") && !self.is_op("(") {
                    return Some(Pattern::Name(format!("{ty}.{name}"), p));
                }
                // `io.Err.NotFound`: the type of a standard module
                if self.modules.contains(&ty) && self.is_op(".") {
                    self.bump();
                    ty = self.type_key(&ty, &name);
                    name = self.name()?.0;
                }
                let binds = match self.is_op("(") {
                    true => Some(self.variant_binds()?),
                    false => None,
                };
                Some(Pattern::Variant {
                    ty,
                    name,
                    binds,
                    pos: p,
                })
            }
            Tok::Ident(n) => {
                let name = n.clone();
                self.bump();
                if !could_be_variant(&name) || !self.is_op("(") {
                    return Some(Pattern::Name(name, p));
                }
                let binds = Some(self.variant_binds()?);
                Some(Pattern::Variant {
                    ty: String::new(),
                    name,
                    binds,
                    pos: p,
                })
            }
            other => {
                let msg = format!("expected a case value, found {}", describe(other));
                let hint =
                    "a case names a number, a rune, a string, a const or a variant of an enum";
                self.err("S1.expected_case_value", p, msg, Some(hint.into()));
                None
            }
        }
    }
}

/// Part 2b: `none`, `some`, `err`, `try`, `test` blocks and the patterns of results.
impl<'a> Parser<'a> {
    /// `try x` or `try x or e`; `or` belongs to the `try` just before it (R12).
    fn try_expr(&mut self) -> Expr {
        let p = self.pos();
        self.bump(); // try
        if !self.enter() {
            self.leave();
            self.skip_operand();
            return self.missing(p);
        }
        let x = match self.peek() {
            Tok::Op(sign @ ("-" | "~" | "!")) if self.sign_can_precede_try() => {
                self.signed_try_operand(p, sign)
            }
            _ => self.postfix(),
        };
        let mut or = None;
        if self.is_kw("or") {
            let at = self.pos();
            self.bump();
            // the removed `err(E e):` is read without a message: its fix needs types
            let bind = self.or_bind();
            or = Some(TryOr {
                pos: at,
                alt: Box::new(self.postfix()),
                bind,
            });
        }
        self.leave();
        Expr {
            kind: ExprKind::Try(Box::new(x), or),
            pos: p,
            end: self.last_end,
        }
    }

    /// At the sign of `try -x`: does an operand follow it, and does no other sign precede `try`?
    fn sign_can_precede_try(&self) -> bool {
        let signed = self.i >= 2 && matches!(self.t[self.i - 2].tok, Tok::Op("-" | "~" | "!"));
        !signed
            && matches!(
                self.peek_n(1),
                Tok::Ident(_)
                    | Tok::Int(..)
                    | Tok::Float(_)
                    | Tok::Kw("self" | "true" | "false")
                    | Tok::Op("(")
            )
    }

    /// `try -x`: the sign can only be meant for the value of the result, so it goes before `try`.
    fn signed_try_operand(&mut self, try_pos: Pos, sign: &'static str) -> Expr {
        let at = self.pos();
        self.bump();
        let from = self.pos().offset;
        let x = self.postfix();
        let msg = format!("expected an expression, found {}", describe(&Tok::Op(sign)));
        let operand = self.text(from, self.last_end);
        let hint = format!("the sign goes before try: {sign}try {operand}");
        let mut d = Diag::new("S1.expected_expr", at, msg).hint(hint);
        if !self.has_comment(try_pos.offset, from) {
            d = d.fix(try_pos.offset, from, format!("{sign}try "));
        }
        self.report(d);
        x
    }

    /// `err(E e):` after `or`, the removed binding of the cause (R12): told from the value
    /// `err(x)` by the `:` after `)`. Gives the position of `err` and the bound name.
    fn or_bind(&mut self) -> Option<(Pos, String)> {
        if !self.is_kw("err") || *self.peek_n(1) != Tok::Op("(") {
            return None;
        }
        let mut depth = 0;
        let mut n = 1;
        loop {
            match self.peek_n(n) {
                Tok::Op("(") => depth += 1,
                Tok::Op(")") => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                Tok::Nl | Tok::Eof => return None,
                _ => {}
            }
            n += 1;
        }
        if *self.peek_n(n + 1) != Tok::Op(":") {
            return None;
        }
        let at = self.pos();
        self.bump();
        let open = self.pos();
        self.bump();
        self.type_ref();
        let (name, _) = self.name()?;
        self.close(open, ")");
        self.bump(); // :
        Some((at, name))
    }

    /// `some(x)`, `err(e)`, `ok(x)` and a bare `ok`.
    fn form_value(&mut self) -> Expr {
        let p = self.pos();
        let word = match self.peek() {
            Tok::Kw(k) => *k,
            _ => "",
        };
        self.bump();
        let mut arg = None;
        if self.is_op("(") {
            let open = self.pos();
            self.bump();
            arg = Some(Box::new(self.arg()));
            self.close(open, ")");
            if matches!(self.peek(), Tok::Op("." | "[" | "(")) {
                // `err (a).b`: the parentheses belong to the value behind the word
                arg = arg.map(|x| {
                    let inner = Expr {
                        kind: ExprKind::Paren(x),
                        pos: open,
                        end: self.last_end,
                    };
                    Box::new(self.postfix_of(inner))
                });
            } else if let (Some(x), true) = (&arg, word != "ok") {
                self.mark_word(open, x);
            }
        } else if self.operand_follows() {
            arg = Some(Box::new(self.word_operand(word, p)));
        } else if word != "ok" {
            let (msg, hint) = match word {
                "some" => (
                    "`some` has no value, and it works only in a case of a switch".to_string(),
                    Some("to test for a value, compare with none: x != none".to_string()),
                ),
                _ => (format!("`{word}` needs a value: {word}(x)"), None),
            };
            self.err("S1.needs_value", self.pos(), msg, hint);
            return self.missing(p);
        }
        let kind = match (word, arg) {
            ("some", Some(x)) => ExprKind::SomeVal(x),
            ("err", Some(x)) => ExprKind::ErrVal(x),
            (_, x) => ExprKind::OkVal(x),
        };
        Expr {
            kind,
            pos: p,
            end: self.last_end,
        }
    }

    /// The plain text of a string token that must not contain `{ }` (a test name).
    fn plain_string(&mut self, parts: &[StrPart]) -> (String, bool) {
        let mut text = String::new();
        let mut plain = true;
        for part in parts {
            match part {
                StrPart::Lit(s) => text.push_str(s),
                StrPart::Expr(_) | StrPart::Fmt(..) => plain = false,
            }
        }
        (text, plain)
    }

    /// `test "name" { … }` (R18). The old head `panics "text"` is read as a whole and reported
    /// once, with the rewrite to `assert_panic` when that is mechanical.
    fn test_decl(&mut self) -> Option<TestDecl> {
        let pos = self.pos();
        self.bump(); // test
        let name_pos = self.pos();
        let Tok::Str(parts) = self.peek() else {
            let hint = "test \"name\" { … }".to_string();
            self.err(
                "R18.test_needs_name",
                name_pos,
                "this test has no name",
                Some(hint),
            );
            return None;
        };
        let (name, plain) = self.plain_string(parts);
        self.bump();
        if !plain {
            let hint = "remove the { }".to_string();
            self.err(
                "R18.test_name_plain",
                name_pos,
                "this test name contains `{…}`, but a test name is plain text",
                Some(hint),
            );
        } else if name.is_empty() {
            let hint = "write what the test checks between the quotes".to_string();
            let msg = "the name of this test is empty";
            self.err("R18.test_needs_name", name_pos, msg, Some(hint));
        }
        let old = self.panics_head();
        self.enclose(pos.offset, None);
        let body = self.body("test", pos.offset)?;
        if let Some((at, text)) = old {
            let d = self.panics_diag(at, &text, Some(&body));
            self.report(d);
        }
        Some(TestDecl {
            name,
            name_pos,
            body,
            pos,
        })
    }

    /// The old head `panics "text"` after the name of a test. With a plain text, its position
    /// and the text as written come back, and the report waits for the body (the fix needs it);
    /// without one the head is reported here, as the body is not read after it.
    fn panics_head(&mut self) -> Option<(Pos, String)> {
        if !self.word_at(0, &["panics"]) {
            return None;
        }
        let at = self.pos();
        self.bump();
        let Tok::Str(parts) = self.peek() else {
            let d = self.panics_diag(at, "\"part of the message\"", None);
            self.report(d);
            return None;
        };
        let (text, plain) = self.plain_string(parts);
        let written = self.text(self.pos().offset, self.tok(0).end).to_string();
        self.bump();
        if plain && !text.is_empty() {
            return Some((at, written));
        }
        let d = self.panics_diag(at, "\"part of the message\"", None);
        self.report(d);
        None
    }

    /// `R18.panics_head` at `panics`. With the `body` just read, it carries the fix that
    /// replaces everything from `panics` to the closing brace: `{`, the body one level deeper
    /// inside `assert_panic`, `}`. No fix when the body has a `try` (the block would need a
    /// result type) or does not start and end on lines of its own.
    fn panics_diag(&self, at: Pos, text: &str, body: Option<&Block>) -> Diag {
        let msg = "`panics` in the test head does not exist";
        let d =
            Diag::new("R18.panics_head", at, msg).hint(format!("assert_panic({text}, () {{ … }})"));
        let Some(body) = body else { return d };
        let (open, close) = (body.pos.offset, self.last_end);
        let inner = self.text(open + 1, close.saturating_sub(1));
        let closed = !self.unclosed && self.text(close.saturating_sub(1), close) == "}";
        let has_try = (self.t.iter())
            .any(|t| t.pos.offset > open && t.end < close && t.tok == Tok::Kw("try"));
        if has_try || !closed || !inner.starts_with('\n') || !inner.ends_with('\n') {
            return d;
        }
        let mut to = format!("{{\n\tassert_panic({text}, () {{\n");
        for l in inner[1..].split_inclusive('\n') {
            if !l.trim().is_empty() {
                to.push('\t');
            }
            to.push_str(l);
        }
        to.push_str("\t})\n}");
        d.fix(at.offset, close, to)
    }

    /// `(a, _)` behind a variant.
    fn variant_binds(&mut self) -> Option<Vec<Option<Bind>>> {
        let open = self.pos();
        self.bump();
        let mut list = Vec::new();
        while !self.is_op(")") {
            list.push(self.bind()?);
            if !self.is_op(",") {
                break;
            }
            self.bump();
        }
        self.close(open, ")").then_some(list)
    }

    /// `ok`, `err`, `some`, `none`, each with an optional `(name)`, `(T name)` or `(_)`.
    fn result_pattern(&mut self) -> Option<Pattern> {
        let pos = self.pos();
        let Tok::Kw(kind) = self.peek() else {
            return None;
        };
        self.bump();
        let mut bind = None;
        if self.is_op("(") {
            let open = self.pos();
            self.bump();
            if self.variant_ahead() {
                let inner = Box::new(self.pattern()?);
                self.mark(open, Mark::Word { header: false });
                let closed = self.close(open, ")");
                return closed.then_some(Pattern::Inside { kind, inner, pos });
            }
            bind = Some(self.bind()?);
            self.mark(open, Mark::Word { header: false });
            if !self.close(open, ")") {
                return None;
            }
        } else if self.variant_ahead() {
            let inner = Box::new(self.pattern()?);
            return Some(Pattern::Inside { kind, inner, pos });
        } else if matches!(self.peek(), Tok::Ident(_)) {
            bind = Some(self.bind()?);
        }
        Some(Pattern::Result { kind, bind, pos })
    }

    /// Is a variant next, `V` or `E.V`? `err(E e)` and `err(io.Err e)` name a type, the old
    /// form of a binding.
    fn variant_ahead(&self) -> bool {
        let Tok::Ident(first) = self.peek() else {
            return false;
        };
        let mut k = 1;
        while *self.peek_n(k) == Tok::Op(".") && matches!(self.peek_n(k + 1), Tok::Ident(_)) {
            k += 2;
        }
        let type_and_name = || {
            let end = self.type_end(0);
            end.is_some_and(|e| matches!(self.peek_n(e), Tok::Ident(_)))
        };
        let ends = match self.peek_n(k) {
            Tok::Ident(_) | Tok::Op("[" | "!") => false,
            Tok::Op("|") => !type_and_name(),
            _ => true,
        };
        ends && (k > 1 || could_be_variant(first))
    }

    /// One binding of a pattern (R10): `_` (`None`), a name followed by `,` or `)`, or the old
    /// form with a type before the name.
    fn bind(&mut self) -> Option<Option<Bind>> {
        if matches!(self.peek(), Tok::Ident(w) if w == "_") {
            self.bump();
            return Some(None);
        }
        let bare = matches!(self.peek(), Tok::Ident(_))
            && matches!(self.peek_n(1), Tok::Op("," | ")" | ":"));
        let (start, first) = (self.pos(), self.i);
        let ty = if bare { None } else { Some(self.type_ref()) };
        if ty.is_some() {
            self.mark(start, Mark::BindType(self.i - first));
        }
        let (name, pos) = self.name()?;
        if could_be_variant(&name) {
            let msg = format!(
                "`{name}` would be a new name here, but a new name in a pattern starts with a lower case letter"
            );
            let lower = name.to_ascii_lowercase();
            let hint = format!("write {lower}, or _ for a value that is not used");
            self.err("R10.new_name_case", pos, msg, Some(hint));
        }
        Some(Some(Bind { ty, name, pos }))
    }
}

/// Part 2c: list and map literals, `use std.…`.
impl<'a> Parser<'a> {
    /// `[a, b, c]`, also over several lines (R5).
    fn list_lit(&mut self) -> Expr {
        let p = self.pos();
        self.mark(p, Mark::List);
        self.bump(); // [
        let header = std::mem::replace(&mut self.header, false);
        let mut items = Vec::new();
        while !self.is_op("]") && *self.peek() != Tok::Eof {
            items.push(self.expr());
            if !self.is_op(",") {
                break;
            }
            self.bump(); // a trailing comma is allowed
        }
        self.header = header;
        self.close(p, "]");
        Expr {
            kind: ExprKind::ListLit(items),
            pos: p,
            end: self.last_end,
        }
    }

    /// `{k: v, …}` (R30); like a struct literal it may span lines.
    fn map_lit(&mut self) -> Expr {
        let p = self.pos();
        self.mark(p, Mark::List);
        self.bump(); // {
        let header = std::mem::replace(&mut self.header, false);
        self.skip_nl();
        let mut entries = Vec::new();
        while !self.is_op("}") && *self.peek() != Tok::Eof {
            let k = self.expr();
            if !self.expect_op(":") {
                break;
            }
            let v = self.expr();
            entries.push((k, v));
            self.skip_nl();
            if !self.is_op(",") {
                break;
            }
            self.bump();
            self.skip_nl();
        }
        self.skip_nl();
        self.header = header;
        if !self.is_op("}") {
            let found = describe(self.peek());
            let msg = format!("expected `}}` to close `{{`, found {found}");
            self.err("S1.rbrace_missing", p, msg, None);
        } else {
            self.bump();
        }
        Expr {
            kind: ExprKind::MapLit(entries),
            pos: p,
            end: self.last_end,
        }
    }

    /// `use std.io`, `use name`, `use folder.name`, each with an optional `as alias` (R16).
    fn use_decl(&mut self) -> Option<UseDecl> {
        let pos = self.pos();
        self.bump(); // use
        let named = match self.peek() {
            Tok::Ident(n) => n != "std" || *self.peek_n(1) == Tok::Op("."),
            Tok::Kw(k) => !matches!(*k, "in" | "or"),
            _ => false,
        };
        if !named {
            let msg = format!(
                "expected a module name after `use`, found {}",
                describe(self.peek())
            );
            let at = self.pos();
            self.err("S1.expected_use", at, msg, Some("use std.io".into()));
            return None;
        }
        let (first, path_pos) = self.use_part()?;
        let std = first == "std";
        let (mut path, mut name_pos) = (vec![first], path_pos);
        // a std module has one part after `std`
        while self.is_op(".") && (!std || path.len() < 2) {
            self.bump();
            let (part, at) = self.use_part()?;
            path.push(part);
            name_pos = at;
        }
        let mut alias = None;
        if matches!(self.peek(), Tok::Ident(w) if w == "as") {
            self.bump();
            alias = Some(self.use_part()?);
        }
        Some(UseDecl {
            path,
            path_pos,
            name_pos,
            alias,
            pos,
            target: None,
        })
    }

    /// A name in a `use` line; a reserved word is reported and names no module.
    fn use_part(&mut self) -> Option<(String, Pos)> {
        let reserved = matches!(self.peek(), Tok::Kw(_));
        self.name().filter(|_| !reserved)
    }
}

/// Compiler text as code writes it: `_.M.T` is `M.T`, `io` names the standard `Err`, and `c` the
/// types of `std.c`.
pub(crate) fn written_as(text: &str, io: &str, c: &str) -> String {
    rewrite_dotted(text, |module, name| {
        match (module, name.split('.').next()) {
            ("_", _) => name.into(),
            ("io" | "0io", Some("Err")) => format!("{io}.{name}"),
            ("0c", _) => format!("{c}.{name}"),
            _ => format!("{module}.{name}"),
        }
    })
}

/// `text` with every dotted name `a.b` in it replaced by `with("a", "b")`.
fn rewrite_dotted(text: &str, with: impl Fn(&str, &str) -> String) -> String {
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
    let mut out = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let end = rest.find(|c| !part(c)).unwrap_or(rest.len());
        if end == 0 {
            out.push(c);
            rest = &rest[c.len_utf8()..];
            continue;
        }
        match rest[..end].split_once('.') {
            Some((a, b)) if !a.is_empty() && !b.is_empty() => out.push_str(&with(a, b)),
            _ => out.push_str(&rest[..end]),
        }
        rest = &rest[end..];
    }
    out
}

/// The names the `use` lines bind to modules that are files, of the program or of the standard
/// library: what stands before `.` in a qualified name (R16).
fn own_module_names(toks: &[Token]) -> HashSet<String> {
    let mut out = HashSet::new();
    let ident = |k: usize| match toks.get(k).map(|t| &t.tok) {
        Some(Tok::Ident(n)) => Some(n),
        _ => None,
    };
    for (k, t) in toks.iter().enumerate() {
        let std = ident(k + 1).is_some_and(|n| n == "std");
        let is_file = !std || ident(k + 3).is_some_and(|m| std_text::is_whole(m));
        if t.tok != Tok::Kw("use") || !is_file {
            continue;
        }
        let mut at = k + 1;
        while toks.get(at + 1).is_some_and(|t| t.tok == Tok::Op(".")) {
            at += 2;
        }
        let alias = ident(at + 1).is_some_and(|w| w == "as");
        out.extend(ident(if alias { at + 2 } else { at }).cloned());
    }
    out
}

/// The names a file may write before `.` for a standard type (`io`, `os` and aliases), and
/// among them those a `use` line binds to `std.io` and to `std.c`.
fn std_names(toks: &[Token]) -> (HashSet<String>, HashSet<String>, HashSet<String>) {
    let known = STD_MODULES.iter().filter(|m| **m != "c");
    let mut qualifiers: HashSet<String> = known.map(|m| m.to_string()).collect();
    if toks.windows(4).any(is_c_number_before_a_name) {
        qualifiers.insert("c".into());
    }
    let mut bound_to_io = HashSet::new();
    let mut bound_to_c = HashSet::new();
    let word = |t: Option<&Token>, want: &str| {
        t.is_some_and(|t| matches!(&t.tok, Tok::Ident(n) if n == want))
    };
    for (k, t) in toks.iter().enumerate() {
        let std_use = t.tok == Tok::Kw("use")
            && word(toks.get(k + 1), "std")
            && toks.get(k + 2).is_some_and(|t| t.tok == Tok::Op("."));
        let Some(Tok::Ident(module)) = toks.get(k + 3).filter(|_| std_use).map(|t| &t.tok) else {
            continue;
        };
        let alias = match toks.get(k + 5).map(|t| &t.tok) {
            Some(Tok::Ident(a)) if word(toks.get(k + 4), "as") => a,
            _ => module,
        };
        qualifiers.insert(alias.clone());
        if module == "io" {
            bound_to_io.insert(alias.clone());
        } else if module == "c" {
            bound_to_c.insert(alias.clone());
        }
    }
    (qualifiers, bound_to_io, bound_to_c)
}

/// `c.int n` can only be a declaration, also where the `use std.c` it needs is missing.
fn is_c_number_before_a_name(toks: &[Token]) -> bool {
    let [module, dot, name, next] = toks else {
        return false;
    };
    let c_number = matches!(&name.tok, Tok::Ident(n) if is_c_number(n));
    let c = matches!(&module.tok, Tok::Ident(m) if m == "c");
    c && dot.tok == Tok::Op(".") && c_number && matches!(next.tok, Tok::Ident(_))
}

/// A hint stays one line.
fn one_line(text: &str) -> &str {
    match text.contains('\n') {
        true => "…",
        false => text,
    }
}

/// A written type without the `[]`, `?` and `map[K]` in front of it.
pub(crate) fn unwrapped(name: &str) -> &str {
    let mut rest = name;
    loop {
        if let Some(r) = rest.strip_prefix("[]").or_else(|| rest.strip_prefix('?')) {
            rest = r;
        } else if rest.starts_with("map[") {
            rest = &rest[closing(rest, '[', ']') + 1..];
        } else {
            break;
        }
    }
    rest
}

/// Whether the parentheses of `(…)` enclose all of `text`.
pub(crate) fn grouped(text: &str) -> bool {
    text.starts_with('(') && closing(text, '(', ')') + 1 == text.len()
}

/// The name of a type as a list element: `|E` and a function type need parentheses there,
/// unless they already stand in some.
fn element_name(name: String) -> String {
    let rest = unwrapped(&name);
    if rest.contains(['|', '(']) && !grouped(rest) {
        format!("({name})")
    } else {
        name
    }
}

/// The byte of the bracket that closes the first `open` in `s`, or the last byte.
fn closing(s: &str, open: char, close: char) -> usize {
    let mut depth = 0;
    for (i, c) in s.char_indices() {
        depth += i32::from(c == open) - i32::from(c == close);
        if c == close && depth == 0 {
            return i;
        }
    }
    s.len().saturating_sub(1)
}

/// The byte behind the innermost `[` still open at the end of `s`, 0 without one.
fn open_bracket(s: &str) -> usize {
    let mut depth = 0;
    for (i, c) in s.char_indices().rev() {
        match c {
            ']' => depth += 1,
            '[' if depth == 0 => return i + 1,
            '[' => depth -= 1,
            _ => {}
        }
    }
    0
}

/// Does the statement consist of a call? `try` before it is the checker's `R23.try`.
fn is_deferrable(s: &Stmt) -> bool {
    let Some(mut e) = s.called() else {
        return false;
    };
    if let ExprKind::Try(x, _) = &e.kind {
        e = x;
    }
    match &e.kind {
        ExprKind::Call(..) | ExprKind::Missing => true,
        ExprKind::FuncLit(l) => l.alt.is_some(),
        _ => false,
    }
}

fn can_start_stmt(t: &Tok) -> bool {
    matches!(
        t,
        Tok::Ident(_)
            | Tok::Kw(
                "if" | "while"
                    | "for"
                    | "switch"
                    | "break"
                    | "continue"
                    | "return"
                    | "defer"
                    | "const"
                    | "void"
                    | "self"
                    | "try"
                    | "test"
            )
    )
}

fn is_place(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Ident(_) | ExprKind::SelfRef => true,
        ExprKind::Field(inner, _) | ExprKind::Index(inner, _, _) => is_place(inner),
        _ => false,
    }
}

fn describe(t: &Tok) -> String {
    match t {
        Tok::Ident(n) => format!("`{n}`"),
        Tok::Kw(k) => format!("`{k}`"),
        Tok::Op(o) => format!("`{o}`"),
        Tok::Int(v, unit) => format!("number `{}`", int_text(*v as i128, *unit)),
        Tok::Float(f) => format!("number `{f}`"),
        Tok::Rune(_) => "a rune".into(),
        Tok::Str(_) => "a string".into(),
        Tok::Semi => "`;`".into(),
        Tok::Nl => "end of line".into(),
        Tok::Eof => "end of file".into(),
    }
}

/// The message for the `[]` in `int one[]()` (R27).
fn no_type_params(name: &str) -> String {
    format!("`{name}[]` names no type parameter; remove `[]`")
}

/// What a body belongs to, as messages name it: a word of the source is quoted.
fn named_head(what: &str) -> String {
    match what {
        "function" | "test" => format!("the {what}"),
        _ => format!("`{what}`"),
    }
}

/// `int i = A; i < B; …` → `for int i in range(B)` or `range(A, B)`.
fn c_for_hint(inner: &[&Tok]) -> String {
    let word = |t: &Tok| match t {
        Tok::Ident(n) => Some(n.clone()),
        Tok::Int(v, unit) => Some(int_text(*v as i128, *unit)),
        _ => None,
    };
    let mut k = 0;
    if matches!(inner.first(), Some(Tok::Ident(_))) && matches!(inner.get(1), Some(Tok::Ident(_))) {
        k = 1; // skip the type
    }
    let var = inner.get(k).and_then(|t| word(t));
    let from = match (inner.get(k + 1), inner.get(k + 2)) {
        (Some(Tok::Op("=")), Some(t)) => word(t),
        _ => None,
    };
    let to = match (inner.get(k + 4), inner.get(k + 5), inner.get(k + 6)) {
        (Some(_), Some(Tok::Op("<")), Some(t)) => word(t),
        _ => None,
    };
    match (var, from, to) {
        (Some(v), Some(f), Some(t)) if f == "0" => format!("for int {v} in range({t})"),
        (Some(v), Some(f), Some(t)) => format!("for int {v} in range({f}, {t})"),
        _ => "for int i in range(n)".into(),
    }
}

/// Function literals (R26) and the blocks after a call that replace them no more.
impl<'a> Parser<'a> {
    /// A block on the line of the `)` of a call is read as a last argument, so that the checker
    /// can name the function literal that replaces it (`R26.block_argument`). Not in a header
    /// outside parentheses: there the `{` starts the body. The block itself is parsed and
    /// dropped: only its span is kept.
    fn block_arg(&mut self, args: &mut Vec<Expr>) {
        if self.header || self.i == 0 || !self.is_op("{") {
            return;
        }
        if self.pos().line != self.t[self.i - 1].pos.line {
            return;
        }
        let p = self.pos();
        self.block();
        self.mark_old_literal(p);
        args.push(Expr {
            kind: ExprKind::BlockAfterCall,
            pos: p,
            end: self.last_end,
        });
    }

    /// Is a function literal written here: a type, `(`, nothing or `mut` or `T name`, the
    /// matching `)` and a `{` on the same line? `Some(true)` for `Name() {`, `m.f() {` and
    /// `Name[T]() {`, which are also a call of `Name` with a block (the checker decides by the
    /// name).
    fn lit_ahead(&self) -> Option<bool> {
        if self.header {
            return None;
        }
        let k = match self.peek() {
            Tok::Op("?" | "[") | Tok::Ident(_) | Tok::Kw("void") => self.type_end(0)?,
            _ => return None,
        };
        if *self.peek_n(k) != Tok::Op("(") || self.is_bit_or(0, k) {
            return None;
        }
        let empty = *self.peek_n(k + 1) == Tok::Op(")");
        let named = |j: usize| {
            matches!(self.peek_n(j), Tok::Ident(_))
                && matches!(self.peek_n(j + 1), Tok::Op("," | ")" | "="))
        };
        if !(empty
            || *self.peek_n(k + 1) == Tok::Kw("mut")
            || self.type_end(k + 1).is_some_and(named))
        {
            return None;
        }
        let (mut depth, mut j) = (0, k);
        loop {
            match self.peek_n(j) {
                Tok::Op("(") => depth += 1,
                Tok::Op(")") => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                Tok::Eof => return None,
                _ => {}
            }
            j += 1;
        }
        if *self.peek_n(j + 1) != Tok::Op("{") || self.tok(j + 1).pos.line != self.tok(j).pos.line {
            return None;
        }
        let builtin = |n: &str| {
            matches!(
                n,
                "int"
                    | "bool"
                    | "str"
                    | "rune"
                    | "i8"
                    | "i16"
                    | "i32"
                    | "u8"
                    | "u16"
                    | "u32"
                    | "u64"
                    | "f64"
                    | "f32"
            )
        };
        // a plain, a module-qualified (`os.exit`) or a generic (`apply[int]`) name
        let name = match self.peek() {
            Tok::Ident(n) if !builtin(n) => {
                k == 1 || (k == 3 && self.modules.contains(n)) || self.generics.contains(n)
            }
            _ => false,
        };
        Some(empty && name)
    }

    /// The callee that the name at token `start` writes: `f`, `os.exit` or `apply[int]`.
    fn callee_at(&mut self, start: usize) -> Expr {
        let (back, last) = (self.i, self.last_end);
        self.i = start;
        let p = self.pos();
        let n = self.name().map_or(String::new(), |(n, _)| n);
        let mut e = Expr {
            kind: ExprKind::Ident(n),
            pos: p,
            end: self.last_end,
        };
        loop {
            let kind = match self.peek() {
                Tok::Op(".") => {
                    self.bump();
                    let Some((name, _)) = self.name() else { break };
                    ExprKind::Field(Box::new(e.clone()), name)
                }
                Tok::Op("[") if matches!(&e.kind, ExprKind::Ident(n) if self.generics.contains(n)) =>
                {
                    self.bump();
                    let mut targs = Vec::new();
                    while !self.is_op("]") && *self.peek() != Tok::Eof {
                        targs.push(self.type_ref());
                        if !self.is_op(",") {
                            break;
                        }
                        self.bump();
                    }
                    self.bump(); // ]
                    ExprKind::TypeApp(Box::new(e.clone()), targs)
                }
                _ => break,
            };
            e = Expr {
                kind,
                pos: p,
                end: self.last_end,
            };
        }
        self.i = back;
        self.last_end = last;
        e
    }

    fn func_lit(&mut self, name_only: bool) -> Expr {
        let p = self.pos();
        let start = self.i;
        self.no_fn = true;
        let ret = self.type_ref();
        self.no_fn = false;
        let open = self.pos();
        self.mark(open, Mark::List);
        self.bump(); // (
        let mut params = Vec::new();
        while !self.is_op(")") && *self.peek() != Tok::Eof {
            let mut_pos = self.is_kw("mut").then(|| self.pos());
            if mut_pos.is_some() {
                self.bump();
            }
            let ty = self.type_ref();
            let Some((name, pos)) = self.name() else {
                break;
            };
            self.no_default_in_literal();
            params.push(Param {
                ty,
                name,
                pos,
                mut_pos,
                default: None,
            });
            if !self.is_op(",") {
                break;
            }
            self.bump();
        }
        self.close(open, ")");
        let close_end = self.last_end;
        let bp = self.pos();
        let body = self.block();
        let block_end = self.last_end;
        self.mark_old_literal(bp);
        let alt = name_only.then(|| {
            let blk = Expr {
                kind: ExprKind::BlockAfterCall,
                pos: bp,
                end: block_end,
            };
            let callee = self.callee_at(start);
            Box::new(Expr {
                kind: ExprKind::Call(Box::new(callee), vec![blk]),
                pos: p,
                end: close_end,
            })
        });
        Expr {
            kind: ExprKind::FuncLit(Box::new(FuncLit {
                ret: Some(ret),
                params,
                body,
                alt,
            })),
            pos: p,
            end: block_end,
        }
    }
}
