//! The modules of a program (R16): each is checked with its own names, after the modules it
//! uses, and a name of another module is `bound.name`, resolved by the file `use` names.

use super::*;
use crate::files::{foreign_key, IO_ERR};
use crate::generics::Written;

/// A program as the checker reads it.
pub struct Whole<'a> {
    pub files: &'a Files,
    /// Declarations by file index, without the generic ones.
    pub modules: &'a [Module],
    /// The generic declarations by file index.
    pub templates: &'a [Vec<Decl>],
    /// By copy, in the order they were written.
    pub copies: &'a [Written],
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

/// The names of a module that is not being checked right now (`Checker::enter`): its own, and
/// under `bound.name` the `pub` ones of the modules it uses.
#[derive(Default)]
pub(super) struct Names<'a> {
    type_ids: HashMap<&'a str, u32>,
    pub(super) funcs: HashMap<&'a str, usize>,
    consts: HashMap<&'a str, ConstState<'a>>,
    typedefs: HashMap<&'a str, &'a TypedefDecl>,
    typedef_tys: HashMap<&'a str, Ty>,
    gen_funcs: HashMap<&'a str, &'a Func>,
    gen_types: HashMap<&'a str, GenType<'a>>,
    pub(super) aliases: HashMap<String, String>,
    std_modules: Vec<&'a str>,
    uses: Vec<&'a UseDecl>,
    tests: Vec<(&'a str, Pos)>,
    unknown: Vec<String>,
    own_types: std::ops::Range<usize>,
    accepted: Vec<bool>,
}

impl<'a> Names<'a> {
    /// Where the module declares the type and what its name stands for; a generic one stands
    /// for none.
    fn declared_type(&self, name: &str) -> Option<(Option<Pos>, Option<Ty>)> {
        if let Some(&id) = self.type_ids.get(name) {
            return Some((None, Some(Ty::Named(id))));
        }
        if let Some(t) = self.typedefs.get(name) {
            return Some((Some(t.pos), self.typedef_tys.get(name).copied()));
        }
        let generic = self.gen_types.get(name)?;
        Some((Some(generic.pos), None))
    }

    /// The names of the types the module declares: they have no `.`.
    fn type_names(&self) -> impl Iterator<Item = &'a str> + '_ {
        let ids = self.type_ids.keys().chain(self.typedefs.keys());
        ids.chain(self.gen_types.keys()).copied()
    }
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
    /// Every step runs over all modules before the next: an instance stands in the module of its
    /// declaration and may be of types of the modules that use it.
    pub(super) fn program(&mut self) {
        self.each_module(Self::declare_types);
        self.each_module(Self::fields_and_variants);
        self.each_module(Self::declare_values);
        self.containment();
        self.each_module(Self::private_in_pub);
        self.each_module(Self::bodies);
    }

    fn each_module(&mut self, step: fn(&mut Self)) {
        for &k in self.whole.order {
            self.enter(k);
            step(self);
            self.swap_names(k);
        }
    }

    fn enter(&mut self, k: usize) {
        self.cur_mod = k;
        self.m = &self.whole.modules[k];
        self.templates = &self.whole.templates[k];
        self.swap_names(k);
    }

    /// Exchanges the names in use with those kept for file `k`.
    fn swap_names(&mut self, k: usize) {
        use std::mem::swap;
        let names = &mut self.stored[k];
        swap(&mut self.type_ids, &mut names.type_ids);
        swap(&mut self.funcs, &mut names.funcs);
        swap(&mut self.consts, &mut names.consts);
        swap(&mut self.typedefs, &mut names.typedefs);
        swap(&mut self.typedef_tys, &mut names.typedef_tys);
        swap(&mut self.gen_funcs, &mut names.gen_funcs);
        swap(&mut self.gen_types, &mut names.gen_types);
        swap(&mut self.aliases, &mut names.aliases);
        swap(&mut self.imports, &mut names.std_modules);
        swap(&mut self.uses, &mut names.uses);
        swap(&mut self.tests, &mut names.tests);
        swap(&mut self.unknown, &mut names.unknown);
        swap(&mut self.own_types, &mut names.own_types);
        swap(&mut self.accepted, &mut names.accepted);
    }

    /// The type of file `k` with the key `key`.
    pub(super) fn type_of_key(&self, k: usize, key: &str) -> Option<u32> {
        let own = k == self.cur_mod;
        let ids = if own {
            &self.type_ids
        } else {
            &self.stored[k].type_ids
        };
        ids.get(key).copied()
    }

    /// The instance `key` of a generic function of file `k`.
    pub(super) fn fn_of_key(&self, k: usize, key: &str) -> Option<usize> {
        let own = k == self.cur_mod;
        let ids = if own {
            &self.funcs
        } else {
            &self.stored[k].funcs
        };
        ids.get(key).copied()
    }

    /// The generic type `name` of file `k`.
    pub(super) fn generic_of_key(&self, k: usize, name: &str) -> Option<(&'a str, &GenType<'a>)> {
        let own = k == self.cur_mod;
        let types = if own {
            &self.gen_types
        } else {
            &self.stored[k].gen_types
        };
        types.get_key_value(name).map(|(n, g)| (*n, g))
    }

    /// The file of a place, also of one in a copy.
    pub(super) fn module_at(&self, pos: Pos) -> usize {
        self.whole.files.of_offset(pos.offset % self.stride)
    }

    /// The file and the name of the declaration that file `home` writes as `written`.
    pub(super) fn declaration(&self, home: usize, written: &str) -> (usize, String) {
        let mut imports = self.whole.imports[home].iter();
        match imports.find(|i| i.qualified == written) {
            Some(i) => (i.target, i.name.clone()),
            None => (home, written.to_string()),
        }
    }

    /// The type that file `home` writes as `written`, in a text of this file: a hint (`pasted`)
    /// names its module as this file binds it.
    fn declared_text(&self, home: usize, written: &str, pasted: bool) -> String {
        let (k, name) = self.declaration(home, written);
        match k == self.cur_mod {
            true => name,
            false => format!("{}.{name}", self.owner(k, pasted)),
        }
    }

    /// A type text of a declaration of file `home` as this file writes it in a hint; `params`
    /// are the type parameters of the declaration.
    pub(super) fn text_from(&self, home: usize, text: &str, params: &[&str]) -> String {
        if home == self.cur_mod {
            return text.to_string();
        }
        let of_file = |w: &str| {
            let declares = |k: usize, n: &str| self.stored[k].declared_type(n).is_some();
            let (k, name) = self.declaration(home, w);
            !params.contains(&w) && k != self.cur_mod && declares(k, &name)
        };
        let part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.');
        let mut out = String::new();
        let mut rest = text;
        while !rest.is_empty() {
            let (word, tail) = rest.split_at(rest.find(|c| !part(c)).unwrap_or(rest.len()));
            match of_file(word) {
                true => out.push_str(&self.declared_text(home, word, true)),
                false => out.push_str(word),
            }
            let other = tail.find(part).unwrap_or(tail.len());
            out.push_str(&tail[..other]);
            rest = &tail[other..];
        }
        out
    }

    /// A generic type of file `k` in a message.
    pub(super) fn generic_text(&self, k: usize, name: &str) -> String {
        self.declared_text(k, name, false)
    }

    pub(super) fn module_of_type(&self, id: u32) -> usize {
        self.module_at(self.types[id as usize].pos)
    }

    /// The other file a type is from; the standard type is of none.
    pub(super) fn foreign(&self, id: u32) -> Option<usize> {
        let file = Some(self.module_of_type(id));
        file.filter(|&k| k != self.cur_mod && !self.is_standard(id))
    }

    /// Every name of file `k` that stands for a type, `m.T` among them, for the emitter.
    pub(super) fn names_of_types(&self, k: usize) -> HashMap<String, Ty> {
        let names = &self.stored[k];
        // bound under another name than its key: taken from a module or the standard library
        let taken = names.type_ids.iter();
        let taken = taken.filter(|(n, &id)| **n != self.types[id as usize].key);
        let taken = taken.map(|(n, &id)| (n.to_string(), Ty::Named(id)));
        let typedefs = names.typedef_tys.iter().filter(|(_, t)| **t != Ty::Err);
        let typedefs = typedefs.map(|(n, &t)| (n.to_string(), t));
        taken.chain(typedefs).collect()
    }

    /// The names of the used modules this file may write.
    fn used_names(&self) -> Vec<&'a Import> {
        let used = |i: &&Import| self.uses.iter().any(|u| u.target == Some(i.target));
        let all = self.whole.imports[self.cur_mod].iter();
        all.filter(used).collect()
    }

    /// The `pub` types and generic declarations of the used modules, under the names the file
    /// writes.
    pub(super) fn import_types(&mut self) {
        for import in self.used_names() {
            let (names, name) = (&self.stored[import.target], import.name.as_str());
            if let Some(&f) = names.gen_funcs.get(name) {
                self.gen_funcs.insert(&import.qualified, f);
            }
            if let Some(g) = names.gen_types.get(name) {
                self.gen_types.insert(&import.qualified, g.imported());
            }
            match names.declared_type(name) {
                Some((None, Some(Ty::Named(id)))) => {
                    // never over the standard `io.IoErr`
                    self.type_ids.entry(&import.qualified).or_insert(id);
                }
                Some((_, Some(ty))) => {
                    self.typedef_tys.insert(&import.qualified, ty);
                }
                _ => {}
            }
        }
    }

    /// The `pub` functions and consts of the used modules, whose values are known by now.
    pub(super) fn import_values(&mut self) {
        for import in self.used_names() {
            let (names, name) = (&self.stored[import.target], import.name.as_str());
            if let Some(&id) = names.funcs.get(name) {
                self.funcs.insert(&import.qualified, id);
            }
            if let Some(state) = names.consts.get(name) {
                self.consts.insert(&import.qualified, state.clone());
            }
        }
        self.name_types_of_derived();
    }

    /// The bodies that the compiler writes name types by their keys.
    fn name_types_of_derived(&mut self) {
        let whole = self.whole;
        if !self.has_derived_bodies(self.cur_mod) {
            return;
        }
        let derived = whole.copies.iter().filter(|c| c.derived);
        for (_, key) in derived.flat_map(|c| &c.types) {
            let named = foreign_key(&mut key.as_str());
            let id = named.and_then(|(k, name)| self.type_of_key(k, name));
            if let Some(id) = id {
                self.type_ids.entry(key).or_insert(id);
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
        let names = &self.stored[target];
        let public = &self.whole.modules[target].public;
        let declared = self.declared_at(names, name);
        // nobody can make a name of the standard library public
        let own = self.whole.files.list[target].std.is_none();
        if let Some(at) = declared.filter(|_| own && !public.contains(name)) {
            self.not_public(target, name, at, pos);
        } else if let Some(t) = self.typedef_of(&written) {
            self.report_typedef(&written, pos, t, None, None);
        } else if names.declared_type(name).is_some() {
            let msg = format!("`{written}` is a type, not a value");
            self.err("R8.type_as_value", pos, msg, None);
        } else {
            let visible = names.funcs.keys().chain(names.consts.keys());
            let visible = visible.chain(names.gen_funcs.keys()).copied();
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

    /// `name` of file `target`, declared at `at`, is not `pub`.
    fn not_public(&mut self, target: usize, name: &str, at: Pos, pos: Pos) {
        let dotted = &self.whole.files.list[target].dotted;
        let msg = format!("`{name}` is not public in module `{dotted}`");
        let place = self.line_start(at);
        let hint = match self.is_extern(at) {
            true => {
                format!("it is a C function: call it in a pub function of `{dotted}` ({place})")
            }
            false => format!("add pub before the declaration at {place}"),
        };
        self.err("R16.not_public", pos, msg, Some(hint));
    }

    /// Does the file name a type of the module `name` without a `use` line for it?
    pub(super) fn lacks_use(&self, name: &str) -> bool {
        self.whole.modules[self.cur_mod].missing.contains(name)
    }

    /// Reports `bound.name` at a type place when `bound` is a module of the program and this
    /// file may not name the type; `false` if it is none of that.
    pub(super) fn no_module_type(&mut self, written: &str, pos: Pos) -> bool {
        let written = generics::base_of(written);
        let unbound = written.strip_prefix("_.").and_then(|w| w.split_once('.'));
        if let Some((module, _)) = unbound.filter(|(m, _)| self.lacks_use(m)) {
            self.not_imported(module, self.word_from(pos, module));
            return true;
        }
        let Some((bound, name)) = written.split_once('.') else {
            return false;
        };
        let Some(target) = self.user_module(bound).and_then(|u| u.target) else {
            return false;
        };
        let names = &self.stored[target];
        let public = &self.whole.modules[target].public;
        let found = names.declared_type(name).is_some();
        if found && public.contains(name) {
            return false;
        }
        let at = self.declared_at(names, name).filter(|_| found);
        if self.unknown.iter().any(|n| n == written) {
            return true;
        }
        self.unknown.push(written.to_string());
        match at {
            Some(at) => {
                let pos = self.word_from(pos, bound);
                self.not_public(target, name, at, pos);
            }
            None if self.is_removed_command(target, name) => self.removed_command(written, pos),
            None => self.unknown_module_type(target, written, pos),
        }
        true
    }

    /// `bound.name` where file `target` has no type `name`; only its `pub` types are offered.
    fn unknown_module_type(&mut self, target: usize, written: &str, pos: Pos) {
        let public = &self.whole.modules[target].public;
        let bound = written.split('.').next().unwrap_or(written);
        let usable = self.stored[target].type_names();
        let usable = usable.filter(|n| public.contains(*n));
        let mut usable: Vec<String> = usable.map(|n| format!("{bound}.{n}")).collect();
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
        let files = &self.whole.files.list;
        let bound = self.uses.iter().find(|u| u.target == Some(k));
        // a standard module is written as the program binds it, unless a module of its own
        // has that name
        let standard = |name: &str| {
            files[k].dotted.starts_with("std.") && files.iter().all(|f| f.dotted != name)
        };
        match bound.map(|u| u.bound().0) {
            Some(name) if pasted || standard(name) => name,
            _ => &files[k].dotted,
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
        let ty = names.declared_type(name).and_then(|(at, ty)| match ty {
            Some(Ty::Named(id)) if at.is_none() => Some(self.types[id as usize].pos),
            _ => at,
        });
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
            let owner = f
                .recv
                .as_ref()
                .map_or(f.name.as_str(), |r| generics::base_of(&r.name));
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
    fn private_in_pub(&mut self) {
        let m = self.m;
        let decls = m.decls.iter().chain(self.templates);
        for shown in decls.filter_map(|d| shown(d, &m.public)) {
            let mut said: Vec<&str> = Vec::new();
            // a copy of generic text names the types of its instance, which its users chose
            let stride = self.stride;
            let written = shown.types.iter().filter(|t| t.pos.offset < stride);
            for (t, w) in written.flat_map(|t| words(t)) {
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
        // `m.T` and the standard `io.IoErr` are of another file
        let own = self.type_ids.contains_key(name)
            || self.typedefs.contains_key(name)
            || self.gen_types.contains_key(name);
        own && !name.contains('.') && !self.m.public.contains(name)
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
