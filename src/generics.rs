//! Generic declarations become code by copying (R27): the checker asks for an instance (a
//! function `max[int]`, a type `Pair[int,str]` with its methods), this module writes the copy
//! of the declaration with the type parameters replaced, and the checker and the backend see
//! an ordinary declaration. A copy keeps the line and column of its template, so a message
//! points into the generic text; its byte offsets are moved by a multiple of `stride`, so every
//! copy has spans of its own (the checker and the backend key their facts by span).

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use crate::ast::*;
use crate::diag::{Diag, Pos};
use crate::{lexer, parser};

/// An instance the checker asks for.
#[derive(Debug, Clone)]
pub struct Request {
    /// `true` for a type (with its methods), `false` for a function.
    pub is_type: bool,
    /// The file of the generic declaration, which is the file of the instance.
    pub module: usize,
    /// The name of the generic declaration.
    pub generic: String,
    /// The name of the instance as the checker looks it up: `max[int]`, `Pair[int,str]`.
    pub key: String,
    /// The name of the instance in messages: `Pair[int, str]`.
    pub display: String,
    /// The type arguments in the spelling of keys.
    pub args: Vec<String>,
    /// Where the instance was asked for.
    pub pos: Pos,
    /// What the compiler writes instead of a copy of the declaration.
    pub derived: Option<Derived>,
}

/// An instance that depends on what its type is made of (`checker/derive.rs`).
#[derive(Debug, Clone)]
pub enum Derived {
    /// A function in difficulty, and the keys of the types that it calls `T0`, `T1`, ….
    Body {
        text: String,
        env: Vec<(String, String)>,
    },
    NoForm(Vec<NoForm>),
}

/// The message for a type without a form in JSON or on a command line.
#[derive(Debug, Clone)]
pub struct NoForm {
    pub id: &'static str,
    /// `None`: where the program asked for the instance.
    pub at: Option<Pos>,
    pub msg: String,
    pub hint: String,
}

/// A declaration that was written for an instance.
pub struct Written {
    /// What the opaque types of the generic declaration stand for (`Templates::opaque_args`), or
    /// the types of a derived text.
    pub types: Vec<(String, String)>,
    pub derived: bool,
}

/// The type arguments at a place in the text of the program, where the type parameters around it
/// are their opaque types.
#[derive(Debug)]
pub struct Flow {
    /// The file of the generic declaration.
    pub module: usize,
    pub generic: String,
    pub args: Vec<String>,
    pub pos: Pos,
}

/// The most text the checker reads in the types of all instances (R27). It reads all of them once
/// per level of instances that ask for instances, so this also bounds long chains.
pub const MAX_TEXT: usize = 30_000_000;

/// How type parameters flow into the type parameters of the declarations they are used for. The
/// instances are without end exactly if a circle of these flows makes a type larger, so this
/// needs no limit and is known from the declarations alone.
#[derive(Default)]
pub struct Growth {
    edges: Vec<Edge>,
    known: HashSet<(String, String, bool)>,
    /// The declarations on such circles.
    stopped: HashSet<Owner>,
}

/// A generic declaration: the mark of its file (`Files::mark`) and its name.
type Owner = (String, String);

struct Edge {
    /// The file of the place.
    module: usize,
    /// The opaque keys of the two type parameters.
    from: String,
    to: String,
    grows: bool,
    pos: Pos,
}

impl Growth {
    /// `module` is the file of the place, `templates` those of the file of the declaration.
    pub fn add(&mut self, flow: Flow, module: usize, templates: &Templates) {
        let params = templates.opaque_keys(&flow.generic);
        for (to, arg) in params.iter().zip(&flow.args) {
            for from in idents(arg).into_iter().filter(|w| w.contains('$')) {
                let grows = *arg != from;
                if self.known.insert((from.clone(), to.clone(), grows)) {
                    self.edges.push(Edge {
                        module,
                        from,
                        to: to.clone(),
                        grows,
                        pos: flow.pos,
                    });
                }
            }
        }
    }

    pub fn known(&self) -> usize {
        self.edges.len()
    }

    /// Finds the circles again, after new flows.
    pub fn update(&mut self) {
        let mut stopped = HashSet::new();
        for e in self.endless() {
            let circle = self.circle(e).into_iter();
            stopped.extend(circle.map(|(mark, name)| (mark.to_string(), name.to_string())));
        }
        self.stopped = stopped;
    }

    /// Whether an instance of `generic` gets nothing it asks for. The program itself still gets
    /// everything, so that its other messages stay true.
    pub fn stops(&self, templates: &Templates, generic: &str) -> bool {
        (self.stopped).contains(&(templates.mark.clone(), generic.to_string()))
    }

    fn endless(&self) -> Vec<&Edge> {
        let circular = |e: &&Edge| {
            e.grows
                && self
                    .reached(&*e.to, |e| (&*e.from, &*e.to))
                    .contains(&*e.from)
        };
        let mut found: Vec<&Edge> = self.edges.iter().filter(circular).collect();
        found.sort_by_key(|e| e.pos.offset);
        found
    }

    /// The declarations that ask for each other around `e`.
    fn circle<'e>(&'e self, e: &'e Edge) -> HashSet<(&'e str, &'e str)> {
        let (from, to) = (owner(&e.from), owner(&e.to));
        let ahead = self.reached(to, |e| (owner(&e.from), owner(&e.to)));
        let behind = self.reached(from, |e| (owner(&e.to), owner(&e.from)));
        ahead.intersection(&behind).copied().collect()
    }

    /// All nodes that `start` leads to, itself included.
    fn reached<'s, N: Copy + Eq + Hash>(
        &'s self,
        start: N,
        ends: impl Fn(&'s Edge) -> (N, N),
    ) -> HashSet<N> {
        let mut next: HashMap<N, Vec<N>> = HashMap::new();
        for e in &self.edges {
            let (from, to) = ends(e);
            next.entry(from).or_default().push(to);
        }
        let mut found = HashSet::from([start]);
        let mut open = vec![start];
        while let Some(node) = open.pop() {
            let new = next.get(&node).into_iter().flatten();
            open.extend(new.filter(|n| found.insert(**n)));
        }
        found
    }

    /// One message for the declarations that ask for each other, at the first place that makes a
    /// type larger.
    pub fn diags(&self, templates: &[Templates]) -> Vec<Diag> {
        let mut told = HashSet::new();
        let mut out = Vec::new();
        for e in self.endless() {
            let (_, name) = owner(&e.to);
            if told.contains(&owner(&e.to)) {
                continue;
            }
            told.extend(self.circle(e));
            let msg = format!("the instances of `{name}` nest deeper than 16 levels");
            let mut diag = Diag::new("R27.instance_depth", e.pos, msg);
            diag.hint = templates[e.module].method_at(e.pos.offset).map(|m| {
                format!("every type has all its methods; write `{m}` as a function, made only where it is called")
            });
            out.push(diag);
        }
        out
    }
}

/// The declaration of a type parameter: the mark `#1#` and `f` for `#1#$f$T`.
fn owner(key: &str) -> (&str, &str) {
    let (mark, key) = key.split_at(key.find('$').unwrap_or(0));
    let name = key.trim_start_matches('$').split('$').next();
    (mark, name.unwrap_or(""))
}

/// The length of what replaces `words`.
pub fn replaced_len(words: impl IntoIterator<Item = String>, env: &[(String, String)]) -> usize {
    let len = |w: String| {
        env.iter()
            .find(|(n, _)| *n == w)
            .map_or(0, |(_, a)| a.len())
    };
    words.into_iter().map(len).sum()
}

/// The generic declarations of a module: functions, structs, enums and their methods.
#[derive(Default)]
pub struct Templates {
    pub decls: Vec<Decl>,
    /// `Files::mark` of the module.
    pub mark: String,
}

/// The base name of a type `Pair[int,str]` or `Pair`.
pub fn base_of(name: &str) -> &str {
    name.split('[').next().unwrap_or(name)
}

/// The generic functions and types `m` declares.
pub fn generic_decls(m: &Module) -> Vec<String> {
    let method = |d: &Decl| matches!(d, Decl::Func(f) if f.recv.is_some());
    let generic = |d: &&Decl| !tparams_of(d).is_empty() && !method(d);
    let decls = m.decls.iter().filter(generic);
    decls.map(|d| type_name(d).to_string()).collect()
}

/// The names `m` may call generic ones of its modules by: `util.max`. `generics` holds those of
/// each file.
pub fn qualified(m: &Module, generics: &[Vec<String>]) -> HashSet<String> {
    let uses = m.decls.iter().filter_map(|d| match d {
        Decl::Use(u) => u.target.map(|target| (u.bound().0, target)),
        _ => None,
    });
    let names = uses.flat_map(|(bound, k)| {
        generics[k]
            .iter()
            .map(move |name| format!("{bound}.{name}"))
    });
    names.collect()
}

/// Takes the generic declarations out of a module: a function or type with type parameters
/// and the methods of such a type.
pub fn split(m: Module, mark: String) -> (Templates, Module) {
    let generic: Vec<String> = m
        .decls
        .iter()
        .filter_map(|d| match d {
            Decl::Struct(s) if !s.tparams.is_empty() => Some(s.name.clone()),
            Decl::Enum(e) if !e.tparams.is_empty() => Some(e.name.clone()),
            _ => None,
        })
        .collect();
    let (mut t, mut rest) = (Vec::new(), Vec::new());
    for d in m.decls {
        let is_template = match &d {
            Decl::Func(f) => match &f.recv {
                Some(r) => generic.iter().any(|g| g == base_of(&r.name)),
                None => !f.tparams.is_empty(),
            },
            Decl::Struct(s) => !s.tparams.is_empty(),
            Decl::Enum(e) => !e.tparams.is_empty(),
            _ => false,
        };
        if is_template {
            t.push(d)
        } else {
            rest.push(d)
        }
    }
    let (public, headers, missing) = (m.public, m.headers, m.missing);
    (
        Templates { decls: t, mark },
        Module {
            decls: rest,
            public,
            headers,
            missing,
            second_names: Vec::new(),
        },
    )
}

/// The key of the type that stands for a type parameter inside its own declaration: the
/// checker checks a generic body once, with these opaque types (R27). `$` is not a letter of
/// a name, so no program can spell them; one with two `$` is ordered.
pub fn opaque_key(owner: &str, param: &TParam) -> String {
    let ordered = matches!(&param.bound, Some((b, _)) if b == "ordered");
    format!("{}{owner}${}", if ordered { "$$" } else { "$" }, param.name)
}

fn tparams_of(d: &Decl) -> &[TParam] {
    match d {
        Decl::Func(f) => &f.tparams,
        Decl::Struct(s) => &s.tparams,
        Decl::Enum(e) => &e.tparams,
        _ => &[],
    }
}

impl Templates {
    /// The type of a type parameter as a key names it anywhere: `#1#$f$T`.
    fn opaque(&self, owner: &str, param: &TParam) -> String {
        format!("{}{}", self.mark, opaque_key(owner, param))
    }

    fn generic_type(&self, name: &str) -> Option<&Decl> {
        self.decls.iter().find(|d| match d {
            Decl::Struct(s) => s.name == name,
            Decl::Enum(e) => e.name == name,
            _ => false,
        })
    }

    /// The declarations that stand for the generic declarations themselves, with opaque
    /// types for their type parameters; their diagnostics are the ones of the generic text.
    pub fn seed(&self) -> Vec<Decl> {
        let mut out = Vec::new();
        let mut named: Vec<&str> = Vec::new();
        for d in &self.decls {
            // the first declaration of a name stands for it; the checker reports the others
            if !matches!(d, Decl::Func(f) if f.recv.is_some()) {
                if named.contains(&type_name(d)) {
                    continue;
                }
                named.push(type_name(d));
            }
            match d {
                Decl::Func(f) if f.recv.is_none() => {
                    let env: Vec<(String, String)> = f
                        .tparams
                        .iter()
                        .map(|p| (p.name.clone(), self.opaque(&f.name, p)))
                        .collect();
                    opaque_decls(&f.name, &f.tparams, &mut out);
                    let keys: Vec<&str> = env.iter().map(|e| e.1.as_str()).collect();
                    let mut c = copy_func(f, &env, 0);
                    c.name = format!("{}[{}]", f.name, keys.join(","));
                    out.push(Decl::Func(c));
                }
                Decl::Struct(_) | Decl::Enum(_) => {
                    let (name, tps) = (type_name(d), tparams_of(d));
                    opaque_decls(name, tps, &mut out);
                    let args: Vec<String> = tps.iter().map(|p| self.opaque(name, p)).collect();
                    let shown: Vec<&str> = tps.iter().map(|p| p.name.as_str()).collect();
                    out.extend(self.type_copy(d, &args, &shown.join(", "), 0));
                }
                _ => {}
            }
        }
        out
    }

    /// The copy of a type and its methods for the type arguments `args` (keys); `shown` is
    /// the argument list of messages.
    fn type_copy(&self, d: &Decl, args: &[String], shown: &str, shift: u32) -> Vec<Decl> {
        let name = type_name(d);
        let key = format!("{name}[{}]", args.join(","));
        let display = format!("{name}[{shown}]");
        let inst = Inst { copy: shift > 0 };
        let env: Vec<(String, String)> = tparams_of(d)
            .iter()
            .zip(args)
            .map(|(p, a)| (p.name.clone(), a.clone()))
            .collect();
        let mut out = Vec::new();
        match d {
            Decl::Struct(s) => {
                let mut c = s.clone();
                Walk::new(&env, shift).struct_decl(&mut c);
                c.name = key.clone();
                c.display = Some(display);
                c.tparams.clear();
                c.inst = inst;
                out.push(Decl::Struct(c));
            }
            Decl::Enum(e) => {
                let mut c = e.clone();
                Walk::new(&env, shift).enum_decl(&mut c);
                c.name = key.clone();
                c.display = Some(display);
                c.tparams.clear();
                c.inst = inst;
                out.push(Decl::Enum(c));
            }
            _ => return out,
        }
        for m in &self.decls {
            let Decl::Func(f) = m else { continue };
            let Some(r) = &f.recv else { continue };
            if base_of(&r.name) != name {
                continue;
            }
            // the method names the type parameters itself: `A Pair[A, B].left()`
            let names = recv_params(&r.name);
            let menv: Vec<(String, String)> = names.into_iter().zip(args.iter().cloned()).collect();
            let mut c = copy_func(f, &menv, shift);
            c.recv = Some(TypeRef {
                name: key.clone(),
                pos: r.pos,
            });
            c.inst = inst;
            out.push(Decl::Func(c));
        }
        out
    }

    /// The method of a generic type with a place in its signature or body.
    fn method_at(&self, offset: u32) -> Option<&str> {
        let start = |d: &&Decl| match d {
            Decl::Func(f) => f.ret.pos.offset,
            Decl::Struct(s) => s.pos.offset,
            Decl::Enum(e) => e.pos.offset,
            _ => u32::MAX,
        };
        let before = self.decls.iter().filter(|d| start(d) <= offset);
        match before.max_by_key(start)? {
            Decl::Func(f) if f.recv.is_some() => Some(&f.name),
            _ => None,
        }
    }

    fn find(&self, generic: &str) -> Option<&Decl> {
        self.decls.iter().find(|d| match d {
            Decl::Func(f) => f.recv.is_none() && f.name == generic,
            _ => type_name(d) == generic,
        })
    }

    fn opaque_keys(&self, generic: &str) -> Vec<String> {
        let params = self.find(generic).map_or(&[][..], tparams_of);
        params.iter().map(|p| self.opaque(generic, p)).collect()
    }

    /// How much text the type arguments of `r` become in its copy.
    pub fn text_of(&self, r: &Request) -> usize {
        let Some(d) = self.find(&r.generic) else {
            return 0;
        };
        let names = tparams_of(d).iter().map(|p| p.name.clone());
        let env: Vec<_> = names.zip(r.args.iter().cloned()).collect();
        let mut len = r.key.len() + replaced_len(mentioned(d), &env);
        for m in &self.decls {
            let Decl::Func(f) = m else { continue };
            let Some(recv) = f.recv.as_ref().filter(|t| base_of(&t.name) == r.generic) else {
                continue;
            };
            let names = recv_params(&recv.name).into_iter();
            let env: Vec<_> = names.zip(r.args.iter().cloned()).collect();
            len += r.key.len() + replaced_len(mentioned(m), &env);
        }
        len
    }

    /// What the opaque types of a generic declaration stand for in the instance `r`.
    pub fn opaque_args(&self, r: &Request) -> Vec<(String, String)> {
        let params = self.find(&r.generic).map_or(&[][..], tparams_of);
        (params.iter().zip(&r.args))
            .map(|(p, a)| (self.opaque(&r.generic, p), a.clone()))
            .collect()
    }

    /// The declarations for one request of the checker.
    pub fn instance(&self, r: &Request, shift: u32) -> Vec<Decl> {
        if r.is_type {
            let Some(d) = self.generic_type(&r.generic) else {
                return Vec::new();
            };
            let shown = r.display.strip_prefix(&format!("{}[", r.generic));
            let shown = shown.and_then(|s| s.strip_suffix(']')).unwrap_or("");
            return self.type_copy(d, &r.args, shown, shift);
        }
        let f = self.decls.iter().find_map(|d| match d {
            Decl::Func(f) if f.recv.is_none() && f.name == r.generic => Some(f),
            _ => None,
        });
        let Some(f) = f else { return Vec::new() };
        let env: Vec<(String, String)> = f
            .tparams
            .iter()
            .zip(&r.args)
            .map(|(p, a)| (p.name.clone(), a.clone()))
            .collect();
        let mut c = copy_func(f, &env, shift);
        c.name = r.key.clone();
        c.inst = Inst { copy: true };
        vec![Decl::Func(c)]
    }
}

/// Where a derived text goes: `room` of its offsets into each copy, from `start` on, which is the
/// place of its module. So every offset is in the range of that module and of no other copy.
pub struct Spread {
    pub start: Pos,
    pub room: u32,
    pub stride: u32,
}

impl Spread {
    /// The number of copies that `text` needs.
    pub fn copies(&self, text: &str) -> u32 {
        text.len() as u32 / self.room + 1
    }
}

/// The function `key` of a derived text; `shift` is the offset of its first copy.
pub fn derived_func(
    key: &str,
    text: &str,
    env: &[(String, String)],
    (shift, spread): (u32, Spread),
) -> Decl {
    let (toks, mut diags) = lexer::lex(text);
    let (module, more, _) = parser::parse_in(text, &toks, &diags, None);
    diags.extend(more);
    let func = module.decls.into_iter().find_map(|d| match d {
        Decl::Func(f) => Some(f),
        _ => None,
    });
    let (Some(mut f), true) = (func, diags.is_empty()) else {
        panic!("internal error: derived text: {diags:?}\n{text}");
    };
    let mut walk = Walk::new(env, shift);
    walk.spread = Some(spread);
    walk.func(&mut f);
    f.name = key.to_string();
    f.inst = Inst { copy: true };
    Decl::Func(f)
}

pub fn type_name(d: &Decl) -> &str {
    match d {
        Decl::Struct(s) => &s.name,
        Decl::Enum(e) => &e.name,
        Decl::Func(f) => &f.name,
        _ => "",
    }
}

/// The names a method gives the type parameters: `["A", "B"]` for `Pair[A,B]`.
pub fn recv_params(recv: &str) -> Vec<String> {
    match recv.split_once('[') {
        Some((_, rest)) => rest
            .trim_end_matches(']')
            .split(',')
            .map(|s| s.trim().to_string())
            .collect(),
        None => Vec::new(),
    }
}

/// The empty struct that stands for each type parameter in the generic text.
fn opaque_decls(owner: &str, tps: &[TParam], out: &mut Vec<Decl>) {
    for p in tps {
        let key = opaque_key(owner, p);
        if out
            .iter()
            .any(|d| matches!(d, Decl::Struct(s) if s.name == key))
        {
            continue;
        }
        out.push(Decl::Struct(StructDecl {
            name: opaque_key(owner, p),
            pos: p.pos,
            fields: Vec::new(),
            tparams: Vec::new(),
            display: Some(p.name.clone()),
            inst: Inst::default(),
        }));
    }
}

fn copy_func(f: &Func, env: &[(String, String)], shift: u32) -> Func {
    let mut c = f.clone();
    Walk::new(env, shift).func(&mut c);
    c.tparams.clear();
    c
}

/// The type parameters that a generic declaration mentions in its types (for R27's unused
/// parameters), found by walking a copy.
pub fn mentioned(d: &Decl) -> Vec<String> {
    let mut w = Walk::new(&[], 0);
    w.collect = true;
    match d {
        Decl::Func(f) => w.func(&mut f.clone()),
        Decl::Struct(s) => w.struct_decl(&mut s.clone()),
        Decl::Enum(e) => w.enum_decl(&mut e.clone()),
        _ => {}
    }
    w.seen
}

/// The end of the name that starts at `i`, `#1#Point` of a key included; `None` if none does.
fn name_end(chars: &[char], i: usize) -> Option<usize> {
    let mut end = i;
    if chars[i] == '#' {
        end += 2 + chars[i + 1..].iter().position(|c| *c == '#')?;
    }
    let first = *chars.get(end)?;
    if !(first.is_alphabetic() || matches!(first, '_' | '$')) {
        return None;
    }
    let part = |c: &&char| c.is_alphanumeric() || matches!(c, '_' | '$');
    Some(end + chars[end..].iter().take_while(part).count())
}

/// The names in a type text; a name after a `.` belongs to a module and is left out.
pub fn idents(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if let Some(end) = name_end(&chars, i) {
            let start = i;
            i = end;
            if start == 0 || chars[start - 1] != '.' {
                out.push(chars[start..i].iter().collect());
            }
        } else {
            i += 1;
        }
    }
    out
}

/// A type text with its type parameters replaced; a compound type gets parentheses where a
/// neighbour would bind into it.
pub fn subst_text(s: &str, env: &[(String, String)]) -> String {
    let mut out = String::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if let Some(end) = name_end(&chars, i) {
            let start = i;
            i = end;
            let word: String = chars[start..i].iter().collect();
            let after_dot = start > 0 && chars[start - 1] == '.';
            match env.iter().find(|(n, _)| *n == word) {
                Some((_, a)) if !after_dot => {
                    let prev = out.chars().last();
                    let wrap = a.contains(['?', '|', '('])
                        && (matches!(prev, Some(']' | '?' | '|'))
                            || out.ends_with("map[")
                            || matches!(chars.get(i), Some('|' | '(')));
                    if wrap {
                        out.push('(');
                        out.push_str(a);
                        out.push(')');
                    } else {
                        out.push_str(a);
                    }
                }
                _ => out.push_str(&word),
            }
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// `m` with every byte offset moved by `offset` and every line by `lines`: the place of its
/// file among all files of the program.
pub fn moved(mut m: Module, offset: u32, lines: u32) -> Module {
    let mut walk = Walk::new(&[], offset);
    walk.lines = lines;
    for d in &mut m.decls {
        walk.decl(d);
    }
    for h in &mut m.headers {
        walk.pos(&mut h.pos);
    }
    m
}

/// Every type the file writes.
pub fn written_types(m: &Module) -> Vec<TypeRef> {
    let mut walk = Walk::new(&[], 0);
    walk.collect = true;
    for d in &mut m.decls.clone() {
        walk.decl(d);
    }
    walk.written
}

/// A copy of the syntax tree with the type parameters replaced and every byte offset moved.
struct Walk<'e> {
    env: &'e [(String, String)],
    shift: u32,
    lines: u32,
    /// For a derived text, whose offsets have no place in a file.
    spread: Option<Spread>,
    /// Only collect the names the types mention.
    collect: bool,
    seen: Vec<String>,
    written: Vec<TypeRef>,
}

impl<'e> Walk<'e> {
    fn new(env: &'e [(String, String)], shift: u32) -> Self {
        Walk {
            env,
            shift,
            lines: 0,
            spread: None,
            collect: false,
            seen: Vec::new(),
            written: Vec::new(),
        }
    }

    fn decl(&mut self, d: &mut Decl) {
        match d {
            Decl::Const(v) => self.var(v),
            Decl::Func(f) => self.func(f),
            Decl::Struct(s) => self.struct_decl(s),
            Decl::Enum(e) => self.enum_decl(e),
            Decl::Test(t) => {
                self.pos(&mut t.pos);
                self.pos(&mut t.name_pos);
                self.block(&mut t.body);
            }
            Decl::Use(u) => {
                self.pos(&mut u.pos);
                self.pos(&mut u.path_pos);
                self.pos(&mut u.name_pos);
                if let Some((_, p)) = &mut u.alias {
                    self.pos(p);
                }
            }
        }
    }

    fn offset(&self, offset: u32) -> u32 {
        match &self.spread {
            Some(s) => self.shift + offset / s.room * s.stride + s.start.offset + offset % s.room,
            None => self.shift + offset,
        }
    }

    fn pos(&self, p: &mut Pos) {
        p.offset = self.offset(p.offset);
        match &self.spread {
            Some(s) => (p.line, p.col) = (s.start.line, s.start.col),
            None => p.line += self.lines,
        }
    }

    /// The name of a type in front of `{` or `.`; only a derived text has a placeholder there.
    fn type_word(&self, name: &mut String) {
        if self.spread.is_some() {
            *name = subst_text(name, self.env);
        }
    }

    fn opt_pos(&self, p: &mut Option<Pos>) {
        if let Some(p) = p {
            self.pos(p);
        }
    }

    fn ty(&mut self, t: &mut TypeRef) {
        self.pos(&mut t.pos);
        if self.collect {
            self.seen.extend(idents(&t.name));
            self.written.push(t.clone());
        } else {
            t.name = subst_text(&t.name, self.env);
        }
    }

    fn param(&mut self, p: &mut Param) {
        self.ty(&mut p.ty);
        self.pos(&mut p.pos);
        self.opt_pos(&mut p.mut_pos);
        if let Some(d) = &mut p.default {
            self.expr(d);
        }
    }

    fn bind(&mut self, b: &mut Bind) {
        if let Some(t) = &mut b.ty {
            self.ty(t);
        }
        self.pos(&mut b.pos);
    }

    fn tparam(&self, p: &mut TParam) {
        self.pos(&mut p.pos);
        if let Some((_, bp)) = &mut p.bound {
            self.pos(bp);
        }
    }

    fn func(&mut self, f: &mut Func) {
        self.ty(&mut f.ret);
        if let Some(r) = &mut f.recv {
            self.ty(r);
        }
        self.pos(&mut f.pos);
        self.opt_pos(&mut f.mut_self);
        for p in &mut f.params {
            self.param(p);
        }
        self.block(&mut f.body);
        for p in &mut f.tparams {
            self.tparam(p);
        }
    }

    fn struct_decl(&mut self, s: &mut StructDecl) {
        self.pos(&mut s.pos);
        for f in &mut s.fields {
            self.ty(&mut f.ty);
            self.pos(&mut f.pos);
            if let Some(d) = &mut f.default {
                self.expr(d);
            }
        }
        for p in &mut s.tparams {
            self.tparam(p);
        }
    }

    fn enum_decl(&mut self, e: &mut EnumDecl) {
        self.pos(&mut e.pos);
        for v in &mut e.variants {
            self.pos(&mut v.pos);
            for f in &mut v.fields {
                self.param(f);
            }
        }
        for p in &mut e.tparams {
            self.tparam(p);
        }
    }

    fn block(&mut self, b: &mut Block) {
        self.pos(&mut b.pos);
        for s in &mut b.stmts {
            self.stmt(s);
        }
    }

    fn value_block(&mut self, b: &mut ValueBlock) {
        self.pos(&mut b.pos);
        for s in &mut b.stmts {
            self.stmt(s);
        }
        if let Some(v) = &mut b.value {
            self.expr(v);
        }
    }

    fn var(&mut self, v: &mut VarDecl) {
        self.ty(&mut v.ty);
        self.pos(&mut v.pos);
        self.expr(&mut v.value);
    }

    fn stmt(&mut self, s: &mut Stmt) {
        match s {
            Stmt::Var(v) => self.var(v),
            Stmt::Assign {
                place, value, pos, ..
            } => {
                self.expr(place);
                self.expr(value);
                self.pos(pos);
            }
            Stmt::If {
                branches,
                otherwise,
                pos,
            } => {
                for (c, b) in branches {
                    self.expr(c);
                    self.block(b);
                }
                if let Some(b) = otherwise {
                    self.block(b);
                }
                self.pos(pos);
            }
            Stmt::While { cond, body, pos } => {
                self.expr(cond);
                self.block(body);
                self.pos(pos);
            }
            Stmt::For {
                vars,
                iter,
                body,
                pos,
            } => {
                for v in vars {
                    self.param(v);
                }
                self.expr(iter);
                self.block(body);
                self.pos(pos);
            }
            Stmt::Switch {
                subject,
                cases,
                default,
                pos,
            } => {
                self.expr(subject);
                for c in cases {
                    for p in &mut c.pats {
                        self.pattern(p);
                    }
                    self.block(&mut c.body);
                    self.pos(&mut c.pos);
                }
                if let Some((b, p)) = default {
                    self.block(b);
                    self.pos(p);
                }
                self.pos(pos);
            }
            Stmt::Break(p) | Stmt::Continue(p) => self.pos(p),
            Stmt::Return(v, p) => {
                if let Some(v) = v {
                    self.expr(v);
                }
                self.pos(p);
            }
            Stmt::Call(e) | Stmt::Gives(e) => self.expr(e),
            Stmt::Discard(e, p) => {
                self.expr(e);
                self.pos(p);
            }
            Stmt::Defer(call, p) => {
                self.stmt(call);
                self.pos(p);
            }
        }
    }

    fn pattern(&mut self, p: &mut Pattern) {
        match p {
            Pattern::Int(_, _, p)
            | Pattern::Str(_, p)
            | Pattern::Rune(_, p)
            | Pattern::Name(_, p) => self.pos(p),
            Pattern::Variant { ty, binds, pos, .. } => {
                self.type_word(ty);
                for b in binds.iter_mut().flatten().flatten() {
                    self.bind(b);
                }
                self.pos(pos);
            }
            Pattern::Result { bind, pos, .. } => {
                if let Some(Some(b)) = bind {
                    self.bind(b);
                }
                self.pos(pos);
            }
            Pattern::Inside { inner, pos, .. } => {
                self.pattern(inner);
                self.pos(pos);
            }
        }
    }

    fn lit(&mut self, l: &mut FuncLit) {
        // `T() { … }` of a type parameter is a literal; its type argument may be no name
        if let Some(ret) = &mut l.ret {
            if self.env.iter().any(|(param, _)| *param == ret.name) {
                l.alt = None;
            }
            self.ty(ret);
        }
        for p in &mut l.params {
            self.param(p);
        }
        self.block(&mut l.body);
        if let Some(a) = &mut l.alt {
            self.expr(a);
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        self.pos(&mut e.pos);
        e.end = self.offset(e.end);
        match &mut e.kind {
            ExprKind::Int(..)
            | ExprKind::Float(_)
            | ExprKind::Rune(_)
            | ExprKind::Bool(_)
            | ExprKind::SelfRef
            | ExprKind::NoneVal
            | ExprKind::Missing
            | ExprKind::BlockAfterCall => {}
            ExprKind::Ident(name) => self.type_word(name),
            ExprKind::Str(segs) => {
                for s in segs {
                    match s {
                        StrSeg::Lit(_) => {}
                        StrSeg::Expr(x) | StrSeg::Fmt(x, _) => self.expr(x),
                    }
                }
            }
            ExprKind::Unary(_, x)
            | ExprKind::Paren(x)
            | ExprKind::Named(_, x)
            | ExprKind::Mut(x)
            | ExprKind::SomeVal(x)
            | ExprKind::ErrVal(x)
            | ExprKind::Field(x, _) => self.expr(x),
            ExprKind::Binary(_, l, r, p) => {
                self.expr(l);
                self.expr(r);
                self.pos(p);
            }
            ExprKind::Call(f, args) => {
                self.expr(f);
                for a in args {
                    self.expr(a);
                }
            }
            ExprKind::Index(b, i, p) => {
                self.expr(b);
                self.expr(i);
                self.pos(p);
            }
            ExprKind::StructLit(name, inits) => {
                self.type_word(name);
                for i in inits {
                    self.pos(&mut i.pos);
                    self.expr(&mut i.value);
                }
            }
            ExprKind::Chain(terms, ops) => {
                for x in terms {
                    self.expr(x);
                }
                for (_, p) in ops {
                    self.pos(p);
                }
            }
            ExprKind::IfExpr(branches, last) => {
                for (c, b) in branches {
                    self.expr(c);
                    self.value_block(b);
                }
                self.value_block(last);
            }
            ExprKind::SwitchExpr(s) => {
                self.expr(&mut s.subject);
                for c in &mut s.cases {
                    c.pats.iter_mut().for_each(|p| self.pattern(p));
                    self.value_block(&mut c.body);
                    self.pos(&mut c.pos);
                }
                if let Some((b, p)) = &mut s.default {
                    self.value_block(b);
                    self.pos(p);
                }
            }
            ExprKind::OkVal(x) => {
                if let Some(x) = x {
                    self.expr(x);
                }
            }
            ExprKind::Try(x, or) => {
                self.expr(x);
                if let Some(o) = or {
                    self.pos(&mut o.pos);
                    self.expr(&mut o.alt);
                }
            }
            ExprKind::ListLit(items) => {
                for i in items {
                    self.expr(i);
                }
            }
            ExprKind::MapLit(entries) => {
                for (k, v) in entries {
                    self.expr(k);
                    self.expr(v);
                }
            }
            ExprKind::FuncLit(l) => self.lit(l),
            ExprKind::TypeApp(b, targs) => {
                self.expr(b);
                for t in targs {
                    self.ty(t);
                }
            }
        }
    }
}

/// The diagnostics of the copies, mapped back to the text they were made from: a copy that
/// stands for its generic declaration counts, the others only where they report something the
/// declaration did not (the same place and kind is reported once). `stride` is the distance of
/// the offsets of two copies. With `incomplete`, a copy speaks of an instance that was never
/// written, and only the declarations count.
pub fn map_diags(diags: Vec<Diag>, stride: u32, incomplete: bool) -> Vec<Diag> {
    let back = |off: u32| off % stride;
    let any_own = diags.iter().any(|d| d.pos.offset < stride);
    let mut keep: Vec<(bool, Diag)> = diags
        .into_iter()
        .map(|mut d| {
            let k = (d.pos.offset / stride) as usize;
            let own = k == 0;
            d.pos.offset = back(d.pos.offset);
            if let Some(f) = &mut d.fix {
                f.offset = back(f.offset);
                f.end = back(f.end);
            }
            (own, d)
        })
        .collect();
    // a copy only repeats what the generic text reports; a message only a copy has is a fault
    // of the compiler, never the program's
    if any_own || incomplete {
        keep.retain(|(own, _)| *own);
    } else if let Some((_, d)) = keep.first() {
        panic!(
            "internal error: an instance of generic text reports {} at {}:{}: {}",
            d.id, d.pos.line, d.pos.col, d.msg
        );
    }
    keep.sort_by_key(|(own, _)| !own);
    let mut out: Vec<Diag> = Vec::new();
    for (_, d) in keep {
        if !out
            .iter()
            .any(|o| o.id == d.id && o.pos.offset == d.pos.offset)
        {
            out.push(d);
        }
    }
    out.sort_by_key(|d| d.pos.offset);
    out
}
