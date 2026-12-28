//! C names that depend only on what they name, never on a running number: a change of one
//! declaration leaves the C of the others as it was. For the same reason the C of a function counts
//! lines from the start of its declaration; the starts are constants beside the functions.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use super::types::{cid, sanitize};
use super::{c_string, hidden, Unit};
use crate::ast::Decl;
use crate::checker::{Info, Ty};
use crate::files::{Files, IO_ERR};

/// A longer name of a composed type ends in a hash instead.
const LONGEST: usize = 60;
/// How much of a text a name with a hash shows.
const SHOWN: usize = 40;

/// Hands out every C name once. Two texts with the same hash get different names.
#[derive(Default)]
pub(super) struct Taken(HashSet<String>);

impl Taken {
    pub(super) fn unique(&mut self, name: String) -> String {
        let more = (2..).map(|n| format!("{name}_{n}"));
        let free = std::iter::once(name.clone())
            .chain(more)
            .find(|n| !self.0.contains(n))
            .expect("there is always a next number");
        self.0.insert(free.clone());
        free
    }
}

pub(super) fn hash(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// A name for any text: its start to read, its hash to tell it from others.
pub(super) fn hashed(text: &str) -> String {
    let shown: String = sanitize(text).chars().take(SHOWN).collect();
    format!("{shown}_{:016x}", hash(text))
}

/// What stands in the C names of file `k`: nothing for the start file, `3net4http_` for the module
/// `net.http`. No name of a program starts with a digit.
pub(super) fn module_prefix(files: &Files, k: usize) -> String {
    if k == 0 {
        return String::new();
    }
    let parts = files.list[k].dotted.split('.');
    let parts: String = parts.map(|p| format!("{}{p}", p.len())).collect();
    parts + "_"
}

/// The key of an instance (`Pair[int,#1#P]`) with the path of a module in place of its number.
pub(super) fn stable_key(files: &Files, key: &str) -> String {
    let mut parts = key.split('#');
    let mut text = parts.next().unwrap_or_default().to_string();
    while let (Some(file), Some(rest)) = (parts.next(), parts.next()) {
        let file = file.parse().ok().and_then(|k: usize| files.list.get(k));
        let path = file.map_or("", |f| f.dotted.as_str());
        text.push_str(&format!("#{path}#{rest}"));
    }
    text
}

/// The name part of every type (`Item`, `__LO4Item` for `[]?Item`), as the helpers of the type and
/// its C struct carry it.
pub(super) fn type_names(files: &Files, info: &Info, taken: &mut Taken) -> HashMap<Ty, String> {
    let mut namer = TypeNamer {
        files,
        info,
        taken,
        names: HashMap::new(),
    };
    // the types that get no code come last, so they never take a name from another
    let (hidden, shown): (Vec<Ty>, Vec<Ty>) =
        all_types(info).partition(|t| info.hidden.contains(t));
    for t in shown.into_iter().chain(hidden) {
        namer.name(t);
    }
    namer.names
}

/// Every type of the program that is not a primitive one, in the order of the checker.
pub(super) fn all_types(info: &Info) -> impl Iterator<Item = Ty> {
    let table = |count: usize, kind: fn(u32) -> Ty| (0..count as u32).map(kind);
    table(info.types.len(), Ty::Named)
        .chain(table(info.opts.len(), Ty::Opt))
        .chain(table(info.ress.len(), Ty::Res))
        .chain(table(info.lists.len(), Ty::List))
        .chain(table(info.maps.len(), Ty::Map))
        .chain(table(info.ftys.len(), Ty::Func))
}

struct TypeNamer<'a> {
    files: &'a Files,
    info: &'a Info,
    taken: &'a mut Taken,
    names: HashMap<Ty, String>,
}

impl TypeNamer<'_> {
    fn name(&mut self, t: Ty) -> String {
        if let Some(name) = self.names.get(&t) {
            return name.clone();
        }
        let name = match t {
            Ty::Named(id) => self.declared(id as usize),
            _ => self.composed(t),
        };
        let name = self.taken.unique(name);
        self.names.insert(t, name.clone());
        name
    }

    /// An instance of a generic type starts with `0`, which no other name does.
    fn declared(&self, id: usize) -> String {
        let name = &self.info.types[id].name;
        if name == IO_ERR {
            return cid(name);
        }
        let module = module_prefix(self.files, self.info.type_modules[id]);
        if name.contains('[') {
            let key = module + &stable_key(self.files, name);
            return format!("0{}", hashed(&key));
        }
        module + &cid(name)
    }

    fn composed(&mut self, t: Ty) -> String {
        let info = self.info;
        let name = match t {
            Ty::Opt(i) => format!("__O{}", self.part(info.opts[i as usize])),
            Ty::List(i) => format!("__L{}", self.part(info.lists[i as usize])),
            Ty::Res(i) => {
                let (value, error) = info.ress[i as usize];
                format!("__R{}{}", self.part(value), self.part(error))
            }
            Ty::Map(i) => {
                let (key, value) = info.maps[i as usize];
                format!("__M{}{}", self.part(key), self.part(value))
            }
            Ty::Func(i) => {
                let (ret, params) = &info.ftys[i as usize];
                let mut name = format!("__F{}", self.part(*ret));
                for &(t, is_mut) in params {
                    name.push_str(if is_mut { "P" } else { "" });
                    name.push_str(&self.part(t));
                }
                name + "E"
            }
            t => unreachable!("{t:?} is not composed"),
        };
        if name.len() <= LONGEST {
            return name;
        }
        format!("__{}", hashed(&name[2..]))
    }

    /// A type within the name of another: no two types give the same letters.
    fn part(&mut self, t: Ty) -> String {
        match t {
            Ty::Named(_) => {
                let name = self.name(t);
                format!("{}{name}", name.len())
            }
            Ty::Opt(_) | Ty::List(_) | Ty::Res(_) | Ty::Map(_) | Ty::Func(_) => {
                self.name(t)[2..].to_string()
            }
            Ty::Num(n) => n.name().to_string(),
            Ty::Int => "int".into(),
            Ty::Bool => "bool".into(),
            Ty::Str => "str".into(),
            Ty::Rune => "rune".into(),
            Ty::Void => "void".into(),
            Ty::IntLit => "intlit".into(),
            Ty::FloatLit => "floatlit".into(),
            Ty::Err => "err".into(),
        }
    }
}

/// Where a declaration with code starts, and the name of the constant that says so in C.
struct Start {
    line: u32,
    offset: u32,
    name: String,
}

/// A value that the C of a function refers to by name, because it changes with the lines above.
pub(super) enum Constant {
    Number(u32),
    Text(String),
}

/// The starts of all declarations, and the constants used so far, by name.
#[derive(Default)]
pub(super) struct Places {
    starts: Vec<Start>,
    used: RefCell<BTreeMap<String, Constant>>,
}

impl Places {
    pub(super) fn new(unit: &Unit, taken: &mut Taken) -> Places {
        let mut starts: Vec<Start> = Vec::new();
        for (k, module) in unit.modules.iter().enumerate() {
            let prefix = module_prefix(unit.files, k);
            for (pos, name) in module.decls.iter().filter_map(start_of) {
                starts.push(Start {
                    line: pos.line,
                    offset: pos.offset % unit.info.stride,
                    name: format!("{prefix}{name}"),
                });
            }
        }
        // the instances of a generic declaration start where it does
        starts.sort_by_key(|s| s.line);
        starts.dedup_by_key(|s| s.line);
        for s in &mut starts {
            s.name = taken.unique(format!("dat_{}", s.name));
        }
        Places {
            starts,
            used: RefCell::default(),
        }
    }

    /// `line` as C, counted from the start of the declaration it is in.
    pub(super) fn line(&self, line: u32) -> String {
        let start = self.start(line);
        self.relative(start.name.clone(), start.line, line)
    }

    /// The byte offset `offset` on `line` as C.
    pub(super) fn offset(&self, line: u32, offset: u32) -> String {
        let start = self.start(line);
        self.relative(format!("{}_offset", start.name), start.offset, offset)
    }

    /// The name of the constant `name` with `text`.
    pub(super) fn text(&self, name: String, text: String) -> String {
        let constant = Constant::Text(text);
        self.used.borrow_mut().insert(name.clone(), constant);
        name
    }

    pub(super) fn take(&self) -> BTreeMap<String, Constant> {
        self.used.take()
    }

    fn start(&self, line: u32) -> &Start {
        let after = self.starts.partition_point(|s| s.line <= line);
        &self.starts[after.checked_sub(1).expect("code is in a declaration")]
    }

    fn relative(&self, name: String, start: u32, value: u32) -> String {
        let c = format!("{name} + {}", value - start);
        self.used.borrow_mut().insert(name, Constant::Number(start));
        c
    }
}

/// The position and the name of a declaration that can hold code; `None` for the others.
fn start_of(d: &Decl) -> Option<(crate::diag::Pos, String)> {
    // `max` for the instance `max[int]`
    let generic = |name: &str| sanitize(name.split('[').next().unwrap_or_default());
    match d {
        Decl::Func(f) if hidden(f) => None,
        Decl::Struct(s) if s.name.contains('$') => None,
        Decl::Func(f) => {
            let of_type = f.recv.as_ref().map(|r| generic(&r.name) + "_");
            Some((f.pos, of_type.unwrap_or_default() + &generic(&f.name)))
        }
        Decl::Const(v) => Some((v.pos, sanitize(&v.name))),
        Decl::Struct(s) => Some((s.pos, generic(&s.name))),
        Decl::Test(t) => Some((t.pos, hashed(&t.name))),
        Decl::Enum(_) | Decl::Typedef(_) | Decl::Use(_) => None,
    }
}

impl Constant {
    /// For a program of one file: the C compiler sees the same numbers as if they stood in the code.
    pub(super) fn inside(&self, name: &str) -> String {
        match self {
            Constant::Number(n) => format!("enum {{ {name} = {n} }};\n"),
            Constant::Text(t) => format!("static {} = {};\n", self.head(name), c_text(t)),
        }
    }

    /// For the other parts of a program.
    pub(super) fn declaration(&self, name: &str) -> String {
        format!("extern {};\n", self.head(name))
    }

    pub(super) fn definition(&self, name: &str) -> String {
        let value = match self {
            Constant::Number(n) => n.to_string(),
            Constant::Text(t) => c_text(t),
        };
        format!("{} = {value};\n", self.head(name))
    }

    fn head(&self, name: &str) -> String {
        match self {
            Constant::Number(_) => format!("const int {name}"),
            Constant::Text(_) => format!("const char {name}[]"),
        }
    }
}

fn c_text(text: &str) -> String {
    c_string(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What happens when two types have the same hash.
    #[test]
    fn equal_names_become_different() {
        let mut taken = Taken::default();
        let names = ["a", "a_2", "a", "a"].map(|n| taken.unique(n.into()));
        assert_eq!(names, ["a", "a_2", "a_3", "a_4"]);
    }
}
