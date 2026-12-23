//! The modules of a program (R16): each is checked with its own names, after the modules it
//! uses, and a name of another module is `bound.name`, resolved by the file `use` names.

use super::*;

/// A program as the checker reads it.
pub struct Whole<'a> {
    pub files: &'a Files,
    /// Declarations by file index, without the generic ones.
    pub modules: &'a [Module],
    /// The generic declarations by file index.
    pub templates: &'a [Vec<Decl>],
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
    types: HashMap<&'a str, Pos>,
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

    /// The other file a type is from. A standard type, which has a dot in its name, is of none.
    pub(super) fn foreign(&self, id: u32) -> Option<usize> {
        let name = self.types[id as usize].name;
        let standard = name.split('[').next().is_some_and(|n| n.contains('.'));
        Some(self.module_of_type(id)).filter(|&k| k != self.cur_mod && !standard)
    }

    /// Keeps what the files that use this one may ask about, and forgets the names.
    fn leave(&mut self, k: usize) {
        let types = self.type_ids.drain();
        let types = types.map(|(n, id)| (n, self.types[id as usize].pos));
        let mut types: HashMap<&'a str, Pos> = types.collect();
        types.extend(self.typedefs.drain().map(|(n, t)| (n, t.pos)));
        types.extend(self.gen_types.drain().map(|(n, g)| (n, g.pos)));
        self.exports[k] = Names {
            funcs: std::mem::take(&mut self.funcs),
            consts: std::mem::take(&mut self.consts),
            gen_funcs: std::mem::take(&mut self.gen_funcs),
            types,
        };
        let typedefs = self.typedef_tys.drain().filter(|(_, t)| *t != Ty::Err);
        self.typedef_names[k] = typedefs.map(|(n, t)| (n.to_string(), t)).collect();
        self.alias_names[k] = std::mem::take(&mut self.aliases);
        self.uses.clear();
        self.imports.clear();
        self.tests.clear();
        self.unknown.clear();
        self.requested.clear();
    }

    /// The `pub` functions and consts of the used modules, under the names the file writes.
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
        let dotted = &self.whole.files.list[target].dotted;
        let declared = self.declared_at(names, name);
        if names.types.contains_key(name) {
            let msg = format!("unknown type `{written}`");
            self.err("R4.unknown_type", pos, msg, None);
        } else if names.gen_funcs.contains_key(name) && public.contains(name) {
            let msg = format!("`{name}` is generic; another module cannot use it yet");
            self.err("R16.generic_import", pos, msg, None);
        } else if let Some(at) = declared {
            let msg = format!("`{name}` is not public in module `{dotted}`");
            let hint = format!("add pub before the declaration at {}", self.line_start(at));
            self.err("R16.not_public", pos, msg, Some(hint));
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

    fn declared_at(&self, names: &Names<'a>, name: &str) -> Option<Pos> {
        let func = names.funcs.get(name).map(|&id| self.fns[id].decl.ret.pos);
        let generic = names.gen_funcs.get(name).map(|f| f.ret.pos);
        let constant = names.consts.get(name).and_then(|c| match c {
            ConstState::Todo(v) => Some(v.pos),
            ConstState::Done(_, _, p) => Some(*p),
            ConstState::Busy => None,
        });
        func.or(generic).or(constant)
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
