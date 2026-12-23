//! The modules of a program (R16): each is checked with its own names, after the modules it
//! uses, and a name of another module is `bound.name`, resolved by the file `use` names.

use super::*;
use crate::files::IO_ERR;

/// A program as the checker reads it.
pub struct Whole<'a> {
    pub files: &'a Files,
    /// Declarations by file index, without the generic ones.
    pub modules: &'a [Module],
    /// The generic declarations by file index.
    pub templates: &'a [Vec<Decl>],
    /// By copy, in the order they were written: what the opaque types of the generic declaration
    /// stand for (`Templates::opaque_args`).
    pub copies: &'a [Vec<(String, String)>],
    /// The `pub` names each file may write, by file index.
    pub imports: &'a [Vec<Import>],
    /// The file indices, every module before the files that use it.
    pub order: &'a [usize],
}

/// One `pub` name of a used module, as the using file writes it.
pub struct Import {
    /// `geo.dist`.
    pub qualified: String,
    pub target: usize,
    pub name: String,
}

/// The names of a checked module: all of them, so that a private one is told from a missing one.
#[derive(Default)]
pub(super) struct Names<'a> {
    pub(super) funcs: HashMap<&'a str, usize>,
    consts: HashMap<&'a str, ConstState<'a>>,
    gen_funcs: HashMap<&'a str, &'a Func>,
    /// Where each type is declared and what its name stands for; a generic one stands for none.
    types: HashMap<&'a str, (Pos, Option<Ty>)>,
}

/// `dst` for `dist`.
fn one_letter_missing(short: &str, long: &str) -> bool {
    short.len() > 2
        && long.len() == short.len() + 1
        && (0..long.len()).any(|i| {
            long.is_char_boundary(i) && {
                let mut left = long.to_string();
                left.remove(i);
                left == short
            }
        })
}

/// Every module before the files that use it; `use` cycles are load errors.
pub fn order(modules: &[Module]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut seen = vec![false; modules.len()];
    // (file, whether what it uses is already on the stack)
    let mut stack = vec![(0, false)];
    while let Some((k, ready)) = stack.pop() {
        if ready {
            out.push(k);
            continue;
        }
        if std::mem::replace(&mut seen[k], true) {
            continue;
        }
        stack.push((k, true));
        let used = modules[k].decls.iter().rev().filter_map(|d| match d {
            Decl::Use(u) => u.target,
            _ => None,
        });
        stack.extend(used.map(|t| (t, false)));
    }
    out
}

/// For every file the `pub` names it may write as `bound.name`.
pub fn imports(modules: &[Module]) -> Vec<Vec<Import>> {
    let of = |m: &Module| {
        let uses = m.decls.iter().filter_map(|d| match d {
            Decl::Use(u) => u.target.map(|target| (u.bound().0.to_string(), target)),
            _ => None,
        });
        let names = uses.flat_map(|(bound, target)| {
            modules[target].public.iter().map(move |name| Import {
                qualified: format!("{bound}.{name}"),
                target,
                name: name.clone(),
            })
        });
        names.collect()
    };
    modules.iter().map(of).collect()
}

impl<'a> Checker<'a> {
    pub(super) fn program(&mut self) {
        let whole = self.whole;
        for &k in whole.order {
            self.cur_mod = k;
            self.m = &whole.modules[k];
            self.templates = &whole.templates[k];
            self.first_type = self.types.len();
            self.module();
            self.leave(k);
        }
    }

    pub(super) fn module_of_type(&self, id: u32) -> usize {
        let offset = self.types[id as usize].pos.offset % self.stride;
        self.whole.files.of_offset(offset)
    }

    /// The other file a type is from; the standard type is of none.
    pub(super) fn foreign(&self, id: u32) -> Option<usize> {
        let file = Some(self.module_of_type(id));
        file.filter(|&k| k != self.cur_mod && !self.is_standard(id))
    }

    /// Keeps what the files that use this one may ask about, and forgets the names.
    fn leave(&mut self, k: usize) {
        self.typedef_names[k] = self.names_of_types();
        self.exports[k] = Names {
            types: self.declared_types(),
            funcs: std::mem::take(&mut self.funcs),
            consts: std::mem::take(&mut self.consts),
            gen_funcs: std::mem::take(&mut self.gen_funcs),
        };
        self.typedef_tys.clear();
        self.alias_names[k] = std::mem::take(&mut self.aliases);
        self.uses.clear();
        self.imports.clear();
        self.tests.clear();
        self.unknown.clear();
        self.requested.clear();
    }

    /// Every name of this file that stands for a type, `m.T` among them, for the emitter.
    fn names_of_types(&self) -> HashMap<String, Ty> {
        // bound under another name than its key: taken from a module or the standard library
        let taken = self.type_ids.iter();
        let taken = taken.filter(|(n, &id)| **n != self.types[id as usize].key);
        let taken = taken.map(|(n, &id)| (n.to_string(), Ty::Named(id)));
        let typedefs = self.typedef_tys.iter().filter(|(_, t)| **t != Ty::Err);
        let typedefs = typedefs.map(|(n, &t)| (n.to_string(), t));
        taken.chain(typedefs).collect()
    }

    /// The types this file declares, taken out of its names.
    fn declared_types(&mut self) -> HashMap<&'a str, (Pos, Option<Ty>)> {
        let types = &self.types;
        let own = self.type_ids.drain();
        let own = own.filter(|(n, id)| *n == types[*id as usize].key);
        let mut types: HashMap<&'a str, (Pos, Option<Ty>)> = own
            .map(|(n, id)| (n, (self.types[id as usize].pos, Some(Ty::Named(id)))))
            .collect();
        let typedefs = &self.typedef_tys;
        let aliased = self.typedefs.drain();
        types.extend(aliased.map(|(n, t)| (n, (t.pos, typedefs.get(n).copied()))));
        types.extend(self.gen_types.drain().map(|(n, g)| (n, (g.pos, None))));
        types
    }

    /// The `pub` functions, consts and types of the used modules, under the names the file writes.
    pub(super) fn import_names(&mut self) {
        let whole = self.whole;
        for import in &whole.imports[self.cur_mod] {
            let used = self.uses.iter().any(|u| u.target == Some(import.target));
            if !used {
                continue;
            }
            let names = &self.exports[import.target];
            if let Some(&id) = names.funcs.get(import.name.as_str()) {
                self.funcs.insert(&import.qualified, id);
            }
            if let Some(state) = names.consts.get(import.name.as_str()) {
                let state = state.clone();
                self.consts.insert(&import.qualified, state);
            }
            match names.types.get(import.name.as_str()) {
                Some(&(_, Some(Ty::Named(id)))) if self.types[id as usize].key == import.name => {
                    // never over the standard `io.IoErr`
                    self.type_ids.entry(&import.qualified).or_insert(id);
                }
                Some(&(_, Some(ty))) => {
                    self.typedef_tys.insert(&import.qualified, ty);
                }
                _ => {}
            }
        }
    }

    /// `m.name` that names nothing this file may name; `call` when it is called.
    pub(super) fn module_member(&mut self, bound: &str, name: &str, pos: Pos, call: bool) {
        // a local of that name is reported as a clash already, and so is a rejected `use`
        let Some(target) = self.user_module(bound).and_then(|u| u.target) else {
            return;
        };
        let written = format!("{bound}.{name}");
        if self.local(bound).is_some() || self.unknown.contains(&written) {
            return;
        }
        self.unknown.push(written.clone());
        let names = &self.exports[target];
        let public = &self.whole.modules[target].public;
        let generic =
            names.gen_funcs.contains_key(name) || matches!(names.types.get(name), Some((_, None)));
        let declared = self.declared_at(names, name);
        if generic && public.contains(name) {
            self.generic_import(name, pos);
        } else if let Some(at) = declared.filter(|_| !public.contains(name)) {
            self.not_public(target, name, at, pos);
        } else if names.types.contains_key(name) {
            let msg = format!("`{written}` is a type, not a value");
            self.err("R8.type_as_value", pos, msg, None);
        } else {
            let visible = names.funcs.keys().chain(names.consts.keys()).copied();
            let visible = visible.filter(|n| public.contains(*n));
            let mut visible: Vec<&str> = visible.collect();
            visible.sort_unstable();
            let near = closest(name, visible.iter().copied());
            // a module has few names: one letter off in a short one is still meant
            let short = || visible.into_iter().find(|c| one_letter_missing(name, c));
            let hint = near.or_else(short).map(|c| format!("did you mean {c}?"));
            let (id, what) = match call {
                true => ("R4.no_function", "function"),
                false => ("R4.unknown_name", "name"),
            };
            let msg = format!("`{bound}` has no {what} `{name}`");
            self.err(id, pos, msg, hint);
        }
    }

    fn generic_import(&mut self, name: &str, pos: Pos) {
        let msg = format!("`{name}` is generic; another module cannot use it yet");
        self.err("R16.generic_import", pos, msg, None);
    }

    /// `name` of file `target`, declared at `at`, is not `pub`.
    fn not_public(&mut self, target: usize, name: &str, at: Pos, pos: Pos) {
        let dotted = &self.whole.files.list[target].dotted;
        let msg = format!("`{name}` is not public in module `{dotted}`");
        let hint = format!("add pub before the declaration at {}", self.line_start(at));
        self.err("R16.not_public", pos, msg, Some(hint));
    }

    /// Reports `bound.name` at a type place when `bound` is a module of the program and this
    /// file may not name the type; `false` if it is none of that.
    pub(super) fn no_module_type(&mut self, written: &str, pos: Pos) -> bool {
        let written = generics::base_of(written);
        let Some((bound, name)) = written.split_once('.') else {
            return false;
        };
        let Some(target) = self.user_module(bound).and_then(|u| u.target) else {
            return false;
        };
        let names = &self.exports[target];
        let public = &self.whole.modules[target].public;
        let found = names.types.get(name).copied();
        if matches!(found, Some((_, Some(_)))) && public.contains(name) {
            return false;
        }
        if self.unknown.iter().any(|n| n == written) {
            return true;
        }
        self.unknown.push(written.to_string());
        match found {
            Some((at, _)) if !public.contains(name) => {
                let pos = self.word_from(pos, bound);
                self.not_public(target, name, at, pos);
            }
            Some(_) => self.generic_import(name, pos),
            None => self.unknown_module_type(target, written, pos),
        }
        true
    }

    /// `bound.name` where file `target` has no type `name`; only its `pub` types are offered.
    fn unknown_module_type(&mut self, target: usize, written: &str, pos: Pos) {
        let public = &self.whole.modules[target].public;
        let bound = written.split('.').next().unwrap_or(written);
        let types = self.exports[target].types.iter();
        let usable = types.filter(|(n, (_, t))| t.is_some() && public.contains(**n));
        let mut usable: Vec<String> = usable.map(|(n, _)| format!("{bound}.{n}")).collect();
        usable.sort_unstable();
        let hint = closest(written, usable.iter().map(String::as_str));
        let hint = hint.map(|c| format!("did you mean {c}?"));
        let msg = format!("unknown type `{written}`");
        self.err("R4.unknown_type", pos, msg, hint);
    }

    /// The place of the first whole word `word` on the line from `from` on.
    pub(super) fn word_from(&self, from: Pos, word: &str) -> Pos {
        let rest = &self.whole.files.src[self.off(from.offset)..];
        let line = rest.split('\n').next().unwrap_or(rest);
        let part = |c: char| c.is_alphanumeric() || c == '_';
        let whole = |&(i, _): &(usize, &str)| {
            !line[..i].ends_with(part) && !line[i + word.len()..].starts_with(part)
        };
        let Some((i, _)) = line.match_indices(word).find(whole) else {
            return from;
        };
        Pos {
            line: from.line,
            col: from.col + line[..i].chars().count() as u32,
            offset: from.offset + i as u32,
        }
    }

    /// The module path of the file a type is from, or in a hint the name the file binds it to.
    fn owner(&self, k: usize, pasted: bool) -> &str {
        let bound = self.uses.iter().find(|u| u.target == Some(k));
        match bound.filter(|_| pasted) {
            Some(u) => u.bound().0,
            None => &self.whole.files.list[k].dotted,
        }
    }

    /// The name of a type as a message or, `pasted`, as a hint writes it: with its module when
    /// it is from another file.
    pub(super) fn type_text(&self, id: u32, pasted: bool) -> String {
        if self.is_standard(id) {
            return self.standard_text(pasted);
        }
        let name = self.types[id as usize].name;
        let name = match self.inst_args.get(&id) {
            // an argument of another file is written like any type of it
            Some(args) => {
                let args: Vec<String> = args.iter().map(|&t| self.tn(t)).collect();
                format!("{}[{}]", generics::base_of(name), args.join(", "))
            }
            None => name.into(),
        };
        match self.foreign(id) {
            Some(k) => format!("{}.{name}", self.owner(k, pasted)),
            None => name,
        }
    }

    /// `io.IoErr`; `std.io.IoErr` where a module `io` of the program has an `IoErr` too.
    fn standard_text(&self, pasted: bool) -> String {
        if pasted {
            return self.spell(IO_ERR);
        }
        match self.a_module_shows_io_err() {
            true => format!("std.{IO_ERR}"),
            false => IO_ERR.into(),
        }
    }

    /// `type_text` without the type arguments of an instance: what stands before a variant.
    /// Has a module `io` of the program a `pub` type `IoErr`?
    pub(super) fn a_module_shows_io_err(&self) -> bool {
        let files = self.whole.files.list.iter().zip(self.whole.modules);
        let mut io = files.filter(|(file, _)| file.dotted == "io").map(|f| f.1);
        io.any(|m| m.public.contains("IoErr") && m.decls.iter().any(declares_io_err))
    }

    pub(super) fn said(&self, id: u32) -> String {
        generics::base_of(&self.type_text(id, false)).to_string()
    }

    pub(super) fn pasted(&self, id: u32) -> String {
        self.spell(generics::base_of(&self.type_text(id, true)))
    }

    fn declared_at(&self, names: &Names<'a>, name: &str) -> Option<Pos> {
        let func = names.funcs.get(name).map(|&id| self.fns[id].decl.ret.pos);
        let generic = names.gen_funcs.get(name).map(|f| f.ret.pos);
        let constant = names.consts.get(name).and_then(|c| match c {
            ConstState::Todo(v) => Some(v.pos),
            ConstState::Done(_, _, p) => Some(*p),
            ConstState::Busy => None,
        });
        let ty = names.types.get(name).map(|&(at, _)| at);
        func.or(generic).or(constant).or(ty)
    }

    /// Where `pub` goes: the first word of the line of the declaration around `p`.
    fn line_start(&self, p: Pos) -> String {
        let src = &self.whole.files.src;
        let before = &src[..self.off(p.offset)];
        let line = &src[before.rfind('\n').map_or(0, |i| i + 1)..];
        let indent = line.chars().take_while(|c| c.is_whitespace()).count() as u32;
        self.whole.files.place(p.line, indent + 1)
    }

    /// The hint for a name that only looks like a module of this file.
    pub(super) fn module_hint(&self, name: &str) -> Option<String> {
        let mut own = self.uses.iter().filter(|u| u.std_module().is_none());
        let u = own.find(|u| {
            let parts = &u.path;
            parts.last().is_some_and(|p| p == name) || (parts.len() > 1 && parts[0] == name)
        })?;
        let (bound, path) = (u.bound().0, u.path.join("."));
        if u.path.last().is_some_and(|p| p == name) {
            (bound != name).then(|| format!("`{name}` is imported as `{bound}`"))
        } else {
            Some(format!(
                "`use {path}` makes the name `{bound}`: write {bound}.name(…)"
            ))
        }
    }
}

/// A `pub` declaration: its name, how the hint keeps it from others and the types it shows.
struct Shown<'a> {
    name: String,
    keep: String,
    types: Vec<&'a TypeRef>,
}

/// What `d` shows to other files, if it is `pub`; a method of a `pub` type is as public as it.
fn shown<'a>(d: &'a Decl, public: &std::collections::HashSet<String>) -> Option<Shown<'a>> {
    let (owner, types): (&str, Vec<&TypeRef>) = match d {
        Decl::Func(f) => {
            let types = std::iter::once(&f.ret).chain(f.params.iter().map(|p| &p.ty));
            let owner = f.recv.as_ref().map_or(f.name.as_str(), |r| r.name.as_str());
            (owner, types.collect())
        }
        Decl::Struct(s) => (&s.name, s.fields.iter().map(|f| &f.ty).collect()),
        Decl::Enum(e) => {
            let fields = e.variants.iter().flat_map(|v| &v.fields);
            (&e.name, fields.map(|f| &f.ty).collect())
        }
        Decl::Const(v) => (&v.name, vec![&v.ty]),
        Decl::Typedef(t) => (&t.name, vec![&t.ty]),
        Decl::Test(_) | Decl::Use(_) => return None,
    };
    if !public.contains(owner) {
        return None;
    }
    let (name, keep) = match d {
        Decl::Func(f) if f.recv.is_some() => (
            format!("{owner}.{}", f.name),
            format!("make {} a function without pub", f.name),
        ),
        _ => (owner.to_string(), format!("keep {owner} private")),
    };
    Some(Shown { name, keep, types })
}

impl<'a> Checker<'a> {
    /// A type without `pub` in what another file sees could not be named there (R16); said
    /// once per declaration and type.
    pub(super) fn private_in_pub(&mut self) {
        let m = self.m;
        for shown in m.decls.iter().filter_map(|d| shown(d, &m.public)) {
            let mut said: Vec<&str> = Vec::new();
            for (t, w) in shown.types.iter().flat_map(|t| words(t)) {
                if !self.hidden_type(w) || said.contains(&w) {
                    continue;
                }
                said.push(w);
                let pos = self.word_from(t.pos, w);
                let msg = format!("`{}` is public but its type `{w}` is not", shown.name);
                let hint = format!("add pub to {w} or {}", shown.keep);
                self.err("R16.private_in_pub", pos, msg, Some(hint));
            }
        }
    }

    /// A type of this file without `pub`.
    fn hidden_type(&self, name: &str) -> bool {
        // another name than the key is bound to a type of a module, which is `pub`
        let declared = self.type_ids.get(name);
        let declared = declared.is_some_and(|&id| self.types[id as usize].key == name);
        let own = declared || self.typedefs.contains_key(name) || self.gen_types.contains_key(name);
        own && !self.m.public.contains(name)
    }
}

/// The names a written type is made of.
fn words(t: &TypeRef) -> impl Iterator<Item = (&TypeRef, &str)> {
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
    t.name.split(move |c| !part(c)).map(move |w| (t, w))
}

/// Does `d` declare a type called `IoErr`?
fn declares_io_err(d: &Decl) -> bool {
    let name = match d {
        Decl::Struct(s) => &s.name,
        Decl::Enum(e) => &e.name,
        Decl::Typedef(t) => &t.name,
        _ => return false,
    };
    name == "IoErr"
}
