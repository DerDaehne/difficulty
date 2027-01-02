//! Examples: `// worth(3, 2.5) == 7.5` directly above a function is checked by `dif test` (R18).

use std::collections::HashMap;

use crate::ast::{Decl, Func, Module, TestDecl};
use crate::diag::{Diag, Pos};
use crate::files::Files;
use crate::lexer::{self, StrPart, Tok, Token};
use crate::{parser, std_text};

const FORM: &str = "R18.example_form";
const PLACE: &str = "R18.example_place";
const FUNCTION: &str = "R18.example_function";

/// Operators that make a second comparison out of the value.
const MORE: &[&str] = &["==", "!=", "<", ">", "<=", ">=", "&&", "||"];

const ONLY: &str = "an example is one call, `==` and one value; anything more belongs in a `test`";

/// A line that is an example, without its `//`.
pub(crate) struct Example {
    pub text: String,
    /// Where the function it shows is declared (its name).
    pub of: Pos,
    is_method: bool,
    toks: Vec<Token>,
}

impl Example {
    /// As another file writes it: `fs.join(…) == …`. A method stays as it is.
    pub(crate) fn qualified(&self, module: &str) -> String {
        match self.is_method {
            true => self.text.clone(),
            false => format!("{module}.{}", self.text),
        }
    }

    /// With the function named as in a call, where `geo.area` may be `area` or `g.area`.
    fn named_as(&self, written: &str) -> String {
        match written.rsplit_once('.') {
            Some((module, _)) => self.qualified(module),
            None => self.text.clone(),
        }
    }
}

impl TestDecl {
    /// Made from an example: no word `test` stands in front of its name.
    pub(crate) fn is_example(&self) -> bool {
        self.pos == self.name_pos
    }
}

/// The text of a `//` line, and where it starts.
struct Line<'a> {
    text: &'a str,
    pos: Pos,
    /// The `//` is the first thing in its line.
    at_edge: bool,
}

/// A call at the start of a line; `close` is none if its bracket stays open.
struct Call<'t> {
    name: &'t str,
    /// The tokens before the name: a receiver or a module, with its `.`.
    before: usize,
    close: Option<usize>,
}

/// The examples of a module in source order, and the lines that start like one but are none.
pub(crate) fn find(src: &str, module: &Module) -> (Vec<Example>, Vec<Diag>) {
    let functions: Vec<&Func> = (module.decls.iter())
        .filter_map(|d| match d {
            Decl::Func(f) => Some(f),
            _ => None,
        })
        .collect();
    let by_line: HashMap<u32, &Func> = functions.iter().map(|f| (f.ret.pos.line, *f)).collect();
    let (mut found, mut wrong) = (Vec::new(), Vec::new());
    for block in comment_blocks(src) {
        let below = block.last().map_or(0, |l| l.pos.line + 1);
        let owner = by_line.get(&below).copied();
        for (k, line) in block.iter().enumerate() {
            let read = match owner {
                Some(f) => of_function(line, &block[k + 1..], f),
                None => elsewhere(line, &functions),
            };
            match read {
                Some(Ok(example)) => found.push(example),
                Some(Err(d)) => wrong.push(d),
                None => {}
            }
        }
    }
    (found, wrong)
}

/// The `//` lines of `src` that stand alone, line after line.
fn comment_blocks(src: &str) -> Vec<Vec<Line<'_>>> {
    let mut blocks: Vec<Vec<Line>> = Vec::new();
    let (mut line, mut counted) = (1, 0);
    for (from, to) in lexer::comments(src) {
        line += src[counted..from].matches('\n').count() as u32;
        counted = from;
        let start = src[..from].rfind('\n').map_or(0, |k| k + 1);
        let Some(text) = src[from..to].strip_prefix("//") else {
            continue;
        };
        if !src[start..from].trim().is_empty() {
            continue;
        }
        let trimmed = text.trim_start();
        let at = to - trimmed.len();
        let pos = Pos {
            line,
            col: src[start..at].chars().count() as u32 + 1,
            offset: at as u32,
        };
        let next = Line {
            text: trimmed.trim_end(),
            pos,
            at_edge: start == from,
        };
        match blocks.last_mut() {
            Some(b) if b.last().is_some_and(|l| l.pos.line + 1 == line) => b.push(next),
            _ => blocks.push(vec![next]),
        }
    }
    blocks
}

/// A line above `f`. Text stays text: only what reads like an example can be a wrong one.
fn of_function(line: &Line, below: &[Line], f: &Func) -> Option<Result<Example, Diag>> {
    let (toks, lexical) = tokens(line);
    let calls = calls(&toks);
    let is_own = |c: &&Call| c.name == f.name && (c.before > 0) == f.recv.is_some();
    let Some(call) = calls.iter().find(is_own) else {
        return of_another(line, &toks, calls.last()?, f).map(Err);
    };
    let behind = call.close.map(|k| toks.get(k + 1).map(|t| &t.tok));
    let wrong = |at: Pos, msg: String, hint: &str| Some(Err(Diag::new(FORM, at, msg).hint(hint)));
    match behind {
        Some(Some(Tok::Op("=="))) => {}
        Some(Some(Tok::Op("="))) => {
            let at = toks[call.close? + 1].pos;
            let msg = format!("this example of `{}` has `=` where `==` belongs", f.name);
            return wrong(at, msg, "write `==` between the call and the value");
        }
        Some(Some(_)) if is_comparison(line.text) => {
            let msg = format!("this example goes on behind the call of `{}`", f.name);
            return wrong(toks[call.close? + 1].pos, msg, ONLY);
        }
        None if line.text.contains("==") => {
            let msg = format!("the `(` of this example of `{}` is never closed", f.name);
            return wrong(line.pos, msg, ONLY);
        }
        None | Some(None) if goes_on(line, below) => {
            let msg = format!("this example of `{}` spans more than one line", f.name);
            return wrong(line.pos, msg, "write it in one line, or write a `test`");
        }
        _ => return None,
    }
    let fault = lexical.into_iter().next();
    let fault = fault.or_else(|| wrong_value(&toks, call.close? + 1, f));
    if let Some(d) = fault.or_else(|| unfit(f, line.pos)) {
        return Some(Err(d));
    }
    let end = toks.last()?.end - line.pos.offset;
    Some(Ok(Example {
        text: line.text[..end as usize].to_string(),
        of: f.pos,
        is_method: f.recv.is_some(),
        toks,
    }))
}

/// What is wrong behind the `==` at `equal`.
fn wrong_value(toks: &[Token], equal: usize, f: &Func) -> Option<Diag> {
    if toks.len() == equal + 1 {
        let msg = format!("this example of `{}` has no value behind `==`", f.name);
        return Some(Diag::new(FORM, toks[equal].pos, msg).hint("write the value the call gives"));
    }
    let more = at_top(&toks[equal + 1..], MORE)?;
    let msg = format!("this example of `{}` has more than one comparison", f.name);
    Some(Diag::new(FORM, toks[equal + 1 + more].pos, msg).hint(ONLY))
}

/// A function that no call in one line can show.
fn unfit(f: &Func, at: Pos) -> Option<Diag> {
    let name = &f.name;
    let msg = if f.ret.name == "void" {
        format!("`{name}` gives no value, so an example cannot compare one")
    } else if f.mut_self.is_some() || f.params.iter().any(|p| p.mut_pos.is_some()) {
        format!("`{name}` changes a variable, and an example has none")
    } else {
        return None;
    };
    Some(Diag::new(FUNCTION, at, msg).hint("write a `test`"))
}

/// A whole example above `f` that calls something else, as after a new name for `f`.
fn of_another(line: &Line, toks: &[Token], call: &Call, f: &Func) -> Option<Diag> {
    let starts_with_type = matches!((&toks[0].tok, &f.recv),
        (Tok::Ident(n), Some(r)) if r.name.split('[').next() == Some(n));
    let alike = call.before == 0 || call.name == f.name || starts_with_type;
    if !alike || !is_whole(line, toks, call) {
        return None;
    }
    let (name, called) = (&f.name, call.name);
    let (msg, hint) = match &f.recv {
        Some(r) if called == name => (
            format!("this example calls `{name}` without a value in front of it"),
            format!(
                "`{name}` is a method: put a value of the type {} in front",
                r.name
            ),
        ),
        None if called == name => (
            format!("this example calls `{name}` on a value or a module"),
            format!("write `{name}(…)`, as in the file itself"),
        ),
        _ => (
            format!("this example calls `{called}`, but stands above `{name}`"),
            format!("an example calls the function below it: `{name}(…)`"),
        ),
    };
    Some(Diag::new(PLACE, line.pos, msg).hint(hint))
}

/// A whole example that stands above no function, though its function is in this file.
fn elsewhere(line: &Line, functions: &[&Func]) -> Option<Result<Example, Diag>> {
    if !line.at_edge {
        return None;
    }
    let (toks, _) = tokens(line);
    let calls = calls(&toks);
    let call = calls.last()?;
    let of = |f: &&&Func| f.name == call.name && f.recv.is_some() == (call.before > 0);
    let f = functions.iter().find(of)?;
    if !is_whole(line, &toks, call) {
        return None;
    }
    let msg = format!("this example does not stand directly above `{}`", f.name);
    let hint = format!("move it into the comment right above `{}`", f.name);
    Some(Err(Diag::new(PLACE, line.pos, msg).hint(hint)))
}

/// The messages about a wrong call get the first example of the function.
pub(crate) fn show(files: &Files, diags: &mut [Diag]) {
    let mut known: HashMap<usize, Vec<Example>> = HashMap::new();
    for d in diags {
        let Some(called) = d.example.take() else {
            continue;
        };
        let k = files.of_offset(called.of);
        let examples = known.entry(k).or_insert_with(|| {
            let src = files.text(k);
            let (toks, lexical) = lexer::lex(src);
            find(src, &parser::parse(src, &toks, &lexical).0).0
        });
        let at = called.of - files.start(k).offset;
        let example = examples.iter().find(|e| e.of.offset == at);
        d.example = example.map(|e| {
            let code = e.named_as(&called.code);
            Box::new(crate::diag::Example { code, ..*called })
        });
    }
}

fn tokens(line: &Line) -> (Vec<Token>, Vec<Diag>) {
    let (mut toks, diags) = lexer::lex_at(line.text, line.pos);
    toks.retain(|t| !matches!(t.tok, Tok::Nl | Tok::Eof));
    (toks, diags)
}

/// The calls a line starts with: `worth(…)`, `zero[int](…)`, `Point{x: 1}.len(…)`. Their parts
/// follow each other without a space, as in no sentence.
fn calls(toks: &[Token]) -> Vec<Call<'_>> {
    let mut k = 0;
    let mut calls = Vec::new();
    while let Some(t) = toks.get(k) {
        let joined = k == 0 || toks[k - 1].end == t.pos.offset;
        let name = match (&t.tok, k.checked_sub(1).map(|p| &toks[p].tok)) {
            (Tok::Op("(" | "["), Some(Tok::Ident(n))) => Some((n, k - 1)),
            _ => None,
        };
        if !joined && name.is_none() {
            break;
        }
        match t.tok {
            Tok::Op("(" | "[" | "{") => {
                let close = closing(toks, k);
                let typed = close.filter(|&c| {
                    t.tok == Tok::Op("[") && toks.get(c + 1).is_some_and(|n| n.tok == Tok::Op("("))
                });
                let close = typed.map_or(close, |c| closing(toks, c + 1));
                if t.tok == Tok::Op("(") || typed.is_some() {
                    calls.extend(name.map(|(name, before)| Call {
                        name,
                        before,
                        close,
                    }));
                }
                let Some(close) = close else { break };
                k = close;
            }
            Tok::Op(".") => {}
            Tok::Op(_) => break,
            _ => {}
        }
        k += 1;
    }
    calls
}

/// The bracket that closes the one at `open`.
fn closing(toks: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0;
    for (k, t) in toks.iter().enumerate().skip(open) {
        depth += nesting(t);
        if depth == 0 {
            return Some(k);
        }
    }
    None
}

fn nesting(t: &Token) -> i32 {
    match t.tok {
        Tok::Op("(" | "[" | "{") => 1,
        Tok::Op(")" | "]" | "}") => -1,
        _ => 0,
    }
}

/// The first of `ops` outside all brackets.
fn at_top(toks: &[Token], ops: &[&str]) -> Option<usize> {
    let mut depth = 0;
    toks.iter().position(|t| {
        depth += nesting(t);
        depth == 0 && matches!(t.tok, Tok::Op(o) if ops.contains(&o))
    })
}

/// `call == value` and nothing else.
fn is_whole(line: &Line, toks: &[Token], call: &Call) -> bool {
    let behind = call.close.and_then(|k| toks.get(k + 1));
    behind.is_some_and(|t| t.tok == Tok::Op("==")) && is_comparison(line.text)
}

/// Is the whole line code that compares with `==`? No sentence is.
fn is_comparison(text: &str) -> bool {
    let code = format!("test \"example\" {{\n\tassert({text}\n)\n}}\n");
    let (toks, lexical) = lexer::lex(&code);
    lexical.is_empty()
        && at_top(&lexer::lex(text).0, &["=="]).is_some()
        && parser::parse(&code, &toks, &lexical).1.is_empty()
}

/// Does the line become an example with the lines below it?
fn goes_on(line: &Line, below: &[Line]) -> bool {
    let mut text = line.text.to_string();
    below.iter().any(|next| {
        text = format!("{text} {}", next.text);
        is_comparison(&text)
    })
}

/// `test "<text>" { assert(<text>) }` for each example, for the parser. It stands behind the
/// code of the file; `in_order` puts it in its place.
pub(crate) fn append(toks: &mut Vec<Token>, examples: Vec<Example>) {
    let end = toks.pop();
    for example in examples {
        let from = example.toks.first().map_or(example.of, |t| t.pos);
        let last = example
            .toks
            .last()
            .map_or((from, from.offset), |t| (t.pos, t.end));
        let at = |pos: Pos, end: u32| move |tok: Tok| Token { tok, pos, end };
        let (before, behind) = (at(from, from.offset), at(last.0, last.1));
        let name = Tok::Str(vec![StrPart::Lit(example.text)]);
        let head = [Tok::Nl, Tok::Kw("test"), name, Tok::Op("{")];
        let assert = [Tok::Ident("assert".into()), Tok::Op("(")];
        toks.extend(head.into_iter().chain(assert).map(before));
        toks.extend(example.toks);
        toks.extend([Tok::Op(")"), Tok::Op("}"), Tok::Nl].map(behind));
    }
    toks.extend(end);
}

pub(crate) fn in_order(module: &mut Module) {
    module.decls.sort_by_key(std_text::start);
}

/// Says of a message inside a comment that it is about an example; the others stay. A comment
/// is changed by hand only.
pub(crate) fn tell(d: Diag, src: &str) -> Diag {
    let at = d.pos.offset as usize;
    let start = src[..at].rfind('\n').map_or(0, |k| k + 1);
    let before = src[start..at].trim_start().strip_prefix("//");
    let Some(before) = before.filter(|b| !b.starts_with('/') && d.code() != "R18") else {
        return d;
    };
    let is_over = lexer::lex(before).0.iter().map(nesting).sum::<i32>() == 0;
    let (msg, hint) = match d.msg.strip_prefix("expected `)`, ") {
        Some(found) if is_over => (
            format!("expected the end of this example, {found}"),
            Some("end the line behind the value; a sentence starts with another word".to_string()),
        ),
        _ => (format!("this example does not compile: {}", d.msg), d.hint),
    };
    // a hint that rewrites the line shows the example, not the comment
    let text = before.trim_start();
    let slashes = &src[start..at - text.len()];
    let hint = hint.map(|h| h.replace(slashes.trim_start(), ""));
    Diag {
        msg,
        hint: Some(hint.unwrap_or_else(|| ONLY.to_string())),
        fix: None,
        example: None,
        ..d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_line_of_the_standard_library_is_a_broken_example() {
        for (name, src) in std_text::TEXTS {
            let (_, wrong) = find(src, &std_text::parsed(name, src));
            assert!(wrong.is_empty(), "std.{name}: {wrong:?}");
        }
    }
}
