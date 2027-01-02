//! The `dif` compiler: lexer → parser → checker → C emitter.

pub mod ast;
pub mod checker;
mod comments;
pub mod diag;
pub mod doc;
pub mod emit_c;
mod example;
pub mod files;
mod fmt;
mod fmt_forms;
mod fmt_typed;
pub mod generics;
pub mod lexer;
pub mod live;
pub mod load;
mod long_literal;
pub mod parser;
mod second_name;
mod std_text;
mod value_hint;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use checker::local_const::LOCAL_CONST;
use checker::some_value::SOME_VALUE;
use diag::Diag;
pub use emit_c::{Code, Probe};
pub use load::{Disk, Memory, Source, Start};

/// Checks one source file; returns all diagnostics in source order. Names and
/// types are checked only when the file has no lexical or syntax errors, so a
/// broken statement causes no follow-up diagnostics. A single text has no modules
/// next to it: a `use` of one is not found.
pub fn check_file(file: &str, src: &str) -> Vec<Diag> {
    check_bytes(file, src.as_bytes())
}

/// `check_file` for a file named `main.dif`, as in the examples of the spec.
pub fn check_source(src: &str) -> Vec<Diag> {
    check_file("main.dif", src)
}

/// Like `check_file`, starting from raw bytes (invalid UTF-8 is `L1`).
pub fn check_bytes(file: &str, bytes: &[u8]) -> Vec<Diag> {
    check_program(&Start::single(file, bytes), &Memory::default(), false).diags
}

/// Like `check_bytes`; a file without errors gets its hints (`H` codes, spec §0.1) instead.
pub fn check_hints(file: &str, bytes: &[u8]) -> Vec<Diag> {
    check_program(&Start::single(file, bytes), &Memory::default(), true).diags
}

/// The diagnostics of a program and, for the `use` cycles among them, the files of each.
#[derive(Debug, Default)]
pub struct Checked {
    /// The start file's first, then by path; in a file by offset.
    pub diags: Vec<Diag>,
    /// By the place of the diagnostic (path, offset).
    pub cycles: HashMap<(String, u32), BTreeSet<PathBuf>>,
}

/// What a folder run has said so far; a module is checked again with every file that uses it.
#[derive(Default)]
pub struct Reported {
    places: HashSet<(String, u32, &'static str)>,
    cycles: HashSet<BTreeSet<PathBuf>>,
}

impl Reported {
    /// The diagnostics not said before: one per file, place and id, one per cycle of files.
    pub fn news(&mut self, checked: Checked) -> Vec<Diag> {
        let Checked { mut diags, cycles } = checked;
        diags.retain(|d| match cycles.get(&(d.file.to_string(), d.pos.offset)) {
            Some(files) if d.id == "R16.use_cycle" => self.cycles.insert(files.clone()),
            _ => self.places.insert((d.file.to_string(), d.pos.offset, d.id)),
        });
        diags
    }
}

/// Checks the start file and all modules it uses; errors, or with `hints` and without
/// errors the hints.
pub fn check_program(start: &Start, source: &dyn Source, hints: bool) -> Checked {
    on_big_stack(|| match checked(start, source) {
        Ok(program) if hints => Checked {
            diags: program.hints,
            ..Checked::default()
        },
        Ok(_) => Checked::default(),
        Err(checked) => checked,
    })
}

/// Most rounds of `dif fix`.
const FIX_ROUNDS: usize = 10;

/// `dif fix` on one source (spec §0.3a): applies the fixes of the diagnostics from back to front,
/// checks again, and repeats until no diagnostic has a fix left, at most 10 rounds. Of two
/// overlapping fixes in a round the one with the smaller offset is applied; the other waits for
/// the next round. Notes are included only with `hints`. Returns the new source, the diagnostics
/// that remain and the number of fixes applied.
pub fn fix_source(file: &str, src: &str, hints: bool) -> (String, Vec<Diag>, usize) {
    fix_program(
        &Start::single(file, src.as_bytes()),
        &Memory::default(),
        hints,
    )
}

/// `fix_source` for the start file of a program: fixes of other files are never applied,
/// their diagnostics remain. A public second name stays, because files that use it would break.
pub fn fix_program(start: &Start, source: &dyn Source, hints: bool) -> (String, Vec<Diag>, usize) {
    fix_file_of(start, source, hints, false)
}

/// `fix_program` for a file of a folder; with `users_are_fixed` no other file uses its public
/// second names any more, and they go away.
pub fn fix_file_of(
    start: &Start,
    source: &dyn Source,
    hints: bool,
    users_are_fixed: bool,
) -> (String, Vec<Diag>, usize) {
    let diags_of = |text: &str| {
        let start = Start {
            bytes: text.as_bytes(),
            ..*start
        };
        let mut diags = check_program(&start, source, hints).diags;
        for d in diags.iter_mut().filter(|d| d.id == second_name::PUBLIC) {
            d.fix = d.fix.take().filter(|_| users_are_fixed);
        }
        diags
    };
    match lexer::decode(start.bytes) {
        Ok(src) => fix_with(start.path, src, diags_of),
        Err(_) => (String::new(), check_program(start, source, hints).diags, 0),
    }
}

/// Whether the start file uses a second name, its own or that of a module. Yes, too, if a message
/// of its syntax or of a `use` hides what it uses.
pub fn may_use_second_names(start: &Start, source: &dyn Source) -> bool {
    on_big_stack(|| {
        let program = load::load(start, source, false);
        let is_used = |d: &Diag| d.id == second_name::USED && *d.file == *start.path;
        !program.diags.is_empty() || second_name::errors(&program.files).iter().any(is_used)
    })
}

fn fix_with(
    file: &str,
    src: &str,
    diags_of: impl Fn(&str) -> Vec<Diag>,
) -> (String, Vec<Diag>, usize) {
    let (mut cur, mut applied) = (src.to_string(), 0);
    let mut diags = diags_of(&cur);
    for _ in 0..FIX_ROUNDS {
        let mut fixes: Vec<&diag::Fix> = diags
            .iter()
            .filter(|d| &*d.file == file)
            .filter_map(|d| d.fix.as_deref())
            .filter(|f| {
                f.offset <= f.end
                    && cur.is_char_boundary(f.offset as usize)
                    && cur.is_char_boundary(f.end as usize)
            })
            .collect();
        fixes.sort_by_key(|f| (f.offset, f.end));
        // keep a fix only if it starts after the one kept before it and not inside it
        let mut kept: Vec<&diag::Fix> = Vec::new();
        for f in fixes {
            if kept
                .last()
                .is_none_or(|k| f.offset >= k.end && f.offset > k.offset)
            {
                kept.push(f);
            }
        }
        let mut next = cur.clone();
        for f in kept.iter().rev() {
            next.replace_range(f.offset as usize..f.end as usize, &f.text);
        }
        if next == cur {
            break;
        }
        applied += kept.len();
        cur = next;
        diags = diags_of(&cur);
    }
    (cur, diags, applied)
}

/// `dif fmt` on the start file (spec §0): its text in the one layout, or the lexical and syntax
/// errors that prevent it, as `dif check` words them. With errors in names, types or modules only
/// the forms that need types are left as they are.
pub fn format_program(start: &Start, source: &dyn Source) -> Result<String, Vec<Diag>> {
    on_big_stack(|| {
        let src = lexer::decode(start.bytes).map_err(|_| syntax_diags(start, source))?;
        let (toks, lexical) = lexer::lex(src);
        let read = parser::marks(src, &toks, &lexical);
        let diags = if !lexical.is_empty() || !read.diags.is_empty() {
            syntax_diags(start, source)
        } else {
            vec![]
        };
        if !diags.is_empty() {
            return Err(diags);
        }
        let marks = read.marks;
        let forms = |text: &str| {
            let bytes = text.as_bytes();
            let program = front(&Start { bytes, ..*start }, source).ok()?;
            Some(program.info.forms)
        };
        // the types are those of the laid out text: a wrong type in a pattern is gone there
        let text = fmt::format(src, &toks, &marks);
        let Some(shorter) = fmt_typed::rewritten(&text, forms) else {
            return Ok(with_known_calls(text, forms));
        };
        let (toks, marks) = marked(&shorter);
        let text = fmt::format(&shorter, &toks, &marks);
        Ok(with_known_calls(text, forms))
    })
}

fn marked(src: &str) -> (Vec<lexer::Token>, HashMap<u32, parser::Mark>) {
    let (toks, lexical) = lexer::lex(src);
    let marks = parser::marks(src, &toks, &lexical).marks;
    (toks, marks)
}

/// `text` with braces around a call behind a `:` that is too long there: whether it is the value
/// (`{ return f() }`) or not (`{ f() }`) needs the types.
fn with_known_calls(text: String, forms: impl Fn(&str) -> Option<checker::Forms>) -> String {
    let (toks, mut marks) = marked(&text);
    if !marks.values().any(parser::Mark::needs_types) {
        return text;
    }
    let Some(found) = forms(&text) else {
        return text;
    };
    for (at, mark) in &mut marks {
        let next = toks.partition_point(|t| t.pos.offset <= *at);
        let call = toks.get(next).map_or(0, |t| t.pos.offset);
        if let Some(value) = found.gives.get(&call) {
            mark.tell(*value);
        }
    }
    fmt::format(&text, &toks, &marks)
}

/// The lexical and syntax errors of the start file; its modules are loaded, because some hints
/// name what they declare.
fn syntax_diags(start: &Start, source: &dyn Source) -> Vec<Diag> {
    let mut diags = load::load(start, source, false).diags;
    diags.retain(|d| *d.file == *start.path);
    diags.sort_by_key(|d| d.pos.offset);
    diags
}

/// C source of a single text, or its diagnostics (a program needs `void main()`, R1).
pub fn compile(file: &str, bytes: &[u8]) -> Result<String, Vec<Diag>> {
    compile_program(&Start::single(file, bytes), &Memory::default()).map_err(|c| c.diags)
}

/// C source of a program, all its modules in one file.
pub fn compile_program(start: &Start, source: &dyn Source) -> Result<String, Checked> {
    program_code(start, source).map(|c| c.whole())
}

/// The C of a program, to be compiled as one file or in parts.
pub fn program_code(start: &Start, source: &dyn Source) -> Result<Code, Checked> {
    on_big_stack(|| {
        let program = checked(start, source)?;
        if let Some(d) = checker::main_diag(&program.modules[0]) {
            return Err(Checked::one(d, start.path));
        }
        Ok(emit_c::emit(&program.unit()))
    })
}

impl Checked {
    fn one(mut d: Diag, file: &str) -> Self {
        d.file = file.into();
        Checked {
            diags: vec![d],
            ..Checked::default()
        }
    }
}

/// A program without errors: the checked modules, what the checker knows about them and the
/// hints of all files.
struct Front {
    files: files::Files,
    modules: Vec<ast::Module>,
    order: Vec<usize>,
    imports: Vec<Vec<checker::Import>>,
    info: checker::Info,
    hints: Vec<Diag>,
}

impl Front {
    fn unit(&self) -> emit_c::Unit<'_> {
        emit_c::Unit {
            files: &self.files,
            modules: &self.modules,
            order: &self.order,
            imports: &self.imports,
            info: &self.info,
        }
    }
}

/// The program with `R26.literal_return_type`, `R12.some_value` and `R4.local_const`, which only a
/// program without other errors gets.
fn checked(start: &Start, source: &dyn Source) -> Result<Front, Checked> {
    accepted(front(start, source)?, start, source)
}

fn accepted(mut program: Front, start: &Start, source: &dyn Source) -> Result<Front, Checked> {
    let mut diags = long_literal::errors(&mut program, start, source);
    let hints = std::mem::take(&mut program.hints);
    let old_form = |d: &Diag| matches!(d.id, SOME_VALUE | LOCAL_CONST);
    let (old_forms, hints): (Vec<Diag>, _) = hints.into_iter().partition(old_form);
    program.hints = hints;
    diags.extend(old_forms);
    diags.sort_by_key(|d| (*d.file != *start.path, d.file.clone(), d.pos.offset));
    if diags.is_empty() {
        return Ok(program);
    }
    Err(Checked {
        diags,
        ..Checked::default()
    })
}

/// Loads the program and checks all its files. Every diagnostic leaves the check here, so
/// here the fixes that would lose a comment are dropped.
fn front(start: &Start, source: &dyn Source) -> Result<Front, Checked> {
    front_of(load::load(start, source, false), start)
}

fn front_of(program: load::Program, start: &Start) -> Result<Front, Checked> {
    let texts: HashMap<String, String> = (program.files.iter())
        .map(|f| (f.path.clone(), f.src.clone()))
        .collect();
    let mut checked = check_loaded(start, program);
    let diags = match &mut checked {
        Ok(program) => &mut program.hints,
        Err(checked) => &mut checked.diags,
    };
    comments::keep(diags, |file| texts.get(file).map(String::as_str));
    checked
}

/// None of the files is checked while any of them has a load, lexical or syntax error.
fn check_loaded(start: &Start, program: load::Program) -> Result<Front, Checked> {
    let order = |d: &Diag| (*d.file != *start.path, d.file.clone());
    if !program.diags.is_empty() {
        let mut diags = program.diags;
        diags.sort_by_key(|d| (order(d), d.pos.offset));
        return Err(Checked {
            diags,
            cycles: program.cycles,
        });
    }
    let mut second_names = second_name::errors(&program.files);
    if !second_names.is_empty() {
        second_names.sort_by_key(|d| (order(d), d.pos.offset));
        return Err(Checked {
            diags: second_names,
            cycles: program.cycles,
        });
    }
    // every file gets its own range of byte offsets and lines: facts and positions of two
    // files never meet
    let mut files = files::Files::default();
    let only = program.files.len() == 1;
    let mut modules = Vec::new();
    for file in program.files {
        files.add(file.path, file.dotted, &file.src, only);
        if let Some(at) = files.list.last_mut() {
            at.std = file.std;
        }
        let at = files.list.last().map_or((0, 0), |f| (f.offset, f.line));
        modules.push(generics::moved(file.module, at.0, at.1));
    }
    let imports = checker::imports(&modules);
    // a file of the library uses only files behind it, and a used file comes first
    let standard = (0..modules.len()).rev();
    let standard = standard.filter(|&k| files.list[k].std.is_some());
    let own = checker::order(&modules).into_iter();
    let own = own.filter(|&k| files.list[k].std.is_none());
    let used: Vec<usize> = standard.chain(own).collect();
    match check_modules(&files, modules, &used, &imports) {
        Ok((modules, mut info)) => {
            let mut hints = std::mem::take(&mut info.hints);
            hints.retain(|d| files.list[files.of_offset(d.pos.offset)].std.is_none());
            hints.iter_mut().for_each(|d| files.localize(d));
            // stable: the order within a file stays the checker's
            hints.sort_by_cached_key(order);
            Ok(Front {
                files,
                modules,
                order: used,
                imports,
                info,
                hints,
            })
        }
        Err(mut diags) => {
            example::show(&files, &mut diags);
            diags.iter_mut().for_each(|d| files.localize(d));
            for file in files.list.iter().filter(|f| f.std.is_some()) {
                let own = diags.iter().find(|d| *d.file == *file.path);
                assert!(own.is_none(), "internal error: {own:?}");
            }
            diags.sort_by_cached_key(order);
            Err(Checked {
                diags,
                ..Checked::default()
            })
        }
    }
}

/// Names and types of the parsed files; the positions of the result are those of `files.src`.
fn check_modules(
    files: &files::Files,
    modules: Vec<ast::Module>,
    order: &[usize],
    imports: &[Vec<checker::Import>],
) -> Result<(Vec<ast::Module>, checker::Info), Vec<Diag>> {
    // Generic declarations are copied for every instance the checker asks for (R27, `generics.rs`);
    // each round checks the modules with the copies so far and may ask for more.
    let (templates, mut modules): (Vec<_>, Vec<_>) = (modules.into_iter().enumerate())
        .map(|(k, m)| generics::split(m, files.mark(k)))
        .unzip();
    let stride = files.src.len() as u32 + 1;
    for (t, m) in templates.iter().zip(&mut modules) {
        m.decls.extend(t.seed());
    }
    let decls: Vec<Vec<ast::Decl>> = templates.iter().map(|t| t.decls.clone()).collect();
    let mut done = std::collections::HashSet::new();
    let mut serial = 0u32;
    let mut copies: Vec<generics::Written> = Vec::new();
    let mut growth = generics::Growth::default();
    let mut text = Text::default();
    // the module and the declaration of each copy
    let mut written: Vec<(usize, String)> = Vec::new();
    // where each copy was asked for
    let mut asked_at: Vec<diag::Pos> = Vec::new();
    let mut without_form: Vec<Diag> = Vec::new();
    loop {
        let whole = checker::Whole {
            files,
            modules: &modules,
            templates: &decls,
            copies: &copies,
            imports,
            order,
        };
        let (cdiags, mut info, asked) = checker::check(&whole, stride);
        if let Some((generic, pos)) = asked.oversized {
            return Err(vec![too_much_text(&generic, pos, stride)]);
        }
        let known = growth.known();
        for flow in asked.flows {
            let (at, target) = (files.of_offset(flow.pos.offset), flow.module);
            growth.add(flow, at, &templates[target]);
        }
        if growth.known() > known {
            growth.update();
        }
        let fresh: Vec<_> = (asked.requests.into_iter())
            .filter(|r| {
                let copy = (r.pos.offset / stride) as usize;
                let asker = copy.checked_sub(1).map(|k| &written[k]);
                !asker.is_some_and(|(module, generic)| growth.stops(&templates[*module], generic))
            })
            .filter(|r| done.insert((r.module, r.key.clone())))
            .collect();
        if fresh.is_empty() {
            let endless = growth.diags(&templates);
            info.hints = generics::map_diags(std::mem::take(&mut info.hints), stride, false);
            let mut cdiags = generics::map_diags(cdiags, stride, !endless.is_empty());
            cdiags.extend(endless);
            cdiags.append(&mut without_form);
            cdiags.sort_by_key(|d| d.pos.offset);
            if cdiags.is_empty() {
                return Ok((modules, info));
            }
            return Err(cdiags);
        }
        text.read += text.used;
        for r in fresh {
            let module = r.module;
            serial += 1;
            let spread = generics::Spread {
                start: files.start(module),
                room: files.text(module).len() as u32 + 1,
                stride,
            };
            let more = match &r.derived {
                Some(generics::Derived::Body { text, .. }) => spread.copies(text) - 1,
                _ => 0,
            };
            let shift = serial
                .checked_mul(stride)
                .filter(|_| serial + more <= MAX_INSTANCES);
            let Some(shift) = shift else {
                return Err(vec![too_many(&r, files, stride)]);
            };
            if !text.has_room(&r, &templates[module]) {
                let (generic, pos, _) = text.longest;
                return Err(vec![too_much_text(&generic, pos, stride)]);
            }
            if let Some(generics::Derived::Body { text, env }) = &r.derived {
                // the offsets of a long text go on into the next copies
                for _ in 0..=more {
                    copies.push(generics::Written {
                        types: env.clone(),
                        derived: true,
                    });
                    written.push((module, r.generic.clone()));
                    asked_at.push(r.pos);
                }
                serial += more;
                let f = generics::derived_func(&r.key, text, env, (shift, spread));
                modules[module].decls.push(f);
                continue;
            }
            if let Some(generics::Derived::NoForm(no_form)) = &r.derived {
                let mut at = r.pos;
                // the place in the text of the program that the chain of copies started from
                while let Some(copy) = (at.offset / stride).checked_sub(1) {
                    at = asked_at[copy as usize];
                }
                for n in no_form {
                    let d = Diag::new(n.id, n.at.unwrap_or(at), n.msg.clone());
                    without_form.push(d.hint(n.hint.clone()));
                }
            }
            copies.push(generics::Written {
                types: templates[module].opaque_args(&r),
                derived: false,
            });
            asked_at.push(r.pos);
            modules[module]
                .decls
                .extend(templates[module].instance(&r, shift));
            written.push((module, r.generic));
        }
    }
}

/// Most instances of generic declarations in one program.
const MAX_INSTANCES: u32 = 4000;

fn too_many(r: &generics::Request, files: &files::Files, stride: u32) -> Diag {
    let msg = format!("`{}` needs more than {MAX_INSTANCES} instances", r.generic);
    let mut at = r.pos;
    at.offset %= stride;
    let place = files.place(at.line, at.col);
    let hint = format!("the type or call at {place} is one of too many different ones");
    Diag::new("R27.instance_count", at, msg).hint(hint)
}

/// The text of the types of all instances so far, how much of it was read, and the longest type
/// arguments: the declaration, the place and the length.
#[derive(Default)]
struct Text {
    used: usize,
    read: usize,
    longest: (String, diag::Pos, usize),
}

impl Text {
    fn has_room(&mut self, r: &generics::Request, templates: &generics::Templates) -> bool {
        self.used += templates.text_of(r);
        if r.key.len() > self.longest.2 {
            self.longest = (r.generic.clone(), r.pos, r.key.len());
        }
        self.read + self.used <= generics::MAX_TEXT
    }
}

fn too_much_text(generic: &str, mut at: diag::Pos, stride: u32) -> Diag {
    at.offset %= stride;
    let max = generics::MAX_TEXT;
    let msg = format!("reading the types of all instances takes more than {max} characters");
    let hint = format!("`{generic}` has the longest type arguments, from here");
    Diag::new("R27.instance_size", at, msg).hint(hint)
}

/// Parser, checker and emitter recurse once per nesting level (bounded by the
/// S1/R4 limits); their own thread gives that depth room in debug builds too.
fn on_big_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn_scoped(s, f)
            .expect("cannot start the compiler thread")
            .join()
            .unwrap_or_else(|e| std::panic::resume_unwind(e))
    })
}

/// One `test` block of a module, in the order of the C test binary (R18).
pub struct TestMeta {
    /// Of an example its text.
    pub name: String,
    /// Line of the word `test`, or of the example.
    pub line: u32,
    pub is_example: bool,
}

/// C source of the test binary of a single text and its tests.
pub fn compile_tests(file: &str, bytes: &[u8]) -> Result<(String, Vec<TestMeta>), Vec<Diag>> {
    let start = Start::single(file, bytes);
    let (c, tests) = tests_code(&start, &Memory::default()).map_err(|c| c.diags)?;
    Ok((c.whole(), tests))
}

/// The C of the test binary of the start file, and its tests. It never calls `main`, so its
/// form is not checked (R1).
pub fn tests_code(start: &Start, source: &dyn Source) -> Result<(Code, Vec<TestMeta>), Checked> {
    on_big_stack(|| {
        let program = with_examples(start, source)?;
        let tests = (program.modules[0].decls.iter())
            .filter_map(|d| match d {
                ast::Decl::Test(t) => Some(TestMeta {
                    name: t.name.clone(),
                    line: t.pos.line,
                    is_example: t.is_example(),
                }),
                _ => None,
            })
            .collect();
        Ok((emit_c::emit_tests(&program.unit()), tests))
    })
}

/// The program with the examples of the start file as tests (R18). An error outside of them
/// reads as in `dif check`.
fn with_examples(start: &Start, source: &dyn Source) -> Result<Front, Checked> {
    let program = front_of(load::load(start, source, true), start);
    let program = program.and_then(|p| accepted(p, start, source));
    program.or_else(|mut wrong| {
        checked(start, source)?;
        let src = String::from_utf8_lossy(start.bytes);
        wrong.diags = (wrong.diags.into_iter())
            .map(|d| example::tell(d, &src))
            .collect();
        Err(wrong)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // bare codes, so that the id test of the compiler does not take them for messages
    const ERR: &str = "R2";
    const NOTE: &str = "H9";

    /// A fake checker: every `AA` has a fix to `a`, every `AB` a fix to `b`; `n` is a note
    /// (`H9`) with a fix that deletes it, shown only with `hints`.
    fn fake(hints: bool) -> impl Fn(&str) -> Vec<Diag> {
        move |s: &str| {
            let mut v = Vec::new();
            for (pat, to) in [("AA", "a"), ("AB", "b"), ("n", "")] {
                if pat == "n" && !hints {
                    continue;
                }
                for (i, _) in s.match_indices(pat) {
                    let id = if pat == "n" { NOTE } else { ERR };
                    let at = diag::Pos {
                        offset: i as u32,
                        ..Default::default()
                    };
                    v.push(Diag::new(id, at, "x").fix(i as u32, (i + pat.len()) as u32, to));
                }
            }
            v
        }
    }

    #[test]
    fn overlapping_fixes_the_smaller_offset_first() {
        // "AA" [0,2) and "AB" [1,3) overlap: only the first is applied, no `AB` is left
        let (out, diags, n) = fix_with("", "AAB", fake(false));
        assert_eq!((out.as_str(), n, diags.len()), ("aB", 1, 0));
        // "AA" [0,2) and "AA" [1,3) overlap: the second is not applied to stale offsets
        let (out, diags, n) = fix_with("", "AAA", fake(false));
        assert_eq!((out.as_str(), n, diags.len()), ("aA", 1, 0));
        // the overlap does not hold back the fix behind them
        let (out, _, n) = fix_with("", "AABAB", fake(false));
        assert_eq!((out.as_str(), n), ("aBb", 2));
    }

    /// A checker whose diagnostics carry `fixes` as long as the source is shorter than `until`.
    fn fixes_until(
        until: usize,
        fixes: Vec<(u32, u32, &'static str)>,
    ) -> impl Fn(&str) -> Vec<Diag> {
        move |s: &str| {
            let at = diag::Pos::default();
            let diag = |&(a, b, t)| Diag::new(ERR, at, "x").fix(a, b, t);
            if s.len() < until {
                fixes.iter().map(diag).collect()
            } else {
                vec![]
            }
        }
    }

    #[test]
    fn fixes_that_start_at_the_same_place_overlap() {
        // two insertions at one place: one per round, the other waits for the next round
        let (out, _, n) = fix_with("", "", fixes_until(2, vec![(0, 0, "A"), (0, 0, "B")]));
        assert_eq!((out.as_str(), n), ("AA", 2));
        // an insertion and a replacement from the same place: the shorter one (smaller `end`) first
        let (out, _, n) = fix_with("", "xy", fixes_until(3, vec![(0, 2, "b"), (0, 0, "A")]));
        assert_eq!((out.as_str(), n), ("Axy", 1));
    }

    #[test]
    fn a_fix_that_does_not_fit_the_text_is_ignored() {
        // "é" is two bytes: start behind end, inside the character, past the end
        for fix in [
            (2, 0, "x"),
            (1, 2, "x"),
            (0, 1, "x"),
            (2, 5, "x"),
            (7, 9, "x"),
        ] {
            let (out, diags, n) = fix_with("", "é", fixes_until(usize::MAX, vec![fix]));
            assert_eq!((out.as_str(), n, diags.len()), ("é", 0, 1), "{fix:?}");
        }
    }

    #[test]
    fn independent_fixes_go_from_back_to_front() {
        let (out, _, n) = fix_with("", "AAxAAxAB", fake(false));
        assert_eq!((out.as_str(), n), ("axaxb", 3));
    }

    #[test]
    fn notes_with_a_fix_only_with_hints() {
        assert_eq!(fix_with("", "AnA", fake(false)).0, "AnA");
        // the note is removed in round 1, `AA` appears and is fixed in round 2
        let (out, _, n) = fix_with("", "AnA", fake(true));
        assert_eq!((out.as_str(), n), ("a", 2));
    }

    #[test]
    fn at_most_ten_rounds() {
        // a fix that is never done: ten rounds, then the rest is reported
        let grow = |_: &str| {
            let at = diag::Pos::default();
            vec![Diag::new(ERR, at, "x").fix(0, 0, "A")]
        };
        let (out, diags, n) = fix_with("", "", grow);
        assert_eq!((out.len(), n, diags.len()), (10, 10, 1));
    }
}
