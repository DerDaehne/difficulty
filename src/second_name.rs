//! `typedef T Name` and `type Name = T`, which are gone (R2): a type has one name. Every use gets
//! the type itself, and the declaration goes away.

use std::collections::HashSet;

use crate::ast::{Decl, SecondName, UseDecl};
use crate::diag::{Diag, Pos};
use crate::generics;
use crate::lexer::{self, StrPart, Tok, Token};
use crate::load::File;

const DECLARED: &str = "R2.second_name";
pub(crate) const USED: &str = "R2.second_name_use";
/// A public one: another file may use it, so only a run over a folder removes it.
pub(crate) const PUBLIC: &str = "R2.second_name_pub";

/// A name or `module.name` in a written type.
struct Word<'s> {
    text: &'s str,
    at: usize,
    end: usize,
    before: Option<char>,
    after: Option<char>,
    /// The key of a map, which binds to its `]`.
    is_key: bool,
}

#[derive(PartialEq)]
enum Shape {
    Optional,
    Result,
    Function,
    Other,
}

/// The messages for all second names of the program, none if it has none.
pub(crate) fn errors(files: &[File]) -> Vec<Diag> {
    if files.iter().all(|f| f.module.second_names.is_empty()) {
        return Vec::new();
    }
    let names = Names { files };
    (0..files.len()).flat_map(|k| names.errors_in(k)).collect()
}

struct Names<'f> {
    files: &'f [File],
}

impl<'f> Names<'f> {
    fn errors_in(&self, file: usize) -> Vec<Diag> {
        let mut out = self.type_uses(file);
        let in_types: HashSet<u32> = out.iter().map(|d| d.pos.offset).collect();
        out.extend(self.value_uses(file, &in_types));
        let File { module, src, .. } = &self.files[file];
        let is_left = |s: &SecondName| {
            let of_name = |d: &&Diag| src[d.pos.offset as usize..].starts_with(&s.name);
            out.iter().filter(of_name).any(|d| d.fix.is_none())
        };
        let mut declared: Vec<Diag> = (module.second_names.iter())
            .map(|s| self.declaration(file, s, is_left(s)))
            .collect();
        take_empty_lines(src, &mut declared);
        out.extend(declared);
        out.sort_by_key(|d| d.pos.offset);
        out.iter_mut()
            .for_each(|d| d.file = self.files[file].path.as_str().into());
        out
    }

    fn declaration(&self, file: usize, s: &SecondName, is_left: bool) -> Diag {
        let ty = self.type_of(file, s, &mut Vec::new());
        let shown = ty.clone().unwrap_or_else(|| s.ty.name.clone());
        let form = match s.is_typedef {
            true => "typedef".to_string(),
            false => format!("type {} = …", s.name),
        };
        let msg = format!("`{form}` does not exist: a type has no second name");
        let id = if s.is_pub { PUBLIC } else { DECLARED };
        let hint = match ty {
            None => format!("write the type at each place instead of `{}`", s.name),
            Some(_) if s.is_pub => format!(
                "write {shown} instead of `{}`, in other files too, and remove this line; dif fix with the folder does it",
                s.name
            ),
            Some(_) => format!("write {shown} instead of `{}` and remove this line", s.name),
        };
        let d = Diag::new(id, s.start, msg).hint(hint);
        if is_left || ty.is_none() {
            return d;
        }
        let (from, to) = removed(
            &self.files[file].src,
            s.start.offset as usize,
            s.end as usize,
        );
        d.fix(from as u32, to as u32, "")
    }

    /// The places where a second name stands as a type.
    fn type_uses(&self, file: usize) -> Vec<Diag> {
        let File { module, src, .. } = &self.files[file];
        let types = generics::written_types(module);
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for t in types {
            let count = idents_in(&t.name);
            for w in words(src, t.pos.offset as usize, count) {
                if seen.insert(w.at) {
                    out.extend(self.type_use(file, src, &w));
                }
            }
        }
        out
    }

    fn type_use(&self, file: usize, src: &str, w: &Word) -> Option<Diag> {
        let (of, s) = self.find(file, w.text)?;
        let found = self.type_of(of, s, &mut Vec::new());
        let ty = found.and_then(|t| self.seen_from(file, of, w.text, &t));
        if let Some(short) = short_literal(src, w, ty.as_deref()) {
            let hint = format!("a function literal names no return type: write {short}");
            return Some(used(src, w, ty, None).hint(hint));
        }
        let written = ty.as_deref().and_then(|t| placed(t, w));
        Some(used(src, w, ty, written))
    }

    /// The places where one stands in front of `{`, `.` or `(`: always an error, but only a plain
    /// name can take its place.
    fn value_uses(&self, file: usize, in_types: &HashSet<u32>) -> Vec<Diag> {
        let src = &self.files[file].src;
        let (toks, _) = lexer::lex(src);
        let mut names = Vec::new();
        names_in(&toks, &mut names);
        let variants = self.variants(file);
        names.retain(|(at, name)| !in_types.contains(at) && !variants.contains(name));
        let mut out = Vec::new();
        for (at, _) in names {
            let qualified = words(src, at as usize, 2).into_iter().next();
            let single = words(src, at as usize, 1).into_iter().next();
            for w in qualified.into_iter().chain(single) {
                let Some((of, s)) = self.find(file, w.text) else {
                    continue;
                };
                if matches!(src[w.end..].chars().next(), Some('{' | '.' | '(')) {
                    let ty = self.type_of(of, s, &mut Vec::new());
                    let ty = ty.and_then(|t| self.seen_from(file, of, w.text, &t));
                    let plain = |t: &String| t.chars().all(|c| is_word(c) || c == '.');
                    let written = ty.clone().filter(plain);
                    out.push(used(src, &w, ty, written));
                    break;
                }
            }
        }
        out
    }

    /// The variants of the enums of `file`: where one has a second name's name, the name means it.
    fn variants(&self, file: usize) -> HashSet<&'f str> {
        let decls = self.files[file].module.decls.iter();
        let enums = decls.filter_map(|d| match d {
            Decl::Enum(e) => Some(e),
            _ => None,
        });
        enums
            .flat_map(|e| e.variants.iter().map(|v| v.name.as_str()))
            .collect()
    }

    /// The second name `text` means in `file`, and the file that declares it.
    fn find(&self, file: usize, text: &str) -> Option<(usize, &'f SecondName)> {
        let (of, name, is_foreign) = match text.split_once('.') {
            None => (file, text, false),
            Some((module, name)) => (self.imported(file, module)?.target?, name, true),
        };
        let all = &self.files[of].module.second_names;
        let found = all.iter().find(|s| s.name == name)?;
        (found.is_pub || !is_foreign).then_some((of, found))
    }

    fn uses(&self, file: usize) -> impl Iterator<Item = &'f UseDecl> {
        let decls = self.files[file].module.decls.iter();
        decls.filter_map(|d| match d {
            Decl::Use(u) => Some(u),
            _ => None,
        })
    }

    fn imported(&self, file: usize, bound: &str) -> Option<&'f UseDecl> {
        self.uses(file).find(|u| u.bound().0 == bound)
    }

    /// The type `s` stands for as its own file writes it, without any second name. `None` if it
    /// cannot be written: a cycle, a type parameter, a name declared twice, `??T`.
    fn type_of(
        &self,
        file: usize,
        s: &'f SecondName,
        open: &mut Vec<(usize, u32)>,
    ) -> Option<String> {
        let File { module, src, .. } = &self.files[file];
        let same = |other: &&SecondName| other.name == s.name;
        let is_twice = module.second_names.iter().filter(same).count() > 1
            || (module.decls.iter()).any(|d| declares(d, &s.name) || has_parameter(d, &s.name));
        if is_twice || s.has_parameters || open.contains(&(file, s.start.offset)) {
            return None;
        }
        open.push((file, s.start.offset));
        let from = s.ty.pos.offset as usize;
        let mut out = String::new();
        let (mut done, mut complete) = (from, true);
        for w in words(src, from, idents_in(&s.ty.name)) {
            let Some((of, inner)) = self.find(file, w.text) else {
                continue;
            };
            let ty = self.type_of(of, inner, open);
            let ty = ty.and_then(|t| self.seen_from(file, of, w.text, &t));
            let Some(ty) = ty.and_then(|t| placed(&t, &w)) else {
                complete = false;
                break;
            };
            out.push_str(&src[done..w.at]);
            out.push_str(&ty);
            done = w.end;
        }
        open.pop();
        out.push_str(&src[done..(s.ty_end as usize).max(done)]);
        let plain = complete && !out.contains("//") && !out.contains("/*");
        plain.then(|| out.split_whitespace().collect::<Vec<_>>().join(" "))
    }

    /// `ty`, written in file `of`, as `file` writes it, which knows `of` by the module in front
    /// of `written`.
    fn seen_from(&self, file: usize, of: usize, written: &str, ty: &str) -> Option<String> {
        let Some((module, _)) = written.split_once('.') else {
            return Some(ty.to_string());
        };
        let mut out = String::new();
        let mut done = 0;
        for w in words(ty, 0, usize::MAX) {
            let name = match w.text.split_once('.') {
                Some((bound, name)) => {
                    let path = &self.imported(of, bound)?.path;
                    let here = self.uses(file).find(|u| u.path == *path)?;
                    format!("{}.{name}", here.bound().0)
                }
                None if self.files[of]
                    .module
                    .decls
                    .iter()
                    .any(|d| declares(d, w.text)) =>
                {
                    let is_public = self.files[of].module.public.contains(w.text);
                    is_public.then(|| format!("{module}.{}", w.text))?
                }
                None => w.text.to_string(),
            };
            out.push_str(&ty[done..w.at]);
            out.push_str(&name);
            done = w.end;
        }
        out.push_str(&ty[done..]);
        Some(out)
    }
}

fn used(src: &str, w: &Word, ty: Option<String>, written: Option<String>) -> Diag {
    let name = w.text;
    let line_start = src[..w.at].rfind('\n').map_or(0, |k| k + 1);
    let pos = Pos {
        offset: w.at as u32,
        line: src[..w.at].matches('\n').count() as u32 + 1,
        col: src[line_start..w.at].chars().count() as u32 + 1,
    };
    let msg = match &ty {
        Some(t) => format!("`{name}` is only a second name for `{t}`"),
        None => format!("`{name}` is only a second name for another type"),
    };
    let d = Diag::new(USED, pos, msg);
    match (written, ty) {
        (Some(text), _) => d
            .hint(format!("write {text}"))
            .fix(w.at as u32, w.end as u32, text),
        (None, Some(t)) => d.hint(format!(
            "{t} cannot stand here; declare a struct with a field of this type, or change the type"
        )),
        (None, None) => d.hint("write the type itself"),
    }
}

/// `int a { … }` for `Op(int a) { … }`, where `Op` is a function type: no literal can name that
/// one as its return type.
fn short_literal(src: &str, w: &Word, ty: Option<&str>) -> Option<String> {
    let parameters = src[w.end..].strip_prefix('(')?;
    let behind = behind_bracket(&src[w.end..]);
    if !behind.trim_start_matches(' ').starts_with('{') || shape(ty?) != Shape::Function {
        return None;
    }
    let parameters = &parameters[..parameters.len() - behind.len() - 1];
    Some(match parameters {
        "" => "() { … }".to_string(),
        _ => format!("{parameters} {{ … }}"),
    })
}

fn declares(d: &Decl, name: &str) -> bool {
    match d {
        Decl::Struct(s) => s.name == name,
        Decl::Enum(e) => e.name == name,
        _ => false,
    }
}

fn has_parameter(d: &Decl, name: &str) -> bool {
    let parameters = match d {
        Decl::Struct(s) => &s.tparams,
        Decl::Enum(e) => &e.tparams,
        Decl::Func(f) => &f.tparams,
        _ => return false,
    };
    parameters.iter().any(|t| t.name == name)
}

/// Offset and text of every name that does not stand behind a `.`, those inside `"{…}"` too.
fn names_in<'t>(toks: &'t [Token], out: &mut Vec<(u32, &'t str)>) {
    for (k, t) in toks.iter().enumerate() {
        match &t.tok {
            Tok::Ident(name) if k == 0 || toks[k - 1].tok != Tok::Op(".") => {
                out.push((t.pos.offset, name))
            }
            Tok::Str(parts) => parts.iter().for_each(|part| match part {
                StrPart::Expr(inner) | StrPart::Fmt(inner, _) => names_in(inner, out),
                StrPart::Lit(_) => {}
            }),
            _ => {}
        }
    }
}

/// The type `ty` in the place of a name, in parentheses where it needs them; `None` where no
/// type of this shape can stand (`??T`, `T|E|F`).
fn placed(ty: &str, at: &Word) -> Option<String> {
    let shape = shape(ty);
    let binds = matches!(shape, Shape::Result | Shape::Function);
    let fits = match at.before {
        Some('?') => shape != Shape::Optional,
        Some('|') => shape == Shape::Other,
        Some(']') => true,
        _ => at.after != Some('|') || !binds,
    };
    let is_inner = at.is_key || matches!(at.before, Some('?' | ']'));
    fits.then(|| match binds && is_inner {
        true => format!("({ty})"),
        false => ty.to_string(),
    })
}

/// What binds weakest in `ty`: `?int|str` is a result, `?int(int)` a function.
fn shape(ty: &str) -> Shape {
    let rest = behind_element(ty);
    let mut shape = match ty.starts_with('?') {
        true => Shape::Optional,
        false => Shape::Other,
    };
    let mut depth = 0;
    for c in rest.chars() {
        match c {
            '(' if depth == 0 => shape = Shape::Function,
            '|' if depth == 0 => shape = Shape::Result,
            _ => {}
        }
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
    }
    shape
}

/// `ty` without its first part, which is a name with its arguments, a type in parentheses, or
/// `?`, `[]` and `map[K]` with such a part behind them.
fn behind_element(ty: &str) -> &str {
    let ty = ty.trim_start();
    if let Some(inner) = ty.strip_prefix('?') {
        return behind_element(inner);
    }
    if ty.starts_with(['[', '(']) {
        let rest = behind_bracket(ty);
        return match ty.starts_with('[') {
            true => behind_element(rest),
            false => rest,
        };
    }
    let name_end = ty.find(|c| !is_word(c) && c != '.').unwrap_or(ty.len());
    let (name, rest) = ty.split_at(name_end);
    match (name, rest.starts_with('[')) {
        ("map", true) => behind_element(behind_bracket(rest)),
        (_, true) => behind_bracket(rest),
        _ => rest,
    }
}

fn behind_bracket(ty: &str) -> &str {
    let mut depth = 0;
    for (k, c) in ty.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return &ty[k + c.len_utf8()..];
        }
    }
    ""
}

/// The line of a declaration; a comment behind it stays.
fn removed(src: &str, from: usize, to: usize) -> (usize, usize) {
    let rest = &src[to..];
    let blanks = rest.len() - rest.trim_start_matches([' ', '\t', '\r']).len();
    let is_whole = rest[blanks..].starts_with('\n');
    (from, to + blanks + usize::from(is_whole))
}

/// Of the two empty lines around removed declarations one goes too, as do those at the top.
fn take_empty_lines(src: &str, declared: &mut [Diag]) {
    let mut end_of_first = 0;
    for fix in declared.iter_mut().filter_map(|d| d.fix.as_mut()) {
        let (from, to) = (fix.offset as usize, fix.end as usize);
        let is_first = from == end_of_first || src[..from].ends_with("\n\n");
        if !is_first || !src[..to].ends_with('\n') {
            continue;
        }
        end_of_first = to + usize::from(src[to..].starts_with('\n'));
        fix.end = end_of_first as u32;
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn idents_in(ty: &str) -> usize {
    let starts = |w: &&str| w.starts_with(|c: char| c.is_alphabetic() || c == '_');
    ty.split(|c| !is_word(c)).filter(starts).count()
}

/// The names of the type at `from`, which has `most` parts of names (`geo.Point` has two).
fn words(src: &str, from: usize, most: usize) -> Vec<Word<'_>> {
    let mut out: Vec<Word> = Vec::new();
    let (mut at, mut left, mut last) = (from, most, None);
    while let Some(c) = src[at..].chars().next() {
        let rest = &src[at..];
        if rest.starts_with("//") {
            at += rest.find('\n').unwrap_or(rest.len());
            continue;
        }
        if c.is_whitespace() {
            at += c.len_utf8();
            continue;
        }
        // the old sign of `T|E`
        let c = if c == '!' { '|' } else { c };
        if let Some(w) = out.last_mut().filter(|w| w.after.is_none()) {
            w.after = Some(c);
        }
        if left == 0 {
            break;
        }
        let end = at + rest.find(|c| !is_word(c)).unwrap_or(rest.len());
        if !is_word(c) || c.is_numeric() {
            at = end.max(at + c.len_utf8());
            last = Some(c);
            continue;
        }
        left -= 1;
        let is_key = last == Some('[') && out.last().is_some_and(|w| w.text == "map");
        match out
            .last_mut()
            .filter(|w| last == Some('.') && src[w.at..at].ends_with('.'))
        {
            Some(w) => {
                w.text = &src[w.at..end];
                w.end = end;
                w.after = None;
            }
            None => out.push(Word {
                text: &src[at..end],
                at,
                end,
                before: last,
                after: None,
                is_key,
            }),
        }
        last = Some('a');
        at = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_type_gets_parentheses_only_where_a_neighbour_would_bind_into_it() {
        for (ty, place, want) in [
            ("int(int)", "?N", Some("(int(int))")),
            ("int(int)", "[]N", Some("(int(int))")),
            ("int(int)", "map[N]str", Some("(int(int))")),
            ("int(int)", "map[str]N", Some("(int(int))")),
            ("int(int)", "Box[N]", Some("int(int)")),
            ("int(int)", "N(str)", Some("int(int)")),
            ("map[str](int(int))", "[]N", Some("map[str](int(int))")),
            ("Box[int](int)", "[]N", Some("(Box[int](int))")),
            ("?int(int)", "?N", Some("(?int(int))")),
            ("int|str", "[]N", Some("(int|str)")),
            ("int|str", "map[N]str", Some("(int|str)")),
            ("?int", "map[N]str", Some("?int")),
            ("?int", "[]N|str", Some("?int")),
            ("?int", "N|str", Some("?int")),
            ("?int", "?N", None),
            ("?(int(int))", "?N", None),
            ("int|str", "N|str", None),
            ("int(int)", "N|str", None),
            ("int(int)", "N!str", None),
            ("int|str", "int!N", None),
            ("?int", "int|N", None),
            ("[](int|str)", "int|N", Some("[](int|str)")),
        ] {
            let all = words(place, 0, usize::MAX);
            let at = all.iter().find(|w| w.text == "N").unwrap();
            assert_eq!(placed(ty, at).as_deref(), want, "{ty} in {place}");
        }
    }
}
