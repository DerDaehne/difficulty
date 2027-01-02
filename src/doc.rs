//! What `dif doc` knows: the built-in types and functions (`built_in.txt`) and the modules of the
//! standard library (the public declarations in `std/*.dif` with the comments above them).

use crate::ast::{Decl, Module};
use crate::checker::{closest, Num};
use crate::lexer::{self, Tok, Token};
use crate::{example, std_text};

/// A section per type or module, `== name`; blocks between empty lines: a comment and the
/// declarations it is about. `N` stands for each whole number type.
const BUILT_IN: &str = include_str!("built_in.txt");

/// Does a built-in type have a method of this name?
pub(crate) fn is_method(name: &str) -> bool {
    BUILT_IN.contains(&format!(".{name}("))
}

/// Does a list or map have a method of this name that takes `mut self`?
pub(crate) fn changes_self(method: &str) -> bool {
    BUILT_IN.contains(&format!(".{method}(mut self"))
}

/// A built-in type, a module, or the functions that need no `use`.
pub struct Page {
    pub name: String,
    pub is_module: bool,
    pub about: Vec<String>,
    pub example: Vec<String>,
    pub groups: Vec<Group>,
}

/// Declarations that share one comment.
pub struct Group {
    pub about: Vec<String>,
    pub entries: Vec<Entry>,
}

pub struct Entry {
    /// The type before the dot of a method.
    pub of: Option<String>,
    pub name: String,
    /// A function without its body, any other declaration whole; without `pub`.
    pub signature: String,
}

/// A whole page, or the groups of it that hold the name.
pub struct Found {
    pub page: Page,
    pub is_whole: bool,
}

impl Entry {
    fn full_name(&self) -> String {
        match &self.of {
            Some(of) => format!("{of}.{}", self.name),
            None => self.name.clone(),
        }
    }

    /// `at`, `Value.at`, or `Value` for the type and all its methods.
    fn is_named(&self, name: &str) -> bool {
        self.name == name || self.of.as_deref() == Some(name) || self.full_name() == name
    }
}

impl Page {
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.groups.iter().flat_map(|g| &g.entries)
    }

    fn only(mut self, name: &str) -> Option<Page> {
        self.groups
            .retain(|g| g.entries.iter().any(|e| e.is_named(name)));
        (!self.groups.is_empty()).then_some(self)
    }

    /// The page of all whole numbers as the one of `number`.
    fn for_number(mut self, number: &str) -> Page {
        for entry in self.groups.iter_mut().flat_map(|g| &mut g.entries) {
            entry.signature = with_word(&entry.signature, "N", number);
            entry.name = with_word(&entry.name, "N", number);
            entry.of = entry.of.as_ref().map(|_| number.to_string());
        }
        self.name = number.to_string();
        self
    }
}

/// Every page: the built-in ones, then the modules by name.
pub fn pages() -> Vec<Page> {
    let mut pages: Vec<Page> = BUILT_IN.split("== ").skip(1).map(built_in_page).collect();
    for (name, src) in std_text::TEXTS {
        let module = std_text::parsed(name, src);
        let (about, example) = introduction(src);
        let groups = public_groups(name, src, &module);
        match pages.iter_mut().find(|p| p.name == *name) {
            Some(page) => {
                (page.about, page.example) = (about, example);
                page.groups.extend(groups);
            }
            None => pages.push(Page {
                name: name.to_string(),
                is_module: true,
                about,
                example,
                groups,
            }),
        }
    }
    pages.sort_by_key(|p| p.is_module.then(|| p.name.clone()));
    pages
}

fn built_in_page(section: &str) -> Page {
    let (name, text) = section.split_once('\n').unwrap_or((section, ""));
    let is_module = crate::checker::STD_MODULES.contains(&name);
    let (about, example) = introduction(text);
    let blocks = text.trim_end().split("\n\n").map(built_in_group);
    Page {
        name: name.to_string(),
        is_module,
        about,
        example,
        groups: blocks.filter(|g| !g.entries.is_empty()).collect(),
    }
}

fn built_in_group(block: &str) -> Group {
    let (comment, code): (Vec<&str>, Vec<&str>) = block.lines().partition(|l| is_comment(l));
    let declarations = match code.first() {
        Some(first) if first.ends_with('{') => vec![code.join("\n")],
        _ => code.iter().map(|line| line.to_string()).collect(),
    };
    Group {
        about: comment.into_iter().map(without_slashes).collect(),
        entries: declarations.into_iter().map(built_in_entry).collect(),
    }
}

/// The name of a built-in function is the last word before its parameters.
fn built_in_entry(signature: String) -> Entry {
    // in `[](str|io.Err) lines()` the first `(` belongs to the result
    let result = if signature.starts_with("[](") { 3 } else { 0 };
    let end = signature[result..].find(['(', '{']);
    let head = &signature[..end.map_or(signature.len(), |k| result + k)];
    let word = head.split_whitespace().last().unwrap_or_default();
    let (of, name) = match word.rsplit_once('.') {
        Some((of, name)) => (Some(of.to_string()), name),
        None => (None, word),
    };
    let name = name.split('[').next().unwrap_or_default().to_string();
    Entry {
        of,
        name,
        signature,
    }
}

fn is_comment(line: &str) -> bool {
    line.starts_with("//")
}

fn without_slashes(line: &str) -> String {
    let text = line.trim_start_matches('/');
    text.strip_prefix(' ').unwrap_or(text).to_string()
}

/// The comment at the top of a file, its text and the example in it.
fn introduction(src: &str) -> (Vec<String>, Vec<String>) {
    let lines = src.lines().take_while(|l| is_comment(l));
    let lines: Vec<String> = lines.map(without_slashes).collect();
    let fence = lines.iter().position(|l| l == "```dif");
    let (about, example) = lines.split_at(fence.unwrap_or(lines.len()));
    let mut about = about.to_vec();
    about.pop_if(|last| last.is_empty());
    let example = example.iter().filter(|l| !l.starts_with("```"));
    (about, example.cloned().collect())
}

fn public_groups(name: &str, src: &str, module: &Module) -> Vec<Group> {
    let (toks, _) = lexer::lex(src);
    let mut groups: Vec<Group> = Vec::new();
    let mut last_end = 0;
    let (examples, _) = example::find(src, module);
    let examples: Vec<_> = examples
        .iter()
        .map(|e| (e.text.as_str(), e.qualified(name)))
        .collect();
    for decl in &module.decls {
        let Some((of, name)) = public_name(decl, module) else {
            continue;
        };
        let start = std_text::start(decl) as usize;
        let start = src[..start].rfind('\n').map_or(0, |k| k + 1);
        let end = signature_end(&toks, start, matches!(decl, Decl::Func(_)));
        let signature = src[start..end].trim_start_matches("pub ").to_string();
        let entry = Entry {
            of,
            name,
            signature,
        };
        let goes_on = src[last_end..start] == *"\n";
        last_end = end;
        match groups.last_mut() {
            Some(group) if goes_on => group.entries.push(entry),
            _ => groups.push(Group {
                about: with_examples(comment_above(&src[..start]), &examples),
                entries: vec![entry],
            }),
        }
    }
    groups
}

/// A method is as public as its type.
fn public_name(decl: &Decl, module: &Module) -> Option<(Option<String>, String)> {
    let (of, name) = match decl {
        Decl::Func(f) => (f.recv.as_ref().map(|r| r.name.clone()), &f.name),
        Decl::Const(v) => (None, &v.name),
        Decl::Struct(s) => (None, &s.name),
        Decl::Enum(e) => (None, &e.name),
        Decl::Test(_) | Decl::Use(_) => return None,
    };
    let is_public = module.public.contains(of.as_ref().unwrap_or(name));
    is_public.then(|| (of, name.clone()))
}

/// The end of the declaration at `start`; of a function the end of its parameters.
fn signature_end(toks: &[Token], start: usize, is_function: bool) -> usize {
    let mut depth = 0;
    let mut end = start;
    for t in toks.iter().filter(|t| t.pos.offset as usize >= start) {
        match t.tok {
            Tok::Op("{" | ":") if is_function && depth == 0 => break,
            Tok::Nl if depth == 0 => break,
            Tok::Op("(" | "[" | "{") => depth += 1,
            Tok::Op(")" | "]" | "}") => depth -= 1,
            _ => {}
        }
        end = t.end as usize;
    }
    end
}

fn comment_above(src: &str) -> Vec<String> {
    let lines = src.lines().rev().take_while(|l| is_comment(l));
    let mut about: Vec<String> = lines.map(without_slashes).collect();
    about.reverse();
    about
}

/// Each example as code: below the text, and with the name a program calls.
fn with_examples(about: Vec<String>, examples: &[(&str, String)]) -> Vec<String> {
    let mut shown: Vec<String> = Vec::new();
    for line in about {
        let Some((_, code)) = examples.iter().find(|(text, _)| line.trim() == *text) else {
            shown.push(line);
            continue;
        };
        if shown
            .last()
            .is_some_and(|l| !l.is_empty() && !l.starts_with("    "))
        {
            shown.push(String::new());
        }
        shown.push(format!("    {code}"));
    }
    shown
}

fn with_word(text: &str, word: &str, new: &str) -> String {
    let words = text.split_inclusive(|c: char| !c.is_alphanumeric());
    let changed = words.map(|w| match w.strip_prefix(word) {
        Some(rest) if !rest.starts_with(char::is_alphanumeric) => format!("{new}{rest}"),
        _ => w.to_string(),
    });
    changed.collect()
}

/// The page or the declarations of a name as it is written in a program (`json`, `std.json`,
/// `json.decode`, `str.split`, `print`), or what is wrong with it.
pub fn find(asked: &str) -> Result<Found, String> {
    let name = asked.strip_prefix("std.").unwrap_or(asked);
    let name = name.replace("[]T", "list").replace("map[K]V", "map");
    if let Some(page) = page_named(&name) {
        let is_whole = true;
        return Ok(Found { page, is_whole });
    }
    let (page, rest) = name.split_once('.').unwrap_or(("functions", &name));
    let found = page_named(page).and_then(|page| page.only(rest));
    let found = found.map(|page| Found {
        page,
        is_whole: false,
    });
    found.ok_or_else(|| unknown(asked, &name))
}

fn page_named(name: &str) -> Option<Page> {
    let is_number = Num::from_name(name).is_some_and(|n| n != Num::F64);
    if name == "int" || is_number {
        return page_named_exactly("int").map(|p| p.for_number(name));
    }
    page_named_exactly(name)
}

fn page_named_exactly(name: &str) -> Option<Page> {
    pages().into_iter().find(|p| p.name == name)
}

fn unknown(asked: &str, name: &str) -> String {
    let (page, rest) = name.split_once('.').unwrap_or(("", name));
    if let Some(found) = page_named(page) {
        let full: Vec<String> = found.entries().map(Entry::full_name).collect();
        let short = found.entries().map(|e| e.name.as_str());
        let known: Vec<&str> = full.iter().map(String::as_str).chain(short).collect();
        let near = nearest(rest, &known);
        let way_out = match near {
            Some(near) => format!("did you mean `{page}.{near}`?"),
            None => format!("`dif doc {page}` shows all of it"),
        };
        return format!("`{page}` has no `{rest}`; {way_out}");
    }
    let way_out = match similar(name) {
        Some(near) => format!("did you mean {near}?"),
        None => "`dif doc` lists what there is".to_string(),
    };
    format!("there is no `{asked}`; {way_out}")
}

/// Where a name without its module or type belongs, else the name that is written almost so.
fn similar(name: &str) -> Option<String> {
    let mut known = Vec::new();
    let mut owners = Vec::new();
    for page in pages() {
        for entry in page.entries() {
            let is_function = page.name == "functions";
            let full = match is_function {
                true => entry.name.clone(),
                false => format!("{}.{}", page.name, entry.name),
            };
            if entry.name == name && !owners.contains(&full) {
                owners.push(full.clone());
            }
            known.push(full);
        }
        known.push(page.name);
    }
    if !owners.is_empty() {
        let owners: Vec<String> = owners.iter().map(|o| format!("`{o}`")).collect();
        return Some(owners.join(" or "));
    }
    let known: Vec<&str> = known.iter().map(String::as_str).collect();
    nearest(name, &known).map(|near| format!("`{near}`"))
}

/// `closest` is careful with names of three letters, a program has names of its own. Where every name
/// is known, so one slip is enough for a suggestion at any length.
pub(crate) fn nearest<'b>(name: &str, known: &[&'b str]) -> Option<&'b str> {
    let one_slip = known.iter().find(|k| is_one_slip(name, k));
    one_slip
        .copied()
        .or_else(|| closest(name, known.iter().copied()))
}

/// Is one letter missing, added or changed, or are two neighbours swapped?
fn is_one_slip(a: &str, b: &str) -> bool {
    let (mut a, mut b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let same_start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    a.drain(..same_start);
    b.drain(..same_start);
    while a.last().is_some() && a.last() == b.last() {
        a.pop();
        b.pop();
    }
    match (&a[..], &b[..]) {
        ([a1, a2], [b1, b2]) => (a1, a2) == (b2, b1),
        _ => a.len() <= 1 && b.len() <= 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signature_shows_the_defaults_of_its_options() {
        let wait = "str wait(str host, int seconds = 5, int(int) next = int x: x + 1)";
        let src = format!("struct Conn {{\n\tint n\n}}\n\npub {wait}: host\n");
        let groups = public_groups("net", &src, &std_text::parsed("net", &src));
        assert_eq!(groups[0].entries[0].signature, wait);
    }

    #[test]
    fn constants_under_one_comment_stay_together() {
        let src = "// Sizes in bytes.\npub const int KB = 1000\npub const int MB = 1000 * KB\n\nconst int PAGE = 4 * KB\n";
        let groups = public_groups("sizes", src, &std_text::parsed("sizes", src));
        let signatures: Vec<&str> = groups[0].entries.iter().map(|e| &*e.signature).collect();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].about, ["Sizes in bytes."]);
        assert_eq!(
            signatures,
            ["const int KB = 1000", "const int MB = 1000 * KB"]
        );
    }
}
