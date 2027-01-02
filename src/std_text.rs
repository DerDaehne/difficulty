//! The part of the standard library that is written in difficulty: `std/*.dif`, embedded in the
//! compiler. A program gets a file of it only if it uses a module of `WHOLE` or calls a function
//! of another file, and of that file only the functions it needs.

use std::collections::HashSet;

use crate::ast::{Decl, Func, Module};
use crate::checker::STD_MODULES;
use crate::lexer::{self, StrPart, Tok, Token};
use crate::parser;

/// The embedded files by standard module.
pub(crate) const TEXTS: &[(&str, &str)] = &[
    ("cli", include_str!("../std/cli.dif")),
    ("csv", include_str!("../std/csv.dif")),
    ("fs", include_str!("../std/fs.dif")),
    ("http", include_str!("../std/http.dif")),
    ("io", include_str!("../std/io.dif")),
    ("json", include_str!("../std/json.dif")),
    ("math", include_str!("../std/math.dif")),
    ("process", include_str!("../std/process.dif")),
    ("random", include_str!("../std/random.dif")),
    ("secret", include_str!("../std/secret.dif")),
    ("time", include_str!("../std/time.dif")),
];

/// The modules without a function that the compiler provides. The loader takes such a file into
/// the program like a module of the program, so it may declare types too. A file may use only
/// those behind it.
pub(crate) const WHOLE: &[&str] = &[
    "cli", "csv", "fs", "http", "json", "math", "process", "random", "time", "secret",
];

pub(crate) fn is_whole(module: &str) -> bool {
    WHOLE.contains(&module)
}

pub(crate) fn embedded(module: &str) -> Option<&'static str> {
    TEXTS.iter().find(|t| t.0 == module).map(|t| t.1)
}

/// The names of the functions of a standard module that are written in difficulty.
pub(crate) fn functions(module: &str) -> Vec<String> {
    let text = embedded(module).map(|src| Text::read("", src));
    let names = text.iter().flat_map(Text::functions);
    names.map(str::to_string).collect()
}

/// The declarations of an embedded file.
pub(crate) fn parsed(std: &'static str, src: &str) -> Module {
    Text::read(std, src).module
}

/// One file of the standard library.
pub(crate) struct Text<'a> {
    pub std: &'static str,
    pub src: &'a str,
    pub module: Module,
}

impl<'a> Text<'a> {
    fn read(std: &'static str, src: &'a str) -> Self {
        let (toks, mut diags) = lexer::lex(src);
        let (module, more, _) = parser::parse_in(src, &toks, &diags, None);
        diags.extend(more);
        assert!(diags.is_empty(), "internal error: std.{std}: {diags:?}");
        Text { std, src, module }
    }

    fn functions(&self) -> impl Iterator<Item = &str> {
        let public = |f: &&Func| f.recv.is_none() && self.module.public.contains(&f.name);
        let functions = self.module.decls.iter().filter_map(function);
        functions.filter(public).map(|f| f.name.as_str())
    }

    fn keep(&mut self, called: HashSet<String>) {
        keep(&mut self.module, self.src, called);
    }
}

/// Drops the functions that neither `called` nor any other declaration needs.
fn keep(module: &mut Module, src: &str, called: HashSet<String>) {
    let (toks, _) = lexer::lex(src);
    let mut names = Vec::new();
    flatten(&toks, &mut names);
    let mut open: Vec<&str> = called.iter().map(String::as_str).collect();
    let mut users: Vec<(&str, &str)> = Vec::new();
    for t in names {
        let Tok::Ident(name) = &t.tok else { continue };
        let before = |d: &&Decl| start(d) <= t.pos.offset;
        match module.decls.iter().rfind(before).and_then(function) {
            Some(user) => users.push((&user.name, name)),
            None => open.push(name),
        }
    }
    let mut needed = HashSet::new();
    while let Some(name) = open.pop() {
        if needed.insert(name.to_string()) {
            open.extend(users.iter().filter(|u| u.0 == name).map(|u| u.1));
        }
    }
    let unused = |d: &Decl| function(d).is_some_and(|f| !needed.contains(&f.name));
    module.decls.retain(|d| !unused(d));
}

/// What a program can do with `std.json` without `decode` and `encode`; the end of `main` calls
/// `text`.
const TREE: [&str; 5] = ["parse", "write", "at", "set", "text"];

/// Drops what only `decode` and `encode` need: it is half of the module, and every program with
/// `parse` would compile it.
pub(crate) fn without_typed_json(module: &mut Module, src: &str) {
    keep(module, src, TREE.map(String::from).into());
}

/// Does a file name anything of `std.json` but the tree? A name that is wrong counts, its message
/// may be about `decode`.
pub(crate) fn names_typed_json(module: &Module, src: &str) -> bool {
    let bound = module.decls.iter().find_map(|d| match d {
        Decl::Use(u) if u.std_file() == Some("json") => Some(u.bound().0),
        _ => None,
    });
    let Some(bound) = bound else { return false };
    let (toks, _) = lexer::lex(src);
    let mut flat = Vec::new();
    flatten(&toks, &mut flat);
    let of_json =
        |w: &[&Token]| matches!(&w[0].tok, Tok::Ident(n) if n == bound) && w[1].tok == Tok::Op(".");
    let tree = |t: &Token| matches!(&t.tok, Tok::Ident(n) if TREE.contains(&n.as_str()) || n == "Value" || n == "Err");
    flat.windows(3).any(|w| of_json(w) && !tree(w[2]))
}

fn function(d: &Decl) -> Option<&Func> {
    match d {
        Decl::Func(f) => Some(f),
        _ => None,
    }
}

pub(crate) fn start(d: &Decl) -> u32 {
    let pos = match d {
        Decl::Func(f) => f.ret.pos,
        Decl::Const(v) => v.ty.pos,
        Decl::Struct(s) => s.pos,
        Decl::Enum(e) => e.pos,
        Decl::Test(t) => t.pos,
        Decl::Use(u) => u.pos,
    };
    pos.offset
}

/// The files of the standard library that the modules of a program need, each with its text.
pub(crate) fn needed<'a>(
    modules: &[(&Module, &str)],
    text_of: impl Fn(&str) -> Option<&'a str>,
) -> Vec<Text<'a>> {
    if !modules.iter().any(|m| std_uses(m.0).next().is_some()) {
        return Vec::new();
    }
    let known = STD_MODULES.iter().filter(|std| !is_whole(std));
    let texts: Vec<Text> = known
        .filter_map(|std| Some(Text::read(std, text_of(std)?)))
        .collect();
    let mut called = vec![HashSet::new(); texts.len()];
    let mut todo = modules.to_vec();
    while let Some((module, src)) = todo.pop() {
        for (k, name) in calls(module, src, &texts) {
            if called[k].is_empty() {
                todo.push((&texts[k].module, texts[k].src));
            }
            called[k].insert(name);
        }
    }
    let used = texts.into_iter().zip(called).filter(|t| !t.1.is_empty());
    used.map(|(mut text, called)| {
        text.keep(called);
        text
    })
    .collect()
}

/// The standard modules a file uses and what it calls them.
fn std_uses(module: &Module) -> impl Iterator<Item = (&str, &str)> {
    module.decls.iter().filter_map(|d| match d {
        Decl::Use(u) => u.std_module().map(|std| (std, u.bound().0)),
        _ => None,
    })
}

/// The functions of `texts` that a file names: the index of the text and the name.
fn calls(module: &Module, src: &str, texts: &[Text]) -> Vec<(usize, String)> {
    let mut wanted = Vec::new();
    for (std, bound) in std_uses(module) {
        if let Some(k) = texts.iter().position(|t| t.std == std) {
            let named = texts[k].functions().filter(|name| src.contains(name));
            wanted.extend(named.map(|name| (k, bound, name)));
        }
    }
    if wanted.is_empty() {
        return Vec::new();
    }
    let (toks, _) = lexer::lex(src);
    let mut flat = Vec::new();
    flatten(&toks, &mut flat);
    let found = wanted.into_iter().filter(|w| names(&flat, w.1, w.2));
    found.map(|(k, _, name)| (k, name.to_string())).collect()
}

/// Does `bound.name` stand in the tokens, and not as part of a longer path?
fn names(toks: &[&Token], bound: &str, name: &str) -> bool {
    let tok = |k: usize| toks.get(k).map(|t| &t.tok);
    let word = |k: usize, w: &str| matches!(tok(k), Some(Tok::Ident(n)) if n == w);
    let dot = |k: usize| tok(k) == Some(&Tok::Op("."));
    let starts = |k: usize| k == 0 || !dot(k - 1);
    (0..toks.len()).any(|k| word(k, bound) && dot(k + 1) && word(k + 2, name) && starts(k))
}

/// All tokens in order, those inside of texts among them.
fn flatten<'t>(toks: &'t [Token], out: &mut Vec<&'t Token>) {
    for t in toks {
        out.push(t);
        let Tok::Str(parts) = &t.tok else { continue };
        for part in parts {
            if let StrPart::Expr(inner) | StrPart::Fmt(inner, _) = part {
                flatten(inner, out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{check_hints, format_program, Memory, Start};

    /// A call of each function that stands beside built-in ones: a program gets only those it calls.
    const CALLS: &str = r#"use std.io

void main() {
	_ = io.copy_file("a", "b")
	_ = io.read_lines("a")
	_ = io.write_file("a", "b")
	_ = io.write_lines("a", [])
}
"#;

    /// The program gets no message about these files, so nothing in them may be wrong.
    #[test]
    fn every_file_of_the_library_is_embedded_and_right() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/std");
        let files = std::fs::read_dir(folder)
            .unwrap()
            .map(|e| e.unwrap().path());
        let mut names: Vec<String> = files
            .map(|f| f.file_stem().unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        let embedded: Vec<&str> = TEXTS.iter().map(|t| t.0).collect();
        assert_eq!(embedded, names);
        for (std, src) in TEXTS {
            // only the file of the library may name what the compiler keeps for it
            let user = format!("use std.{std}\n\nvoid main() {{\n}}\n");
            let checked = match is_whole(std) {
                true => user.as_str(),
                false => CALLS,
            };
            if !is_whole(std) {
                let called = |name: &String| CALLS.contains(&format!("{std}.{name}("));
                assert!(functions(std).iter().all(called), "{std}");
            }
            assert_eq!(check_hints(std, checked.as_bytes()), [], "{std}");
            let start = Start::single(std, src.as_bytes());
            assert_eq!(format_program(&start, &Memory::default()).unwrap(), *src);
        }
    }

    /// A call of such a function is not checked for types of its own or `mut`; a whole module is
    /// checked like one of the program.
    #[test]
    fn functions_beside_built_in_ones_have_plain_parameters() {
        for (std, src) in TEXTS.iter().filter(|t| !is_whole(t.0)) {
            let text = Text::read(std, src);
            for f in text.module.decls.iter().filter_map(function) {
                let plain = |p: &crate::ast::Param| p.mut_pos.is_none();
                assert!(
                    f.tparams.is_empty() && f.params.iter().all(plain),
                    "{std}.{}",
                    f.name
                );
            }
        }
    }
}
