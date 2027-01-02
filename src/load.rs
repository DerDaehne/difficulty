//! Loading a program: the start file and every module its `use` lines name (R16). This is the
//! one place that turns a module path into a file and gives each file its identity.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};

use crate::ast::{Decl, Module, UseDecl};
use crate::diag::{Diag, Pos};
use crate::lexer::Token;
use crate::value_hint::{self, Unfilled};
use crate::{example, generics, lexer, parser, std_text};

/// Where the files of a program come from; paths are built from the start file or base folder.
pub trait Source: Sync {
    /// The one identity of the file behind a path: two paths to one file give the same.
    fn identity(&self, path: &Path) -> std::io::Result<PathBuf>;
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>>;
    /// The text of the functions of a standard module that are written in difficulty.
    fn standard(&self, module: &str) -> Option<&str> {
        std_text::embedded(module)
    }
}

/// The file system; symbolic links are followed.
pub struct Disk;

impl Source for Disk {
    fn identity(&self, path: &Path) -> std::io::Result<PathBuf> {
        std::fs::canonicalize(path)
    }

    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        let meta = std::fs::metadata(path)?;
        // reading a pipe or a device could block or never end
        if !meta.is_file() && !meta.is_dir() {
            return Err(Error::other("not a regular file"));
        }
        std::fs::read(path)
    }
}

/// Files in memory, keyed by relative path with `/`.
#[derive(Default)]
pub struct Memory(pub HashMap<String, Vec<u8>>);

impl Memory {
    fn key(path: &Path) -> String {
        let p = path.to_string_lossy();
        p.strip_prefix("./").unwrap_or(&p).to_string()
    }
}

impl Source for Memory {
    fn identity(&self, path: &Path) -> std::io::Result<PathBuf> {
        let key = Self::key(path);
        let folder = format!("{key}/");
        if self.0.contains_key(&key) || self.0.keys().any(|k| k.starts_with(&folder)) {
            Ok(PathBuf::from(key))
        } else {
            Err(ErrorKind::NotFound.into())
        }
    }

    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        // a key that exists only as a folder reads like a folder on disk (EISDIR)
        let found = self.0.get(&Self::key(path)).cloned();
        found.ok_or_else(|| Error::from_raw_os_error(21))
    }
}

/// The file a command was given.
#[derive(Clone, Copy)]
pub struct Start<'a> {
    /// As given, and as messages name it.
    pub path: &'a str,
    pub bytes: &'a [u8],
    /// The folder of a folder run; `use` paths resolve from it, else from the folder of `path`.
    pub base: Option<&'a str>,
}

pub(crate) struct File {
    pub path: String,
    /// The module path from the base folder, `net.http`.
    pub dotted: String,
    pub src: String,
    pub module: Module,
    /// The messages of the lexer and the parser; `load` moves them into `Program::diags`.
    pub diags: Vec<Diag>,
    /// The hints of `diags` that wait for a value.
    pub unfilled: Vec<Unfilled>,
    /// The standard module whose embedded text this is.
    pub std: Option<&'static str>,
    id: Option<PathBuf>,
}

/// The files of a program, the start file first.
pub(crate) struct Program {
    pub files: Vec<File>,
    /// Load, lexical and syntax errors of all files.
    pub diags: Vec<Diag>,
    /// The files of each `use` cycle, by the place of its diagnostic (path, offset).
    pub cycles: HashMap<(String, u32), BTreeSet<PathBuf>>,
}

struct Loader<'a> {
    source: &'a dyn Source,
    start: &'a Start<'a>,
    /// The examples of the start file are tests (`dif test`).
    examples: bool,
    known: HashMap<PathBuf, usize>,
    out: Program,
}

pub(crate) fn load(start: &Start, source: &dyn Source, examples: bool) -> Program {
    let mut loader = Loader {
        source,
        start,
        examples,
        known: HashMap::new(),
        out: Program {
            files: Vec::new(),
            diags: Vec::new(),
            cycles: HashMap::new(),
        },
    };
    let id = source.identity(Path::new(start.path)).ok();
    loader.add(start.path.to_string(), start_name(start), start.bytes, id);
    loader.follow_uses();
    loader.add_standard_files();
    loader.reread();
    loader.trim_json();
    value_hint::fill(&mut loader.out.files);
    let diags = loader.out.files.iter_mut();
    let diags = diags.flat_map(|f| std::mem::take(&mut f.diags));
    loader.out.diags.extend(diags);
    loader.add_standard();
    loader.out
}

/// The module path of the start file: below the base folder, else its file stem.
fn start_name(start: &Start) -> String {
    let path = Path::new(start.path);
    let below = match start.base {
        Some(base) => path.strip_prefix(base).unwrap_or(path),
        None => Path::new(path.file_name().unwrap_or(path.as_os_str())),
    };
    let name = below.with_extension("").to_string_lossy().replace('/', ".");
    name
}

type Parsed = (Module, Vec<Diag>, Vec<Unfilled>);

/// Lexes and parses one file; `generics` as in `parser::parse_in`.
fn parse(src: &str, generics: Option<HashSet<String>>) -> Parsed {
    let (toks, diags) = lexer::lex(src);
    parse_tokens(src, &toks, diags, generics)
}

fn parse_tokens(
    src: &str,
    toks: &[Token],
    mut diags: Vec<Diag>,
    generics: Option<HashSet<String>>,
) -> Parsed {
    diags.extend(parser::old_io_err::errors(toks));
    let (module, more, unfilled) = parser::parse_in(src, toks, &diags, generics);
    diags.extend(more);
    (module, diags, unfilled)
}

/// Like `parse`, with a test for each example (R18).
fn parse_with_examples(src: &str, generics: Option<HashSet<String>>) -> Parsed {
    let plain = parse(src, generics.clone());
    if !plain.1.is_empty() {
        return plain;
    }
    let (examples, wrong) = example::find(src, &plain.0);
    if !wrong.is_empty() {
        return (plain.0, wrong, Vec::new());
    }
    if examples.is_empty() {
        return plain;
    }
    let (mut toks, lexical) = lexer::lex(src);
    example::append(&mut toks, examples);
    let (mut module, diags, unfilled) = parse_tokens(src, &toks, lexical, generics);
    example::in_order(&mut module);
    (module, diags, unfilled)
}

impl Loader<'_> {
    /// Takes a file into the program and returns its index.
    fn add(&mut self, path: String, dotted: String, bytes: &[u8], id: Option<PathBuf>) -> usize {
        let index = self.out.files.len();
        let (src, (module, mut diags, unfilled)) = match lexer::decode(bytes) {
            Ok(src) => (src.to_string(), self.parse_file(index, src, None)),
            Err(d) => (String::new(), (Module::default(), vec![d], Vec::new())),
        };
        for d in &mut diags {
            d.file = path.as_str().into();
        }
        if let Some(id) = &id {
            self.known.insert(id.clone(), index);
        }
        self.out.files.push(File {
            path,
            dotted,
            src,
            module,
            diags,
            unfilled,
            std: None,
            id,
        });
        index
    }

    fn parse_file(&self, k: usize, src: &str, generics: Option<HashSet<String>>) -> Parsed {
        match self.examples && k == 0 {
            true => parse_with_examples(src, generics),
            false => parse(src, generics),
        }
    }

    /// Reads each file with `use` lines once more, now that the generic names of its modules
    /// are known: as after a name of its own, `[` after `m.name` opens type arguments where
    /// `name` is generic and an index everywhere else (R27).
    /// A module that is missing or broken leaves the names unknown.
    fn reread(&mut self) {
        let files = &self.out.files;
        let names: Vec<_> = files
            .iter()
            .map(|f| generics::generic_decls(&f.module))
            .collect();
        let known = |u: &UseDecl| {
            u.std_module().is_some() || u.target.is_some_and(|t| files[t].diags.is_empty())
        };
        let again: Vec<_> = (files.iter().enumerate())
            .filter(|(_, f)| {
                let mut uses = f.module.decls.iter().filter_map(|d| match d {
                    Decl::Use(u) => Some(u),
                    _ => None,
                });
                uses.clone().next().is_some() && uses.all(known)
            })
            .map(|(k, f)| (k, generics::qualified(&f.module, &names)))
            .collect();
        for (k, names) in again {
            let parsed = self.parse_file(k, &self.out.files[k].src, Some(names));
            let (mut module, mut diags, unfilled) = parsed;
            let file = &mut self.out.files[k];
            for (new, old) in module.decls.iter_mut().zip(&file.module.decls) {
                if let (Decl::Use(new), Decl::Use(old)) = (new, old) {
                    new.target = old.target;
                }
            }
            for d in &mut diags {
                d.file = file.path.as_str().into();
            }
            file.module = module;
            file.diags = diags;
            file.unfilled = unfilled;
        }
    }

    /// The modules of the standard library that are files, behind those of the program.
    fn add_standard_files(&mut self) {
        for &std in std_text::WHOLE {
            let Some(text) = self.source.standard(std) else {
                continue;
            };
            let index = self.out.files.len();
            let decls = (self.out.files.iter_mut()).flat_map(|f| &mut f.module.decls);
            let uses = decls.filter_map(|d| match d {
                Decl::Use(u) if u.std_file() == Some(std) => Some(u),
                _ => None,
            });
            if uses.map(|u| u.target = Some(index)).count() == 0 {
                continue;
            }
            let (path, dotted) = (format!("<std.{std}>"), format!("std.{std}"));
            self.add(path, dotted, text.as_bytes(), None);
            self.out.files[index].std = Some(std);
        }
    }

    /// Only after `reread`, which takes each module from its text again.
    fn trim_json(&mut self) {
        let typed = |f: &File| std_text::names_typed_json(&f.module, &f.src);
        if self.out.files.iter().any(typed) {
            return;
        }
        let json = self.out.files.iter_mut().find(|f| f.std == Some("json"));
        if let Some(file) = json {
            std_text::without_typed_json(&mut file.module, &file.src);
        }
    }

    /// The functions of the standard library that the program calls and that are written in
    /// difficulty, as files behind its own.
    fn add_standard(&mut self) {
        let files = &self.out.files;
        let modules: Vec<_> = files.iter().map(|f| (&f.module, f.src.as_str())).collect();
        let source = self.source;
        let needed = std_text::needed(&modules, |std| source.standard(std));
        self.out.files.extend(needed.into_iter().map(|t| File {
            path: format!("<std.{}>", t.std),
            dotted: format!("std.{}", t.std),
            src: t.src.to_string(),
            module: t.module,
            diags: Vec::new(),
            unfilled: Vec::new(),
            std: Some(t.std),
            id: None,
        }));
    }

    /// Depth first from the start file, each file's `use` lines from top to bottom. The stack
    /// is explicit, so a long chain of modules cannot overflow.
    fn follow_uses(&mut self) {
        // (file, next declaration to look at)
        let mut stack = vec![(0, 0)];
        while let Some(&(file, from)) = stack.last() {
            let decls = &self.out.files[file].module.decls;
            let next = (decls.iter().enumerate().skip(from)).find_map(|(k, d)| match d {
                Decl::Use(u) if u.std_module().or(u.std_file()).is_none() => Some((k, u.clone())),
                _ => None,
            });
            let Some((k, u)) = next else {
                stack.pop();
                continue;
            };
            if let Some(top) = stack.last_mut() {
                top.1 = k + 1;
            }
            let files_before = self.out.files.len();
            let target = self.resolve(file, &u, &stack);
            if let Decl::Use(u) = &mut self.out.files[file].module.decls[k] {
                u.target = target;
            }
            if let Some(child) = target.filter(|&t| t >= files_before) {
                stack.push((child, 0));
            }
        }
    }

    /// The file a `use` line of `file` names; reports a missing or unreadable one and a cycle.
    fn resolve(&mut self, file: usize, u: &UseDecl, stack: &[(usize, usize)]) -> Option<usize> {
        let base = match self.start.base {
            Some(base) => Path::new(base),
            None => Path::new(self.start.path).parent().unwrap_or(Path::new("")),
        };
        let path = base.join(format!("{}.dif", u.path.join("/")));
        let dotted = u.path.join(".");
        let shown = path.to_string_lossy().into_owned();
        let id = match self.source.identity(&path) {
            Ok(id) => id,
            Err(e) => {
                self.load_error(file, u.path_pos, &dotted, &shown, &e);
                return None;
            }
        };
        if let Some(&known) = self.known.get(&id) {
            if let Some(from) = stack.iter().position(|&(f, _)| f == known) {
                self.cycle(file, u.path_pos, &stack[from..], stack);
            }
            return Some(known);
        }
        match self.source.read(&path) {
            Ok(bytes) => Some(self.add(shown, dotted, &bytes, Some(id))),
            Err(e) => {
                self.load_error(file, u.path_pos, &dotted, &shown, &e);
                None
            }
        }
    }

    fn load_error(&mut self, file: usize, at: Pos, dotted: &str, path: &str, e: &Error) {
        let missing = matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory);
        let d = if missing {
            let msg = format!("module `{dotted}` not found");
            let hint = self.create_hint(dotted, path);
            Diag::new("R16.module_not_found", at, msg).hint(hint)
        } else {
            let msg = format!("cannot read module `{dotted}`: {e}");
            Diag::new("R16.module_unreadable", at, msg)
        };
        self.report(file, d);
    }

    /// In a folder run the path as built, else the path below the start file's folder.
    fn create_hint(&self, dotted: &str, path: &str) -> String {
        if self.start.base.is_some() {
            return format!("create {path}");
        }
        let name = Path::new(self.start.path).file_name().unwrap_or_default();
        let below = dotted.replace('.', "/");
        format!("create {below}.dif next to {}", name.to_string_lossy())
    }

    /// The `use` at `at` closes a cycle over the files of `members`.
    fn cycle(
        &mut self,
        file: usize,
        at: Pos,
        members: &[(usize, usize)],
        stack: &[(usize, usize)],
    ) {
        let files = &self.out.files;
        let names: Vec<&str> = (stack.iter().chain(members.first()))
            .map(|&(f, _)| files[f].dotted.as_str())
            .collect();
        let msg = format!("`use` makes a cycle: {}", names.join(" -> "));
        let set = (members.iter())
            .filter_map(|&(f, _)| files[f].id.clone())
            .collect();
        self.out
            .cycles
            .insert((files[file].path.clone(), at.offset), set);
        let d = Diag::new("R16.use_cycle", at, msg).hint("move what both need into a third module");
        self.report(file, d);
    }

    fn report(&mut self, file: usize, mut d: Diag) {
        d.file = self.out.files[file].path.as_str().into();
        self.out.diags.push(d);
    }
}

impl<'a> Start<'a> {
    /// A file of its own, not part of a folder run.
    pub fn single(path: &'a str, bytes: &'a [u8]) -> Self {
        Start {
            path,
            bytes,
            base: None,
        }
    }
}
