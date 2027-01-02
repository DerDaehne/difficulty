//! Generics (R27): names and checks of the generic declarations, type arguments, inference
//! at calls, and the requests for instances. A generic body is checked once, with opaque types
//! for its type parameters; an instance is a copy of the declaration that the driver writes
//! when the checker asks for it (`generics.rs`), so the code below never substitutes inside a
//! body. The type arguments of a call or variant in a copy are those chosen in the declaration
//! (`copied_args`); a function value has the exact type of its place and is read again.

use super::*;
use crate::generics::{self, Flow, Request, Written, MAX_TEXT};
use crate::parser::type_written;

/// A written type with holes: the type parameters of a generic declaration are `Param(i)`.
#[derive(Clone, Debug)]
enum Pat {
    Param(usize),
    Name,
    List(Box<Pat>),
    Map(Box<Pat>, Box<Pat>),
    Opt(Box<Pat>),
    Res(Box<Pat>, Box<Pat>),
    Func(Box<Pat>, Vec<Pat>),
    /// A generic type by its file and name, and its arguments.
    App((usize, String), Vec<Pat>),
}

struct PatParser<'s> {
    s: &'s str,
    names: &'s [&'s str],
    /// The file and the name of the generic type that a name of the text stands for.
    declared: &'s dyn Fn(&str) -> (usize, String),
}

impl PatParser<'_> {
    fn eat(&mut self, c: char) -> bool {
        match self.s.strip_prefix(c) {
            Some(r) => {
                self.s = r;
                true
            }
            None => false,
        }
    }

    fn top(&mut self) -> Pat {
        let opt = self.eat('?');
        let mut t = self.base();
        if opt {
            t = Pat::Opt(Box::new(t));
        }
        if self.eat('|') {
            let e = self.base();
            t = Pat::Res(Box::new(t), Box::new(e));
        }
        if self.eat('(') {
            let mut ps = Vec::new();
            while !self.s.is_empty() && !self.s.starts_with(')') {
                if let Some(r) = self.s.strip_prefix("mut ") {
                    self.s = r;
                }
                ps.push(self.top());
                self.eat(',');
            }
            self.eat(')');
            t = Pat::Func(Box::new(t), ps);
        }
        t
    }

    fn elem(&mut self) -> Pat {
        if self.eat('(') {
            let t = self.top();
            self.eat(')');
            return t;
        }
        let opt = self.eat('?');
        let t = self.base();
        if opt {
            Pat::Opt(Box::new(t))
        } else {
            t
        }
    }

    fn base(&mut self) -> Pat {
        if self.eat('(') {
            let t = self.top();
            self.eat(')');
            return t;
        }
        if let Some(r) = self.s.strip_prefix("[]") {
            self.s = r;
            return Pat::List(Box::new(self.elem()));
        }
        if let Some(r) = self.s.strip_prefix("map[") {
            self.s = r;
            let k = self.elem();
            self.eat(']');
            let v = self.elem();
            return Pat::Map(Box::new(k), Box::new(v));
        }
        let end = self
            .s
            .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.' | '$')))
            .unwrap_or(self.s.len());
        let (n, rest) = self.s.split_at(end);
        self.s = rest;
        if self.eat('[') {
            let mut args = Vec::new();
            while !self.s.is_empty() && !self.s.starts_with(']') {
                args.push(self.top());
                self.eat(',');
            }
            self.eat(']');
            return Pat::App((self.declared)(n), args);
        }
        match self.names.iter().position(|x| *x == n) {
            Some(i) => Pat::Param(i),
            None => Pat::Name,
        }
    }
}

fn mentions(p: &Pat, i: usize) -> bool {
    match p {
        Pat::Param(j) => *j == i,
        Pat::Name => false,
        Pat::List(a) | Pat::Opt(a) => mentions(a, i),
        Pat::Map(a, b) | Pat::Res(a, b) => mentions(a, i) || mentions(b, i),
        Pat::Func(r, ps) => mentions(r, i) || ps.iter().any(|q| mentions(q, i)),
        Pat::App(_, ps) => ps.iter().any(|q| mentions(q, i)),
    }
}

/// The arguments of `Pair[int,str]`, or of an instance key: `["int", "str"]`.
fn key_args(key: &str) -> Vec<&str> {
    let Some((_, rest)) = key.split_once('[') else {
        return Vec::new();
    };
    let inner = rest.strip_suffix(']').unwrap_or(rest);
    split_top(inner)
}

/// Splits a type list at the commas outside brackets and parentheses.
fn split_top(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for (i, c) in s.char_indices() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if !s.is_empty() {
        out.push(&s[start..]);
    }
    out
}

/// What the arguments have shown about a type parameter: the type, and the parameter it
/// came from.
type Binds = Vec<Option<(Ty, usize)>>;

/// The type parameters that still need a type; `void` is none.
fn untold(binds: &Binds) -> Vec<usize> {
    let told = |i: &usize| binds[*i].is_some_and(|b| b.0 != Ty::Void);
    (0..binds.len()).filter(|i| !told(i)).collect()
}

/// An argument that has no type of its own: it takes the one of its place (R8).
fn typeless(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::ListLit(v) => v.is_empty(),
        ExprKind::MapLit(v) => v.is_empty(),
        ExprKind::NoneVal | ExprKind::ErrVal(_) | ExprKind::OkVal(_) => true,
        ExprKind::Paren(x) | ExprKind::Mut(x) | ExprKind::Named(_, x) => typeless(x),
        _ => false,
    }
}

fn strip(e: &Expr) -> &Expr {
    match &e.kind {
        ExprKind::Mut(x) | ExprKind::Named(_, x) => strip(x),
        _ => e,
    }
}

/// A literal that has no type yet can be a value of type `to`.
fn lit_fits_type(lit: Ty, to: Ty) -> bool {
    match lit {
        Ty::IntLit => to.is_number(),
        Ty::FloatLit => to.is_float(),
        _ => false,
    }
}

fn plural(n: usize) -> String {
    format!("{n} type argument{}", if n == 1 { "" } else { "s" })
}

/// What inference and hints need to know about a generic function or variant: its type
/// parameters, its parameters (type and name), the type of its value, and how the value is
/// written without type arguments.
struct Shape<'s> {
    names: Vec<&'s str>,
    params: Vec<(String, &'s str)>,
    pats: Vec<Pat>,
    ret: Pat,
    ret_text: String,
    plain: String,
    /// The variable of a hint; empty for the usual one.
    var: &'static str,
    /// The `try` expression around the call, written like `plain`.
    tried: Option<String>,
}

/// The `T` of the written type `?T` or `T|E`, as a declaration writes it.
fn opened_text(text: &str) -> &str {
    let mut parser = PatParser {
        s: text,
        names: &[],
        declared: &|_| (0, String::new()),
    };
    let optional = parser.eat('?');
    parser.base();
    let value = &text[..text.len() - parser.s.len()];
    let value = match value.strip_prefix('?') {
        // `?T|E` is `(?T)|E`
        Some(inner) if optional && !parser.eat('|') => inner,
        _ => value,
    };
    let inner = value.strip_prefix('(').and_then(|v| v.strip_suffix(')'));
    inner.unwrap_or(value)
}

impl<'a> Checker<'a> {
    /// `text` of a declaration of file `home` with the type parameters `names`.
    fn pat(&self, home: usize, text: &str, names: &[&str]) -> Pat {
        let declared = |n: &str| self.declaration(home, n);
        let mut parser = PatParser {
            s: text,
            names,
            declared: &declared,
        };
        parser.top()
    }

    // ---- the generic declarations ----

    /// The names of the generic declarations, so the other names see them.
    pub(super) fn register_templates(&mut self) {
        let tpls = self.templates;
        for d in tpls {
            match d {
                Decl::Func(f) if f.recv.is_none() => {
                    if self.new_module_name(&f.name, f.pos) {
                        self.gen_funcs.insert(&f.name, f);
                    }
                }
                Decl::Struct(s) if self.new_module_name(&s.name, s.pos) => {
                    let g = GenType {
                        decl: d,
                        tparams: &s.tparams,
                        pos: s.pos,
                        methods: Vec::new(),
                    };
                    self.gen_types.insert(&s.name, g);
                }
                Decl::Enum(e) if self.new_module_name(&e.name, e.pos) => {
                    let g = GenType {
                        decl: d,
                        tparams: &e.tparams,
                        pos: e.pos,
                        methods: Vec::new(),
                    };
                    self.gen_types.insert(&e.name, g);
                }
                _ => {}
            }
        }
        for d in tpls {
            let Decl::Func(f) = d else { continue };
            let Some(r) = &f.recv else { continue };
            let base = generics::base_of(&r.name);
            let prev = self.gen_types.get(base).and_then(|g| {
                let own = g.methods.iter().find(|m| m.name == f.name);
                let field = match g.decl {
                    Decl::Struct(s) => s.fields.iter().find(|x| x.name == f.name).map(|x| x.pos),
                    _ => None,
                };
                own.map(|m| m.pos).or(field)
            });
            if let Some(prev) = prev {
                self.already(&f.name, f.pos, prev);
                continue;
            }
            if let Some(g) = self.gen_types.get_mut(base) {
                g.methods.push(f);
            }
        }
    }

    /// The header of a generic declaration as it stands in the source, for hints; `bound`
    /// names the type parameter that gets `ordered`.
    fn header_text(&self, d: &Decl, bound: Option<&str>) -> String {
        let tps = |ps: &[TParam]| -> String {
            let list: Vec<String> = ps
                .iter()
                .map(|p| match &p.bound {
                    Some((b, _)) if b == "ordered" => format!("ordered {}", p.name),
                    _ if Some(p.name.as_str()) == bound => format!("ordered {}", p.name),
                    _ => p.name.clone(),
                })
                .collect();
            list.join(", ")
        };
        match d {
            Decl::Func(f) => {
                let ps: Vec<String> = f
                    .params
                    .iter()
                    .map(|p| {
                        let m = if p.mut_pos.is_some() { "mut " } else { "" };
                        format!("{m}{} {}", p.ty.name, p.name)
                    })
                    .collect();
                self.spell(&format!(
                    "{} {}[{}]({})",
                    f.ret.name,
                    f.name,
                    tps(&f.tparams),
                    ps.join(", ")
                ))
            }
            Decl::Struct(s) => format!("struct {}[{}]", s.name, tps(&s.tparams)),
            Decl::Enum(e) => format!("enum {}[{}]", e.name, tps(&e.tparams)),
            _ => String::new(),
        }
    }

    /// Checks what the declaration of a generic function, struct or enum says about its type
    /// parameters (R27), and the receivers of the methods of generic types.
    pub(super) fn check_templates(&mut self) {
        let tpls = self.templates;
        for d in tpls {
            let (name, tps): (&str, &[TParam]) = match d {
                Decl::Func(f) if f.recv.is_none() => (&f.name, &f.tparams),
                Decl::Struct(s) => (&s.name, &s.tparams),
                Decl::Enum(e) => (&e.name, &e.tparams),
                _ => continue,
            };
            let used = generics::mentioned(d);
            let mut seen: Vec<(&str, Pos)> = Vec::new();
            for p in tps {
                if let Some((_, prev)) = seen.iter().find(|(n, _)| *n == p.name) {
                    let prev = *prev;
                    self.already(&p.name, p.pos, prev);
                } else if !self.predefined(&p.name, p.pos) {
                    let used = self.uses.iter().find(|u| u.bound().0 == p.name);
                    if let Some(prev) = self.module_pos(&p.name).or(used.map(|u| u.bound().1)) {
                        self.already(&p.name, p.pos, prev);
                    }
                }
                seen.push((&p.name, p.pos));
                if let Some((word, wpos)) = &p.bound {
                    self.constraint(d, p, word, *wpos);
                }
                if !used.contains(&p.name) {
                    let msg = format!("type parameter `{}` is never used", p.name);
                    self.err(
                        "R27.type_param_unused",
                        p.pos,
                        msg,
                        Some("remove it".into()),
                    );
                }
            }
            let _ = name;
        }
        // those of other modules stand here without their methods
        let list: Vec<(&str, &Func)> = self
            .gen_types
            .iter()
            .flat_map(|(n, g)| g.methods.iter().map(move |m| (*n, *m)))
            .collect();
        for (n, m) in list {
            let (Some(r), Some(g)) = (&m.recv, self.gen_types.get(n)) else {
                continue;
            };
            let want = g.tparams.len();
            self.method_tparams(m);
            let found = generics::recv_params(&r.name).len();
            if want != found {
                let msg = format!("`{n}` takes {}, found {found}", plural(want));
                self.err("R27.type_arg_count", r.pos, msg, None);
            }
        }
    }

    /// The word before a type parameter: only `ordered` is a constraint.
    fn constraint(&mut self, d: &Decl, p: &TParam, word: &str, wpos: Pos) {
        match word {
            "ordered" => {}
            "equal" | "hashable" | "text" => {
                let hint = format!("remove it: {}", self.header_text_plain(d));
                let msg = format!("`{word}` is not a constraint: every type has it");
                let fix = Diag::new("R27.constraint_every_type", wpos, msg)
                    .hint(hint)
                    .fix(wpos.offset, p.pos.offset, "");
                self.diags.push(fix);
            }
            _ => {
                let msg = format!("`{word}` is not a constraint");
                let hint = "the only constraint is ordered".to_string();
                self.err("R27.constraint_unknown", wpos, msg, Some(hint));
            }
        }
    }

    /// The header without constraints, as `remove it` shows it.
    fn header_text_plain(&self, d: &Decl) -> String {
        let h = self.header_text(d, None);
        h.replace("ordered ", "")
    }

    /// The types that exist only for the check of generic text.
    pub(super) fn hidden_types(&self) -> HashSet<Ty> {
        let mut out = HashSet::new();
        let all = (0..self.types.len() as u32)
            .map(Ty::Named)
            .chain((0..self.opts.len() as u32).map(Ty::Opt))
            .chain((0..self.ress.len() as u32).map(Ty::Res))
            .chain((0..self.lists.len() as u32).map(Ty::List))
            .chain((0..self.maps.len() as u32).map(Ty::Map))
            .chain((0..self.ftys.len() as u32).map(Ty::Func));
        for t in all {
            if self.is_hidden(t, 0) {
                out.insert(t);
            }
        }
        out
    }

    pub(super) fn is_hidden(&self, t: Ty, depth: u32) -> bool {
        if depth > 64 {
            return false;
        }
        let d = depth + 1;
        match t {
            Ty::Named(id) => self.types[id as usize].key.contains('$'),
            Ty::Opt(i) => self.is_hidden(self.opts[i as usize], d),
            Ty::Res(i) => {
                let (a, b) = self.ress[i as usize];
                self.is_hidden(a, d) || self.is_hidden(b, d)
            }
            Ty::List(i) => self.is_hidden(self.lists[i as usize], d),
            Ty::Map(i) => {
                let (k, v) = self.maps[i as usize];
                self.is_hidden(k, d) || self.is_hidden(v, d)
            }
            Ty::Func(i) => {
                let (r, ps) = &self.ftys[i as usize];
                self.is_hidden(*r, d) || ps.iter().any(|p| self.is_hidden(p.0, d))
            }
            _ => false,
        }
    }

    // ---- types ----

    /// The key `key` of file `k` as every file spells it.
    fn marked(&self, k: usize, key: &str) -> String {
        format!("{}{key}", self.whole.files.mark(k))
    }

    /// The type as an instance key spells it: no spaces, the keys of the types.
    pub(super) fn tk(&self, t: Ty) -> String {
        match t {
            Ty::Named(id) => {
                let key = self.types[id as usize].key;
                match self.is_standard(id) {
                    true => key.to_string(),
                    false => self.marked(self.module_of_type(id), key),
                }
            }
            // what would read differently as a part of a larger type stands in parentheses
            Ty::Opt(i) => match self.opts[i as usize] {
                inner @ (Ty::Opt(_) | Ty::Res(_) | Ty::Func(_)) => format!("?({})", self.tk(inner)),
                inner => format!("?{}", self.tk(inner)),
            },
            Ty::Res(i) => {
                let (v, e) = self.ress[i as usize];
                let error = match e {
                    Ty::Opt(_) => format!("({})", self.tk(e)),
                    _ => self.tk_elem(e),
                };
                format!("{}|{error}", self.tk_elem(v))
            }
            Ty::List(i) => format!("[]{}", self.tk_elem(self.lists[i as usize])),
            Ty::Map(i) => {
                let (k, v) = self.maps[i as usize];
                format!("map[{}]{}", self.tk_elem(k), self.tk_elem(v))
            }
            Ty::Func(i) => {
                let (r, ps) = &self.ftys[i as usize];
                let ps: Vec<String> = ps
                    .iter()
                    .map(|(t, m)| format!("{}{}", if *m { "mut " } else { "" }, self.tk(*t)))
                    .collect();
                let r = match r {
                    Ty::Func(_) => format!("({})", self.tk(*r)),
                    _ => self.tk(*r),
                };
                format!("{r}({})", ps.join(","))
            }
            Ty::Num(n) => n.key(),
            t => self.tn(t),
        }
    }

    /// The type arguments of `generic` of file `module` at a place as keys, and what they are
    /// made of there; `None` if they are too long to be written.
    fn arg_keys(
        &mut self,
        (module, generic): (usize, &str),
        tys: &[Ty],
        pos: Pos,
    ) -> Option<Vec<String>> {
        let mut room = MAX_TEXT;
        if !tys.iter().all(|t| self.fits(*t, &mut room)) {
            self.oversized
                .get_or_insert_with(|| (generic.to_string(), pos));
            return None;
        }
        let args: Vec<String> = tys.iter().map(|t| self.tk(*t)).collect();
        // a text read back from a key has no place
        if pos.line > 0 && pos.offset < self.stride {
            self.flows.push(Flow {
                module,
                generic: generic.to_string(),
                args: args.clone(),
                pos,
            });
        }
        Some(args)
    }

    /// The `void` or `void|E` that makes `t` a type no text could name (R2): anywhere but as the
    /// return type of a function type.
    fn void_result_in(&self, t: Ty) -> Option<Ty> {
        match t {
            _ if self.names_void(t) => Some(t),
            Ty::Opt(i) => self.void_result_in(self.opts[i as usize]),
            Ty::List(i) => self.void_result_in(self.lists[i as usize]),
            Ty::Map(i) => {
                let (k, v) = self.maps[i as usize];
                self.void_result_in(k).or_else(|| self.void_result_in(v))
            }
            Ty::Func(i) => {
                let ret = self.ftys[i as usize].0;
                if self.names_void(ret) {
                    None
                } else {
                    self.void_result_in(ret)
                }
            }
            _ => None,
        }
    }

    /// `void`, `void|E` or `T|void`.
    fn names_void(&self, t: Ty) -> bool {
        match t {
            Ty::Res(i) => {
                let (v, e) = self.ress[i as usize];
                v == Ty::Void || e == Ty::Void
            }
            t => t == Ty::Void,
        }
    }

    /// Reports the first type parameter of `generic` that would hold `void` or `void|E`.
    fn void_type_arg(&mut self, generic: &str, tparams: &[TParam], tys: &[Ty], pos: Pos) -> bool {
        let mut args = tparams.iter().zip(tys);
        let Some((p, t, result)) =
            args.find_map(|(p, t)| self.void_result_in(*t).map(|r| (p, *t, r)))
        else {
            return false;
        };
        let nothing = result == Ty::Void;
        let (found, result) = (self.tn(t), self.tn(result));
        let msg = format!(
            "`{}` of `{generic}` cannot be {found}: `{result}` is only a return type",
            p.name
        );
        let hint = match nothing {
            true => format!(
                "`{}` stands for a type with values, and void has none",
                p.name
            ),
            false => format!("handle the {result} first, with try or switch"),
        };
        self.err("R27.void_type_arg", pos, msg, Some(hint));
        true
    }

    /// `void_type_arg` for type parameters of which some may have no type yet.
    fn void_told(&mut self, generic: &str, tparams: &[TParam], binds: &Binds, pos: Pos) -> bool {
        let tys: Vec<Ty> = binds.iter().map(|b| b.map_or(Ty::Err, |b| b.0)).collect();
        self.void_type_arg(generic, tparams, &tys, pos)
    }

    /// Reports an argument that returns nothing where it had to tell one of the type parameters
    /// `open`.
    fn void_argument(
        &mut self,
        pats: &[Pat],
        pairs: &[(usize, &'a Expr)],
        names: &[&str],
        open: &[usize],
    ) -> bool {
        for (j, a) in pairs {
            let tells = open.iter().any(|i| mentions(&pats[*j], *i));
            if tells && self.peek_ty(a) == Some(Ty::Void) {
                self.void_value(strip(a), &format!("for `{}`", names[*j]));
                return true;
            }
        }
        false
    }

    /// Reports the call `e`, which returns nothing, where a value goes `place`.
    pub(super) fn void_value(&mut self, e: &Expr, place: &str) {
        let msg = format!("`{}` has no value {place}", flat(self.text(e)));
        let hint = "it returns nothing: put the call on a line of its own".to_string();
        self.err("R8.void_value", e.pos, msg, Some(hint));
    }

    /// Takes about the length of the key of `t` from `room`, without writing it.
    fn fits(&self, t: Ty, room: &mut usize) -> bool {
        let own = match t {
            Ty::Named(id) => self.types[id as usize].key.len(),
            _ => 1,
        };
        let Some(left) = room.checked_sub(own) else {
            return false;
        };
        *room = left;
        match t {
            Ty::Opt(i) => self.fits(self.opts[i as usize], room),
            Ty::List(i) => self.fits(self.lists[i as usize], room),
            Ty::Res(i) => {
                let (v, e) = self.ress[i as usize];
                self.fits(v, room) && self.fits(e, room)
            }
            Ty::Map(i) => {
                let (k, v) = self.maps[i as usize];
                self.fits(k, room) && self.fits(v, room)
            }
            Ty::Func(i) => {
                let (r, ps) = &self.ftys[i as usize];
                self.fits(*r, room) && ps.iter().all(|p| self.fits(p.0, room))
            }
            _ => true,
        }
    }

    fn tk_elem(&self, t: Ty) -> String {
        match t {
            Ty::Res(_) | Ty::Func(_) => format!("({})", self.tk(t)),
            _ => self.tk(t),
        }
    }

    /// A type written in the spelling of keys, without reporting anything.
    fn ty_text(&mut self, s: &str) -> Ty {
        self.quiet(|c| c.ty_top(&mut { s }, Pos::default(), false, true))
            .0
    }

    /// Can `<` compare values of this type: numbers, `rune`, `str` and `ordered` type parameters.
    pub(super) fn is_ordered(&self, t: Ty) -> bool {
        t.is_number()
            || matches!(t, Ty::Rune | Ty::Str | Ty::Err)
            || matches!(t, Ty::Named(id) if self.types[id as usize].opaque == Some(true))
    }

    /// An opaque type that is not ordered: `<` on it is R28.
    pub(super) fn unordered_param(&self, t: Ty) -> bool {
        matches!(t, Ty::Named(id) if self.types[id as usize].opaque == Some(false))
    }

    /// A generic type written with type arguments: `Pair[int, str]`; `s` is at its `[`. `n` is
    /// its name as file `k` writes it.
    pub(super) fn generic_application(
        &mut self,
        k: usize,
        n: &'a str,
        s: &mut &str,
        pos: Pos,
    ) -> Ty {
        let mut raw = n.to_string();
        let mut args: Vec<String> = Vec::new();
        if s.starts_with('[') {
            let mut depth = 0i32;
            let mut end = s.len();
            for (i, c) in s.char_indices() {
                match c {
                    '[' => depth += 1,
                    ']' => {
                        depth -= 1;
                        if depth == 0 {
                            end = i;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let inner = &s[1..end.max(1)];
            args = split_top(inner).into_iter().map(String::from).collect();
            raw = match k == self.cur_mod {
                true => format!("{n}[{inner}]"),
                false => format!("{}[{inner}]", self.marked(k, n)),
            };
            *s = s.get(end + 1..).unwrap_or("");
        }
        let tys: Vec<Ty> = args
            .iter()
            .map(|a| {
                let mut t = a.as_str();
                self.ty_top(&mut t, pos, false, true)
            })
            .collect();
        self.generic_type(self.declaration(k, n), tys, &raw, pos)
    }

    /// The instance of the generic type `n` of file `k`: its type, or `Err` while the driver
    /// still has to write it. `raw` is how the place writes it.
    fn generic_type(&mut self, (k, n): (usize, String), tys: Vec<Ty>, raw: &str, pos: Pos) -> Ty {
        let n = n.as_str();
        let Some((_, g)) = self.generic_of_key(k, n) else {
            return Ty::Err;
        };
        let tps = g.tparams;
        if tys.len() != tps.len() {
            let n = self.generic_text(k, n);
            let msg = format!("`{n}` takes {}, found {}", plural(tps.len()), tys.len());
            self.err("R27.type_arg_count", pos, msg, None);
            return Ty::Err;
        }
        if tys.contains(&Ty::Err) {
            return Ty::Err;
        }
        for (p, t) in tps.iter().zip(&tys) {
            let ordered = matches!(&p.bound, Some((b, _)) if b == "ordered");
            if ordered && !self.is_ordered(*t) {
                self.ordered_missing(n, &p.name, *t, pos);
                return Ty::Err;
            }
        }
        let Some(args) = self.arg_keys((k, n), &tys, pos) else {
            return Ty::Err;
        };
        let key = format!("{n}[{}]", args.join(","));
        let own = k == self.cur_mod;
        if raw != key || !own {
            let meant = if own {
                key.clone()
            } else {
                self.marked(k, &key)
            };
            self.aliases.insert(raw.to_string(), meant);
        }
        if let Some(id) = self.type_of_key(k, &key) {
            self.inst_args.insert(id, tys);
            return Ty::Named(id);
        }
        if self.void_type_arg(n, tps, &tys, pos) {
            return Ty::Err;
        }
        let shown: Vec<String> = tys.iter().map(|t| self.tn(*t)).collect();
        let display = format!("{n}[{}]", shown.join(", "));
        self.want(Request {
            is_type: true,
            module: k,
            generic: n.to_string(),
            key,
            display,
            args,
            pos,
            derived: None,
        });
        Ty::Err
    }

    fn ordered_missing(&mut self, name: &str, param: &str, found: Ty, pos: Pos) {
        let msg = format!(
            "`{name}` needs `{param}` to be ordered, found {}",
            self.tn(found)
        );
        let hint = "only numbers, rune and str are ordered".to_string();
        self.err("R28.ordered_missing", pos, msg, Some(hint));
    }

    /// Asks the driver for an instance.
    fn want(&mut self, r: Request) {
        // the driver may turn down a copy where it hears the program itself (`Growth::stops`)
        let copy = r.pos.offset >= self.stride;
        let first = (self.requested).insert((r.module, r.key.clone(), copy));
        // `bare` needs every place that asks (`proven_old_forms`)
        if first || self.bare {
            self.requests.push(r);
        }
    }

    /// `e` stands in a copy of generic text, not in the source or in the copy that stands for the
    /// declaration itself.
    pub(super) fn in_copy(&self, e: &Expr) -> bool {
        e.pos.offset >= self.stride
    }

    fn copy_of(&self, pos: Pos) -> Option<&'a Written> {
        let index = (pos.offset / self.stride).checked_sub(1)?;
        self.whole.copies.get(index as usize)
    }

    /// Is `e` in a copy of a generic declaration? That one has chosen the type arguments already;
    /// a derived text has no declaration behind it.
    fn in_template_copy(&self, e: &Expr) -> bool {
        self.copy_of(e.pos).is_some_and(|c| !c.derived)
    }

    /// Keeps the type arguments chosen at `e` for the copies of the text around it.
    fn choose(&mut self, e: &Expr, tys: &[Ty]) {
        let keys = tys.iter().map(|t| self.tk(*t)).collect();
        self.chosen.insert((e.pos.offset, e.end), keys);
    }

    /// The type arguments at `e` in a copy: those chosen in the declaration, with the copy's own
    /// types for the type parameters. Inferring them again would read a `T` that is `?int` as a
    /// `?U`. `None` while the declaration has none or an instance is still to be written.
    fn copied_args(&mut self, e: &Expr, name: &str, pos: Pos) -> Option<Vec<Ty>> {
        let env = &self.copy_of(e.pos)?.types;
        let at = (e.pos.offset % self.stride, e.end % self.stride);
        let Some(keys) = self.chosen.get(&at).cloned() else {
            // counts only if the declaration has no message of its own
            let msg = format!("cannot infer the type arguments of `{name}`");
            self.err("R27.type_arg_missing", pos, msg, None);
            return None;
        };
        let mut tys = Vec::new();
        let words = keys.iter().flat_map(|k| generics::idents(k));
        if generics::replaced_len(words, env) > MAX_TEXT {
            self.oversized
                .get_or_insert_with(|| (name.to_string(), pos));
            return None;
        }
        for key in keys {
            let text = generics::subst_text(&key, env);
            tys.push(self.ty_top(&mut text.as_str(), pos, false, true));
        }
        (!tys.contains(&Ty::Err)).then_some(tys)
    }

    // ---- calls ----

    /// The type of an argument for inference, without anything it reports.
    pub(super) fn peek_ty(&mut self, a: &'a Expr) -> Option<Ty> {
        let inner = strip(a);
        if typeless(inner) || self.generic_struct_lit(inner) {
            return None;
        }
        let at = (inner.pos.offset, inner.end);
        if let Some(look) = self.looked(at) {
            return Some(look.ty);
        }
        let outer = self.peek_at.replace(at);
        let ((t, _), found) = self.quiet(|c| c.expr(inner));
        self.peek_at = outer;
        self.keep_look(at, t, found);
        Some(t)
    }

    /// An earlier look at the span `at` that would find the same now.
    pub(super) fn looked(&self, at: (u32, u32)) -> Option<&Look> {
        let look = self.looks.get(&at);
        look.filter(|l| l.unknown == self.unknown)
    }

    pub(super) fn keep_look(&mut self, at: (u32, u32), ty: Ty, errors: Vec<Diag>) {
        let unknown = self.unknown.clone();
        let look = Look {
            ty,
            errors,
            unknown,
        };
        self.looks.insert(at, look);
    }

    /// Checks without reporting: what `check` reports is dropped, and a name it reported counts
    /// as unreported again. Also returns the dropped errors.
    pub(super) fn quiet<T>(&mut self, check: impl FnOnce(&mut Self) -> T) -> (T, Vec<Diag>) {
        let mark = self.reported();
        let r = check(self);
        let dropped = self.diags.split_off(mark.diags);
        self.unreport(&mark);
        (r, dropped)
    }

    /// A literal of a generic struct: like `[]`, it has no type without its place (R27).
    fn generic_struct_lit(&self, e: &Expr) -> bool {
        matches!(&e.kind, ExprKind::StructLit(n, _) if self.gen_types.contains_key(n.as_str()))
    }

    /// An argument that is a literal of a generic struct and would tell one of the `open`
    /// parameters reports that it has no place, instead of the call (R27.struct_needs_type).
    fn struct_lit_without_place(
        &mut self,
        pats: &[Pat],
        pairs: &[(usize, &'a Expr)],
        open: &[usize],
    ) -> bool {
        let lit = pairs.iter().find(|(j, a)| {
            self.generic_struct_lit(strip(a)) && open.iter().any(|i| mentions(&pats[*j], *i))
        });
        let Some((_, a)) = lit else { return false };
        self.expr(strip(a));
        true
    }

    fn bind(&self, i: usize, t: Ty, from: usize, binds: &mut Binds) -> Result<(), (Ty, usize)> {
        if t == Ty::Err {
            return Ok(());
        }
        let Some((b, f)) = binds[i].filter(|b| b.0 != Ty::Void) else {
            binds[i] = Some((t, from));
            return Ok(());
        };
        // `void` tells nothing where another argument or the place tells a type
        if b == t || t == Ty::Void {
            return Ok(());
        }
        if t.is_lit() && (lit_fits_type(t, b) || b.is_lit()) {
            if b == Ty::IntLit && t == Ty::FloatLit {
                binds[i] = Some((t, f));
            }
            Ok(())
        } else if b.is_lit() && lit_fits_type(b, t) {
            binds[i] = Some((t, from));
            Ok(())
        } else {
            Err((b, f))
        }
    }

    /// Matches a written parameter type with the type of an argument.
    fn unify(
        &mut self,
        p: &Pat,
        t: Ty,
        from: usize,
        binds: &mut Binds,
    ) -> Result<(), (usize, Ty, usize)> {
        let wrap = |i: usize, r: Result<(), (Ty, usize)>| r.map_err(|(b, f)| (i, b, f));
        match p {
            Pat::Param(i) => wrap(*i, self.bind(*i, t, from, binds)),
            Pat::Name => Ok(()),
            Pat::List(q) => match t {
                Ty::List(i) => self.unify(q, self.lists[i as usize], from, binds),
                _ => Ok(()),
            },
            Pat::Map(k, v) => match t {
                Ty::Map(i) => {
                    let (kt, vt) = self.maps[i as usize];
                    self.unify(k, kt, from, binds)?;
                    self.unify(v, vt, from, binds)
                }
                _ => Ok(()),
            },
            // a `T` fits `?T` and `T|E` (R31)
            Pat::Opt(q) => match t {
                Ty::Opt(i) => self.unify(q, self.opts[i as usize], from, binds),
                t => self.unify(q, t, from, binds),
            },
            Pat::Res(v, e) => match t {
                Ty::Res(i) => {
                    let (vt, et) = self.ress[i as usize];
                    self.unify(v, vt, from, binds)?;
                    self.unify(e, et, from, binds)
                }
                t => self.unify(v, t, from, binds),
            },
            Pat::Func(r, ps) => match t {
                Ty::Func(i) => {
                    self.unify(r, self.ftys[i as usize].0, from, binds)?;
                    self.unify_params(ps, i, from, binds)
                }
                _ => Ok(()),
            },
            Pat::App(name, qs) => match t {
                Ty::Named(id) if self.is_instance_of(id, name) => {
                    let key = self.types[id as usize].key;
                    for (q, a) in qs.iter().zip(key_args(key)) {
                        let at = self.ty_text(a);
                        self.unify(q, at, from, binds)?;
                    }
                    Ok(())
                }
                _ => Ok(()),
            },
        }
    }

    /// Matches the written parameters of a function type with those of the function type `found`.
    fn unify_params(
        &mut self,
        params: &[Pat],
        found: u32,
        from: usize,
        binds: &mut Binds,
    ) -> Result<(), (usize, Ty, usize)> {
        let types = self.ftys[found as usize].1.clone();
        for (p, (t, _)) in params.iter().zip(types) {
            self.unify(p, t, from, binds)?;
        }
        Ok(())
    }

    /// Is the type an instance of the generic type `name` of file `k`?
    fn is_instance_of(&self, id: u32, (k, name): &(usize, String)) -> bool {
        let key = self.types[id as usize].key;
        let instance = key.split_once('[').is_some_and(|(base, _)| base == name);
        instance && self.module_of_type(id) == *k
    }

    /// `(parameter, argument)` pairs of a call by position and name.
    fn arg_pairs(params: &[Param], args: &'a [Expr]) -> Vec<(usize, &'a Expr)> {
        let arguments = (0..params.len()).filter(|&k| params[k].default.is_none());
        let arguments: Vec<usize> = arguments.collect();
        let mut out = Vec::new();
        for (k, a) in args.iter().enumerate() {
            match &a.kind {
                ExprKind::Named(n, v) => {
                    if let Some(j) = params.iter().position(|p| p.name == *n) {
                        out.push((j, &**v));
                    }
                }
                _ => out.extend(arguments.get(k).map(|&j| (j, a))),
            }
        }
        out
    }

    /// `some(x)` stays in the arguments that tell one of the `n` type parameters. For a parameter
    /// `?T` the value alone tells the same.
    fn keep_telling(&mut self, pats: &[Pat], pairs: &[(usize, &'a Expr)], n: usize) {
        for (j, a) in pairs {
            if (0..n).any(|i| mentions(&pats[*j], i)) {
                match (&strip(a).kind, &pats[*j]) {
                    (ExprKind::SomeVal(x), Pat::Opt(_)) => self.keep_some(x, true),
                    _ => self.keep_some(a, true),
                }
                self.keep_full_names(a);
            }
        }
    }

    /// Infers the type parameters from the arguments and reports a conflict between two of
    /// them (`false`).
    fn infer(
        &mut self,
        tps: &[TParam],
        pats: &[Pat],
        pairs: &[(usize, &'a Expr)],
        names: &[&str],
        binds: &mut Binds,
    ) -> bool {
        for (j, a) in pairs {
            let Some(t) = self.peek_ty(a) else { continue };
            let found = match (&pats[*j], t) {
                (Pat::Func(_, params), Ty::Func(i)) if self.gives_untyped(a) => {
                    self.unify_params(params, i, *j, binds)
                }
                (pat, t) => self.unify(pat, t, *j, binds),
            };
            if let Err((i, b, from)) = found {
                let msg = format!(
                    "`{}` is {} from `{}`, found {}",
                    tps[i].name,
                    self.tn(b),
                    names[from],
                    self.tn(t)
                );
                self.err("R27.infer_conflict", strip(a).pos, msg, None);
                return false;
            }
        }
        true
    }

    /// A function literal that does not write its return type.
    fn gives_untyped(&self, a: &'a Expr) -> bool {
        let a = strip(a);
        self.is_literal(a) && matches!(&a.kind, ExprKind::FuncLit(l) if l.ret.is_none())
    }

    /// What the values of function literals tell about the parameters that neither another
    /// argument nor the place tells: like every literal value they take the type of their place.
    fn infer_from_values(&mut self, pats: &[Pat], pairs: &[(usize, &'a Expr)], binds: &mut Binds) {
        for (j, a) in pairs {
            let Pat::Func(ret, _) = &pats[*j] else {
                continue;
            };
            if !self.gives_untyped(a) {
                continue;
            }
            let Some(Ty::Func(i)) = self.peek_ty(a) else {
                continue;
            };
            let mut told: Binds = vec![None; binds.len()];
            let value = self.ftys[i as usize].0;
            if self.unify(ret, value, *j, &mut told).is_err() {
                continue;
            }
            for (k, t) in told.iter().enumerate() {
                let Some((t, _)) = *t else { continue };
                // the place of `?int n = f((): find(x))` counts as `int`, the value is a `?int`
                let by_place = binds[k].filter(|(_, from)| *from == usize::MAX);
                if by_place.is_some_and(|(p, _)| p != t && p == self.peeled(t)) {
                    binds[k] = Some((t, *j));
                }
                // a type that does not fit is reported at the value, which gets it as its place
                let _ = self.bind(k, t, *j, binds);
            }
        }
    }

    /// What the place says about the type parameters: `ret` (the type the expression has,
    /// written with the parameters) against the type of the place.
    fn place_says(&mut self, ret: &Pat, place: Ty, n: usize) -> Binds {
        let mut told: Binds = vec![None; n];
        if place == Ty::Err || self.unify(ret, place, usize::MAX, &mut told).is_err() {
            // a place of another shape tells nothing; the value does not fit it (R8)
            return vec![None; n];
        }
        told
    }

    /// The place fills the parameters the arguments left open (R27). A literal argument
    /// takes the type of the place (`f64 x = max(3, 5)`); one that does not fit it is the
    /// error `(parameter, place type, literal, argument)`. An argument with a type of its
    /// own wins; a place of another type is then `R8` as for every value.
    fn merge_place(binds: &mut Binds, told: &Binds) -> Result<(), (usize, Ty, Ty, usize)> {
        for (i, t) in told.iter().enumerate() {
            let Some((pt, _)) = *t else { continue };
            match binds[i] {
                None | Some((Ty::Void, _)) => binds[i] = Some((pt, usize::MAX)),
                Some((b, from)) if b.is_lit() => {
                    if !lit_fits_type(b, pt) {
                        return Err((i, pt, b, from));
                    }
                    binds[i] = Some((pt, from));
                }
                Some(_) => {}
            }
        }
        Ok(())
    }

    /// `merge_place` for the place of an expression; reports the conflict at the argument.
    fn fill_from_place(
        &mut self,
        ret: &Pat,
        place: Ty,
        names: &[&str],
        pairs: &[(usize, &'a Expr)],
        binds: &mut Binds,
    ) -> bool {
        let told = self.place_says(ret, place, binds.len());
        let Err((i, pt, b, from)) = Self::merge_place(binds, &told) else {
            return true;
        };
        let at = pairs
            .iter()
            .find(|(j, _)| *j == from)
            .map(|(_, a)| strip(a).pos);
        let msg = format!(
            "`{}` is {} from the place, found {}",
            names[i],
            self.tn(pt),
            self.tn(b)
        );
        self.err("R27.infer_conflict", at.unwrap_or_default(), msg, None);
        false
    }

    /// `text` with each type parameter replaced by its type, or by `…` where none is known.
    fn subst_text(&self, text: &str, names: &[&str], binds: &Binds) -> String {
        let mut out = String::new();
        let mut word = String::new();
        for c in text.chars().map(Some).chain([None]) {
            if let Some(c) = c.filter(|c| c.is_alphanumeric() || *c == '_') {
                word.push(c);
                continue;
            }
            match names.iter().position(|n| *n == word) {
                Some(i) => match binds[i] {
                    None => out.push('…'),
                    Some((t, _)) => out.push_str(&self.code_ty(self.lit_default(t))),
                },
                None => out.push_str(&word),
            }
            word.clear();
            out.extend(c);
            if c == Some(',') {
                out.push(' ');
            }
        }
        out
    }

    /// `declare a variable with the type first: []int xs = empty()`. Where a type is open the line
    /// is an example with `int`, so that it compiles.
    fn declare_first(
        &self,
        ty: &str,
        names: &[&str],
        binds: &Binds,
        var: &str,
        value: &str,
    ) -> String {
        let ty = self.subst_text(ty, names, binds);
        let var = match var {
            "" if ty.starts_with("[]") => "xs",
            "" => "x",
            v => v,
        };
        let lead = if ty.contains('…') {
            ", for example"
        } else {
            ":"
        };
        let ty = self.spell(&ty.replace('…', "int"));
        format!("declare a variable with the type first{lead} {ty} {var} = {value}")
    }

    /// The hint where the type parameters `open` of `s` have no type, or without the written
    /// type arguments not the one in `binds`: a variable takes the value where its type tells
    /// them, else the argument that does. `told` is what the arguments tell.
    fn place_hint(
        &self,
        s: &Shape,
        pairs: &[(usize, &Expr)],
        told: &Binds,
        binds: &Binds,
        open: &[usize],
    ) -> String {
        let untold_by_result = |i: usize| {
            let fits = |b: Ty| binds[i].is_some_and(|(t, _)| lit_fits_type(b, t));
            !mentions(&s.ret, i) || told[i].is_some_and(|(b, _)| !fits(b))
        };
        let arg = open.iter().find(|i| untold_by_result(**i)).and_then(|&i| {
            let from = told[i].map(|(_, j)| j);
            pairs
                .iter()
                .find(|(j, _)| from.map_or(mentions(&s.pats[*j], i), |f| f == *j))
        });
        match arg {
            Some((j, a)) => {
                let (ty, name) = &s.params[*j];
                self.declare_first(ty, &s.names, binds, name, self.text(strip(a)))
            }
            None => match (&s.tried, &s.ret) {
                (Some(line), Pat::Res(v, _) | Pat::Opt(v))
                    if open.iter().all(|i| mentions(v, *i)) =>
                {
                    self.declare_first(opened_text(&s.ret_text), &s.names, binds, s.var, line)
                }
                _ => self.declare_first(&s.ret_text, &s.names, binds, s.var, &s.plain),
            },
        }
    }

    /// The hint where the type parameters `open` have no type at all: a line that compiles, for
    /// the argument that lacks its own place, else for the value.
    fn missing_type_hint(
        &self,
        s: &Shape,
        pairs: &[(usize, &Expr)],
        binds: &Binds,
        open: &[usize],
    ) -> String {
        let tells = |j: usize| open.iter().any(|i| mentions(&s.pats[j], *i));
        for (j, a) in pairs.iter().filter(|(j, _)| tells(*j)) {
            let a = strip(a);
            let example = match &a.without_parens().kind {
                ExprKind::ListLit(v) if v.is_empty() => "[]int",
                ExprKind::MapLit(v) if v.is_empty() => "map[str]int",
                ExprKind::NoneVal => "?int",
                _ => {
                    return self
                        .placeless_hint(a)
                        .unwrap_or_else(|| "declare a variable with the type first".to_string())
                }
            };
            if matches!(s.pats[*j], Pat::Param(_)) {
                let (name, value) = (s.params[*j].1, self.text(a));
                return format!(
                    "declare a variable with the type first, for example {example} {name} = {value}"
                );
            }
        }
        if let Pat::Res(value, error) = &s.ret {
            let only_error = |i: &&usize| mentions(error, **i) && !mentions(value, **i);
            if let Some(i) = open.iter().find(only_error) {
                let name = s.names[*i];
                return format!("only an argument can tell `{name}`: a place tells no error type");
            }
        }
        self.place_hint(s, pairs, binds, binds, open)
    }

    /// A request of `std.http` without a place: what its answer can be.
    fn http_place_missing(&mut self, function: &Expr, for_text: String) {
        let written = self.text(function);
        let msg = format!("no place says what `{written}` gives: a text, JSON or the whole answer");
        let line = for_text.replace(
            "declare a variable with the type first, for example int",
            "str",
        );
        let module = written.split('.').next().unwrap_or("http");
        let hint = format!(
            "write `{line}` for the text, or take a struct for JSON or a `{module}.Response`"
        );
        self.err("R27.type_arg_missing", function.pos, msg, Some(hint));
    }

    /// The hint of the value inside the argument `a` that had no place when it was looked at.
    fn placeless_hint(&self, a: &Expr) -> Option<String> {
        let look = self.looks.get(&(a.pos.offset, a.end))?;
        let placeless = |d: &&Diag| {
            matches!(
                d.id,
                "R27.type_arg_missing" | "R8.empty_list_place" | "R8.empty_map_place"
            )
        };
        look.errors.iter().find(placeless)?.hint.clone()
    }

    /// Does an argument that would tell an open type parameter still wait for its own instance?
    /// Until then the place would answer for it, and ask for an instance nobody calls.
    fn waits_for_argument(&self, pats: &[Pat], pairs: &[(usize, &Expr)], binds: &Binds) -> bool {
        let open = untold(binds);
        pairs.iter().any(|(j, a)| {
            open.iter().any(|i| mentions(&pats[*j], *i))
                && (self.waiting.iter()).any(|(from, to)| a.pos.offset <= *from && *to <= a.end)
        })
    }

    /// The types written at `ts` by type parameter: all of them, or only those of `result_only`,
    /// the parameters no argument can tell (`decode[Config](text)`). `None` for another count or
    /// a type that is wrong itself.
    fn written_types(
        &mut self,
        ts: &'a [TypeRef],
        n: usize,
        result_only: &[usize],
    ) -> Option<Binds> {
        let written: Vec<Ty> = ts.iter().map(|t| self.ty(t, false)).collect();
        let all: Vec<usize> = (0..n).collect();
        let params = if written.len() == n {
            &all[..]
        } else {
            result_only
        };
        if written.len() != params.len() || written.contains(&Ty::Err) {
            return None;
        }
        let mut binds: Binds = vec![None; n];
        for (i, t) in params.iter().zip(written) {
            binds[*i] = Some((t, usize::MAX));
        }
        Some(binds)
    }

    /// Type arguments where a value stands (`empty[int]()`, `Tree[int].Empty`, `max[int]`):
    /// they are written only in types (R27). `binds` are the types with them, `told` what the
    /// arguments tell. The fix comes once the whole statement is proven to mean the same
    /// without them (`proven_old_forms`); until then the hint names a place.
    fn old_form(
        &mut self,
        id: &'static str,
        (from, to): (u32, u32),
        s: &Shape,
        pairs: &[(usize, &Expr)],
        told: &Binds,
        binds: &Binds,
    ) {
        let differs = |i: &usize| told[*i].map(|b| self.lit_default(b.0)) != binds[*i].map(|b| b.0);
        let mut open: Vec<usize> = (0..binds.len()).filter(differs).collect();
        if open.is_empty() {
            open = (0..binds.len()).collect();
        }
        let hint = self.place_hint(s, pairs, told, binds, &open);
        self.report_old_form(id, (from, to), hint);
        self.old_forms.insert(
            from,
            OldForm {
                end: to,
                plain: s.plain.clone(),
                statement: None,
            },
        );
    }

    fn report_old_form(&mut self, id: &'static str, (from, to): (u32, u32), hint: String) {
        let msg = extra_type_args(self.span(from, to));
        self.err(id, self.pos_at(from), msg, Some(hint));
    }

    /// Type arguments that name no types for the parameters (another count, an unknown type):
    /// what they mean is open, so there is no fix.
    fn unusable_old_form(
        &mut self,
        id: &'static str,
        span: (u32, u32),
        s: &Shape,
        pairs: &[(usize, &Expr)],
        binds: &Binds,
    ) {
        let open = untold(binds);
        let hint = if open.is_empty() {
            s.plain.clone()
        } else {
            self.place_hint(s, pairs, binds, binds, &open)
        };
        self.report_old_form(id, span, hint);
    }

    /// Is `e` a place in a variable whose type is unknown? That was reported where it is declared.
    pub(super) fn reported_root(&self, e: &Expr) -> bool {
        let root = self.root_of(e).and_then(|(name, _)| self.local(&name));
        root.is_some_and(|l| l.ty == Ty::Err)
    }

    /// Reports the errors of an argument that no type could cure (an unknown name, an old form,
    /// `some` of a `?T`) instead of the type parameter it leaves open.
    fn argument_errors(&mut self, pats: &[Pat], pairs: &[(usize, &'a Expr)], open: usize) -> bool {
        let incurable = |d: &Diag| {
            d.id.starts_with("R4.")
                || d.id.starts_with("R16.")
                || d.id.starts_with("R27.type_arg_inferred")
                || d.id == "R12.some_plain"
                || d.id == "R27.void_type_arg"
                || d.id == "R8.void_value"
        };
        for (j, a) in pairs {
            if !mentions(&pats[*j], open) || typeless(strip(a)) {
                continue;
            }
            let a = strip(a);
            if self.reported_root(a) {
                return true;
            }
            let found = self.looks.get(&(a.pos.offset, a.end)).map(|l| &l.errors);
            let Some(found) = found.filter(|f| !f.is_empty() && f.iter().all(incurable)) else {
                continue;
            };
            if self.peek_at.is_some() {
                // only looked at: another check here would double the work at every level
                self.diags.extend(found.clone());
            } else {
                self.expr(a);
            }
            return true;
        }
        false
    }

    /// A call of a generic function: `max(3, 5)`, `[]int xs = empty()`. The arguments tell the
    /// type parameters, the place what they leave open (R27).
    pub(super) fn generic_call(
        &mut self,
        e: &'a Expr,
        f: &'a Expr,
        name: &'a str,
        targs: Option<&'a [TypeRef]>,
        args: &'a [Expr],
        place: Ty,
    ) -> (Ty, Val) {
        let Some(&g) = self.gen_funcs.get(name) else {
            return (Ty::Err, Val::Runtime);
        };
        let base = match &f.kind {
            ExprKind::TypeApp(b, _) => &**b,
            _ => f,
        };
        if self.in_template_copy(e) {
            return match self.copied_args(e, name, base.pos) {
                Some(tys) => self.call_instance(e, name, tys, args, base.pos),
                None => (Ty::Err, Val::Runtime),
            };
        }
        let names: Vec<&str> = g.tparams.iter().map(|p| p.name.as_str()).collect();
        let pnames: Vec<&str> = g.params.iter().map(|p| p.name.as_str()).collect();
        let home = self.module_at(g.pos);
        let plain = format!(
            "{}{}",
            self.span(e.pos.offset, base.end),
            self.span(f.end, e.end)
        );
        let opened = self.opened.get(&(e.pos.offset, e.end)).copied();
        let tried = opened.flatten().map(|(from, to)| {
            let (before, after) = (self.span(from, e.pos.offset), self.span(e.end, to));
            format!("{before}{plain}{after}")
        });
        let shape = Shape {
            params: (g.params.iter())
                .map(|p| (self.text_from(home, &p.ty.name, &names), p.name.as_str()))
                .collect(),
            pats: (g.params.iter())
                .map(|p| self.pat(home, &p.ty.name, &names))
                .collect(),
            ret: self.pat(home, &g.ret.name, &names),
            ret_text: self.text_from(home, &g.ret.name, &names),
            plain,
            var: "",
            tried,
            names,
        };
        let (names, pats, ret) = (&shape.names, &shape.pats, &shape.ret);
        let n = names.len();
        let targs = targs.filter(|_| !self.bare);
        let result_only: Vec<usize> = (0..n)
            .filter(|i| !pats.iter().any(|p| mentions(p, *i)))
            .collect();
        let written = targs.and_then(|ts| self.written_types(ts, n, &result_only));
        let all_written = written.iter().flatten().filter(|b| b.is_some()).count() == n;
        let pairs = Self::arg_pairs(&g.params, args);
        self.keep_telling(pats, &pairs, n);
        let mut told: Binds = vec![None; n];
        if all_written {
            self.quiet(|c| c.infer(&g.tparams, pats, &pairs, &pnames, &mut told));
        } else if !self.infer(&g.tparams, pats, &pairs, &pnames, &mut told) {
            return (Ty::Err, Val::Runtime);
        }
        let mut binds = told.clone();
        for (b, w) in binds.iter_mut().zip(written.iter().flatten()) {
            *b = w.or(*b);
        }
        if opened.is_some() && self.waits_for_argument(pats, &pairs, &binds) {
            return (Ty::Err, Val::Runtime);
        }
        if !self.fill_from_place(ret, place, names, &pairs, &mut binds) {
            return (Ty::Err, Val::Runtime);
        }
        self.infer_from_values(pats, &pairs, &mut told);
        self.infer_from_values(pats, &pairs, &mut binds);
        // a parameter that is never used has its own message already
        let used = generics::mentioned(&Decl::Func(g.clone()));
        if names.iter().any(|p| !used.contains(&p.to_string())) {
            return (Ty::Err, Val::Runtime);
        }
        if targs.is_some() {
            let (id, span) = ("R27.type_arg_inferred", (base.end, f.end));
            if written.is_none() {
                self.unusable_old_form(id, span, &shape, &pairs, &binds);
                return (Ty::Err, Val::Runtime);
            }
            self.old_form(id, span, &shape, &pairs, &told, &binds);
        }
        let open = untold(&binds);
        if !open.is_empty() && self.lacks_an_argument(e, g, args) {
            return (Ty::Err, Val::Runtime);
        }
        if let Some(&i) = open.first() {
            // the function literal for the block would tell it
            let func = matches!(pats.last(), Some(Pat::Func(..)));
            if self.block_stands_for(args.len(), pats.len(), func)
                || self.struct_lit_without_place(pats, &pairs, &open)
                || self.argument_errors(pats, &pairs, i)
                || self.void_argument(pats, &pairs, &pnames, &open)
                || self.void_told(&g.name, &g.tparams, &binds, base.pos)
            {
                return (Ty::Err, Val::Runtime);
            }
            let msg = format!(
                "cannot infer `{}` for `{}`: no place names the type",
                names[i], g.name
            );
            if self.whole.files.list[self.module_at(g.pos)].std == Some("http") {
                let hint = self.missing_type_hint(&shape, &pairs, &binds, &open);
                self.http_place_missing(base, hint);
                return (Ty::Err, Val::Runtime);
            }
            let hint = self.missing_type_hint(&shape, &pairs, &binds, &open);
            self.err("R27.type_arg_missing", base.pos, msg, Some(hint));
            return (Ty::Err, Val::Runtime);
        }
        let tys: Vec<Ty> = binds
            .iter()
            .map(|b| self.lit_default(b.map_or(Ty::Err, |b| b.0)))
            .collect();
        for (p, t) in g.tparams.iter().zip(&tys) {
            let ordered = matches!(&p.bound, Some((b, _)) if b == "ordered");
            if ordered && !self.is_ordered(*t) {
                self.ordered_missing(&g.name, &p.name, *t, base.pos);
                return (Ty::Err, Val::Runtime);
            }
        }
        self.choose(e, &tys);
        // an argument looked at for the inference of an outer call: a result only literals told
        // stays a literal, so the place of the outer call can still tell it
        // (`f64 v = id(max(3, 5))`); its own place comes with the outer instance
        if self.peek_at == Some((e.pos.offset, e.end)) {
            if let Pat::Param(i) = *ret {
                if let Some((t, _)) = binds[i].filter(|b| b.0.is_lit()) {
                    return (t, Val::Runtime);
                }
            }
        }
        let r = self.call_instance(e, name, tys, args, base.pos);
        if written.is_some() && self.misses(place, r.0) {
            return (Ty::Err, Val::Runtime);
        }
        r
    }

    /// The call `e` of the instance `name[tys]`, which the driver may still have to write.
    fn call_instance(
        &mut self,
        e: &'a Expr,
        name: &str,
        tys: Vec<Ty>,
        args: &'a [Expr],
        pos: Pos,
    ) -> (Ty, Val) {
        let Some(id) = self.fn_instance(name, &tys, pos) else {
            self.waiting.insert((e.pos.offset, e.end));
            // the arguments may still ask for instances of their own
            for a in args {
                self.peek_ty(a);
            }
            return (Ty::Err, Val::Runtime);
        };
        self.called(e, id);
        let ret = self.fns[id].ret;
        if !self.args(e, id, args, Vec::new()) {
            return (Ty::Err, Val::Runtime);
        }
        self.effect_in_default(e, Some(id));
        self.last_callee = Some(id);
        self.last_effect = None;
        (ret, Val::Runtime)
    }

    /// The instance of the generic function called `name` here for `tys`; `None` while the driver
    /// still has to write it or cannot.
    fn fn_instance(&mut self, name: &str, tys: &[Ty], pos: Pos) -> Option<usize> {
        let tparams = &self.gen_funcs.get(name)?.tparams;
        let (module, name) = self.declaration(self.cur_mod, name);
        let args = self.arg_keys((module, &name), tys, pos)?;
        let key = format!("{name}[{}]", args.join(","));
        let found = self.fn_of_key(module, &key);
        if found.is_none() && self.is_derived(module, &name) && self.has_open_part(tys[0]) {
            return None;
        }
        if found.is_none() && !self.void_type_arg(&name, tparams, tys, pos) {
            let shown: Vec<String> = tys.iter().map(|t| self.tn(*t)).collect();
            let derived = self.derived(module, &name, tys[0]);
            self.want(Request {
                is_type: false,
                derived,
                module,
                display: format!("{name}[{}]", shown.join(", ")),
                generic: name,
                key,
                args,
                pos,
            });
        }
        found
    }

    /// Notes the instance of a generic function that `e` calls or names, for the backend.
    fn called(&mut self, e: &Expr, id: usize) {
        let f = self.fns[id].decl;
        let key = self.marked(self.module_at(f.pos), &f.name);
        self.callees.insert((e.pos.offset, e.end), key);
    }

    /// A value with written type arguments that does not fit its place: their message is the
    /// only one.
    fn misses(&self, place: Ty, t: Ty) -> bool {
        place != Ty::Err && self.peeled(t) != place
    }

    /// A literal that settled nothing is an `int` or an `f64`.
    fn lit_default(&self, t: Ty) -> Ty {
        match t {
            Ty::IntLit => Ty::Int,
            Ty::FloatLit => Ty::Num(Num::F64),
            t => t,
        }
    }

    /// The generic enum a name or `Tree[int]` stands for.
    fn generic_enum_name(&self, base: &'a Expr) -> Option<&'a str> {
        let b = match &base.kind {
            ExprKind::TypeApp(b, _) => &**b,
            _ => base,
        };
        let ExprKind::Ident(n) = &b.kind else {
            return None;
        };
        let g = self.gen_types.get(n.as_str())?;
        (matches!(g.decl, Decl::Enum(_)) && self.local(n).is_none()).then_some(n.as_str())
    }

    /// `Tree.Leaf(3)`, `Tree[int] t = Tree.Empty`: a variant of a generic enum. The values tell
    /// the type parameters, the place what they leave open; without values at a place of a
    /// function type it is the constructor as a value (R26).
    pub(super) fn generic_variant(
        &mut self,
        e: &'a Expr,
        base: &'a Expr,
        m: &'a str,
        args: Option<&'a [Expr]>,
        place: Ty,
    ) -> Option<(Ty, Val)> {
        let name = self.generic_enum_name(base)?;
        if self.in_template_copy(e) {
            return Some(match self.copied_args(e, name, base.pos) {
                Some(tys) => self.variant_instance(e, base, (name, m), tys, args, place),
                None => (Ty::Err, Val::Runtime),
            });
        }
        let g = &self.gen_types[name];
        let (Decl::Enum(en), tps) = (g.decl, g.tparams) else {
            return None;
        };
        let (home, _) = self.declaration(self.cur_mod, name);
        let said = self.generic_text(home, &en.name);
        let names: Vec<&str> = tps.iter().map(|p| p.name.as_str()).collect();
        let Some(v) = en.variants.iter().find(|v| v.name == m) else {
            let vs: Vec<&str> = en.variants.iter().map(|v| v.name.as_str()).collect();
            let hint = closest(m, vs.into_iter()).map(|c| format!("did you mean {name}.{c}?"));
            let msg = format!("`{said}` has no variant `{m}`");
            self.err("R4.no_variant", e.pos, msg, hint);
            return Some((Ty::Err, Val::Runtime));
        };
        let n = names.len();
        let fields = v.fields.iter();
        let pats: Vec<Pat> = fields.map(|p| self.pat(home, &p.ty.name, &names)).collect();
        let fields = v.fields.iter();
        let fields = fields.map(|p| self.text_from(home, &p.ty.name, &names));
        let fields: Vec<String> = fields.collect();
        let pnames: Vec<&str> = v.fields.iter().map(|p| p.name.as_str()).collect();
        let whole = Pat::App((home, en.name.clone()), (0..n).map(Pat::Param).collect());
        let mut ty_text = format!("{name}[{}]", names.join(","));
        let no_values = args.is_none() && !v.fields.is_empty();
        let ctor = no_values && matches!(place, Ty::Func(_));
        if no_values {
            ty_text = format!("{ty_text}({})", fields.join(","));
        }
        let ret = if ctor {
            Pat::Func(Box::new(whole), pats.clone())
        } else {
            whole
        };
        let shape = Shape {
            params: fields.into_iter().zip(pnames.iter().copied()).collect(),
            pats,
            ret,
            ret_text: ty_text,
            plain: format!("{name}{}", self.span(base.end, e.end)),
            var: if no_values { "f" } else { "" },
            tried: None,
            names,
        };
        let (names, pats) = (&shape.names, &shape.pats);
        let targs = match &base.kind {
            ExprKind::TypeApp(b, ts) if !self.bare => Some((b.end, ts)),
            _ => None,
        };
        let written = targs.and_then(|(_, ts)| self.written_types(ts, n, &[]));
        let pairs: Vec<(usize, &'a Expr)> = args
            .unwrap_or_default()
            .iter()
            .enumerate()
            .filter(|(k, _)| *k < pats.len())
            .collect();
        self.keep_telling(pats, &pairs, n);
        let mut told: Binds = vec![None; n];
        if written.is_some() {
            self.quiet(|c| c.infer(tps, pats, &pairs, &pnames, &mut told));
        } else if !self.infer(tps, pats, &pairs, &pnames, &mut told) {
            return Some((Ty::Err, Val::Runtime));
        }
        let mut binds = written.clone().unwrap_or_else(|| told.clone());
        if !self.fill_from_place(&shape.ret, place, names, &pairs, &mut binds) {
            return Some((Ty::Err, Val::Runtime));
        }
        self.infer_from_values(pats, &pairs, &mut told);
        self.infer_from_values(pats, &pairs, &mut binds);
        if let Some((from, _)) = targs {
            let (id, span) = ("R27.type_arg_inferred_variant", (from, base.end));
            if written.is_none() {
                self.unusable_old_form(id, span, &shape, &pairs, &binds);
                return Some((Ty::Err, Val::Runtime));
            }
            self.old_form(id, span, &shape, &pairs, &told, &binds);
            if no_values && !ctor {
                return Some((Ty::Err, Val::Runtime));
            }
        }
        let open = untold(&binds);
        if let Some(&i) = open.first() {
            // the function literal for a block after the call would tell it
            let func = matches!(pats.last(), Some(Pat::Func(..)));
            let given = args.map_or(0, |a| a.len());
            if self.block_stands_for(given, pats.len(), func)
                || self.struct_lit_without_place(pats, &pairs, &open)
                || self.argument_errors(pats, &pairs, i)
                || self.void_argument(pats, &pairs, &pnames, &open)
                || self.void_told(&en.name, tps, &binds, base.pos)
            {
                return Some((Ty::Err, Val::Runtime));
            }
            let msg = format!(
                "cannot infer `{}` for `{said}.{m}`: no place names the type",
                names[i]
            );
            let hint = self.missing_type_hint(&shape, &pairs, &binds, &open);
            self.err("R27.type_arg_missing", base.pos, msg, Some(hint));
            return Some((Ty::Err, Val::Runtime));
        }
        let tys: Vec<Ty> = binds
            .iter()
            .map(|b| self.lit_default(b.map_or(Ty::Err, |b| b.0)))
            .collect();
        self.choose(e, &tys);
        let r = self.variant_instance(e, base, (name, m), tys, args, place);
        if written.is_some() && self.misses(place, r.0) {
            return Some((Ty::Err, Val::Runtime));
        }
        Some(r)
    }

    /// The variant `m` of the instance `name[tys]`: its value, or at a place of a function type
    /// its constructor.
    fn variant_instance(
        &mut self,
        e: &'a Expr,
        base: &'a Expr,
        (name, m): (&str, &'a str),
        tys: Vec<Ty>,
        args: Option<&'a [Expr]>,
        place: Ty,
    ) -> (Ty, Val) {
        let raw = format!(
            "{name}[{}]",
            tys.iter()
                .map(|t| self.tk(*t))
                .collect::<Vec<_>>()
                .join(",")
        );
        let t = self.generic_type(self.declaration(self.cur_mod, name), tys, &raw, base.pos);
        let Ty::Named(eid) = t else {
            self.waiting.insert((e.pos.offset, e.end));
            if let Some(args) = args {
                for a in args {
                    self.peek_ty(a);
                }
            }
            return (Ty::Err, Val::Runtime);
        };
        self.enum_bases.insert((base.pos.offset, base.end), eid);
        if args.is_none() && matches!(place, Ty::Func(_)) {
            if let Some(t) = self.ctor_of(eid, m) {
                return (t, Val::Runtime);
            }
        }
        self.variant(e, eid, m, args)
    }

    /// The type a struct literal builds: the place says which instance of a generic struct.
    pub(super) fn generic_struct_place(
        &mut self,
        e: &Expr,
        name: &str,
        inits: &'a [FieldInit],
        place: Ty,
    ) -> Option<u32> {
        let generic = self.declaration(self.cur_mod, name);
        if let Ty::Named(id) = self.peeled(place) {
            if self.is_instance_of(id, &generic) {
                return Some(id);
            }
        }
        let msg = format!("nothing here says which `{name}[…]` this is");
        // the values tell which types the place would write
        let g = self.gen_types.get(name)?;
        let (decl, tps) = (g.decl, g.tparams);
        let names: Vec<&str> = tps.iter().map(|p| p.name.as_str()).collect();
        let mut binds: Binds = vec![None; names.len()];
        let decls = match decl {
            Decl::Struct(s) => &s.fields[..],
            _ => &[],
        };
        let pats: Vec<Pat> = (decls.iter())
            .map(|f| self.pat(generic.0, &f.ty.name, &names))
            .collect();
        let fields: Vec<&str> = decls.iter().map(|f| f.name.as_str()).collect();
        let pairs: Vec<(usize, &'a Expr)> = (inits.iter())
            .filter_map(|i| Some((fields.iter().position(|f| *f == i.name)?, &i.value)))
            .collect();
        for (k, a) in &pairs {
            if let Some(t) = self.peek_ty(a) {
                let _ = self.unify(&pats[*k], t, *k, &mut binds);
            }
        }
        let open = untold(&binds);
        if open.iter().any(|i| self.argument_errors(&pats, &pairs, *i))
            || self.void_argument(&pats, &pairs, &fields, &open)
            || self.void_told(&generic.1, tps, &binds, e.pos)
        {
            return None;
        }
        let ts: Vec<String> = binds
            .iter()
            .map(|b| b.map_or("…".to_string(), |b| self.code_ty(self.lit_default(b.0))))
            .collect();
        let written = match self.text(e) {
            text if text.contains('\n') => format!("{name}{{…}}"),
            text => text.to_string(),
        };
        let hint = format!(
            "store it in a variable first: {name}[{}] p = {written}",
            ts.join(", ")
        );
        self.err("R27.struct_needs_type", e.pos, msg, Some(hint));
        None
    }

    /// `T` is a generic enum named in a pattern (`Tree.Leaf(x)`): the type of the `switch`.
    pub(super) fn generic_enum_of(&self, name: &str, over: Ty) -> Option<u32> {
        match over {
            Ty::Named(id) => {
                let generic = self.declaration(self.cur_mod, name);
                self.is_instance_of(id, &generic).then_some(id)
            }
            _ => None,
        }
    }

    /// `declare it: …`: the declaration of the opaque type `t` with `ordered` added (R28).
    pub(super) fn ordered_needed(&mut self, t: Ty, what: &str, pos: Pos) {
        let Ty::Named(id) = t else { return };
        let info = &self.types[id as usize];
        let (shown, key, tpos) = (info.name, info.key, info.pos);
        let owner = key.trim_start_matches('$').split('$').next().unwrap_or("");
        let decl: Option<&Decl> = match self.gen_funcs.get(owner) {
            Some(&f) => self
                .templates
                .iter()
                .find(|d| matches!(d, Decl::Func(g) if std::ptr::eq(g, f))),
            None => self.gen_types.get(owner).map(|g| g.decl),
        };
        let hint = decl.map(|d| format!("declare it: {}", self.header_text(d, Some(shown))));
        let msg = format!("`{what}` needs `{shown}` to be ordered");
        let mut d = Diag::new("R28.ordered_needed", pos, msg);
        d.hint = hint;
        let d = d.fix(tpos.offset, tpos.offset, "ordered ");
        self.diags.push(d);
    }
}

impl<'a> Checker<'a> {
    /// The generic declaration a function or method of an instance was copied from; the
    /// function itself if it is no copy.
    pub(super) fn template_of(&self, f: &'a Func) -> &'a Func {
        let named = f.recv.as_ref().map_or(&f.name, |r| &r.name);
        if !named.contains('[') {
            return f;
        }
        let templates = self.whole.templates[self.module_at(f.pos)].iter();
        let mut funcs = templates.filter_map(|d| match d {
            Decl::Func(t) => Some(t),
            _ => None,
        });
        let at = f.pos.offset % self.stride;
        funcs.find(|t| t.pos.offset == at).unwrap_or(f)
    }
}

/// The message for `[int]` in `id[int](2)` (R27).
pub(crate) fn extra_type_args(written: &str) -> String {
    let written = type_written(written);
    format!("`{written}` does not belong here: the compiler finds the type itself")
}

impl<'a> Checker<'a> {
    /// A method takes the type parameters of its type and has none of its own (R27).
    pub(super) fn method_tparams(&mut self, m: &Func) {
        if let Some(p) = m.tparams.first() {
            let msg = format!(
                "the method `{}` has its own type parameter `{}`, but only its type can have one",
                m.name, p.name
            );
            let hint = "write a function with the type parameter instead".to_string();
            self.err("R27.method_type_params", p.pos, msg, Some(hint));
        }
    }
}

impl<'a> Checker<'a> {
    /// A generic function where a value stands: `int(int, int) f = max`. The function type of
    /// the place tells the type arguments (R27, R26); `max[int]` is the old form.
    pub(super) fn generic_fn_value(
        &mut self,
        e: &'a Expr,
        base: &'a Expr,
        targs: Option<&'a [TypeRef]>,
        place: Ty,
    ) -> (Ty, Val) {
        let ExprKind::Ident(name) = &base.kind else {
            return (Ty::Err, Val::Runtime);
        };
        let Some(&g) = self.gen_funcs.get(name.as_str()) else {
            // a private generic function of a module
            if name.contains('.') && !self.gen_types.contains_key(name.as_str()) {
                return self.rvalue(base);
            }
            let msg = format!("`{}` is a type, not a value", self.text(e));
            self.err("R8.type_as_value", e.pos, msg, None);
            return (Ty::Err, Val::Runtime);
        };
        let names: Vec<&str> = g.tparams.iter().map(|p| p.name.as_str()).collect();
        let n = names.len();
        let arguments = g.params.iter().filter(|p| p.default.is_none());
        let params: Vec<&str> = arguments.map(|p| p.ty.name.as_str()).collect();
        let fty = format!("{}({})", g.ret.name, params.join(","));
        let home = self.module_at(g.pos);
        let shape = Shape {
            params: Vec::new(),
            pats: Vec::new(),
            ret: self.pat(home, &fty, &names),
            ret_text: self.text_from(home, &fty, &names),
            plain: name.clone(),
            var: "f",
            tried: None,
            names,
        };
        let (names, fty) = (&shape.names, &shape.ret_text);
        let targs = targs.filter(|_| !self.bare);
        let written = targs.and_then(|ts| self.written_types(ts, n, &[]));
        let told: Binds = vec![None; n];
        let mut binds = written.clone().unwrap_or_else(|| told.clone());
        self.fill_from_place(&shape.ret, place, names, &[], &mut binds);
        if targs.is_some() {
            let (id, span) = ("R27.type_arg_inferred", (base.end, e.end));
            if written.is_none() {
                self.unusable_old_form(id, span, &shape, &[], &binds);
                return (Ty::Err, Val::Runtime);
            }
            self.old_form(id, span, &shape, &[], &told, &binds);
        }
        if let Some(&i) = untold(&binds).first() {
            if matches!(place, Ty::Func(_)) {
                // a function type of another shape
                let msg = format!(
                    "expected {}, found {}",
                    self.tn(place),
                    fty.replace(',', ", ")
                );
                self.err("R8.type_mismatch", e.pos, msg, None);
            } else {
                let msg = format!(
                    "cannot infer `{}` for `{}`: no place names the type",
                    names[i], g.name
                );
                let hint = self.declare_first(fty, names, &binds, "f", name);
                self.err("R27.type_arg_missing", base.pos, msg, Some(hint));
            }
            return (Ty::Err, Val::Runtime);
        }
        let tys: Vec<Ty> = binds.iter().map(|b| b.map_or(Ty::Err, |b| b.0)).collect();
        for (p, t) in g.tparams.iter().zip(&tys) {
            let ordered = matches!(&p.bound, Some((b, _)) if b == "ordered");
            if ordered && !self.is_ordered(*t) {
                self.ordered_missing(&g.name, &p.name, *t, base.pos);
                return (Ty::Err, Val::Runtime);
            }
        }
        let Some(id) = self.fn_instance(name, &tys, base.pos) else {
            return (Ty::Err, Val::Runtime);
        };
        self.called(e, id);
        let t = self.fn_value_of(id);
        let missed = written.is_some() && self.misses(place, t);
        (if missed { Ty::Err } else { t }, Val::Runtime)
    }

    /// The name of a generic type where a value stands.
    pub(super) fn generic_name_value(&mut self, name: &str, pos: Pos) -> Option<(Ty, Val)> {
        if self.gen_types.contains_key(name) {
            let msg = format!("`{name}` is a type, not a value");
            self.err("R8.type_as_value", pos, msg, None);
            return Some((Ty::Err, Val::Runtime));
        }
        None
    }

    /// Takes its type from the other operand of `==` and `!=`: a generic call, variant or
    /// function whose type parameters the place may tell (R27).
    pub(super) fn types_from_other_operand(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Paren(x) => self.types_from_other_operand(x),
            ExprKind::Call(f, _) => !is_if_value(f) && self.types_from_other_operand(f),
            ExprKind::TypeApp(b, _) => self.types_from_other_operand(b),
            ExprKind::Ident(n) => {
                self.gen_funcs.contains_key(n.as_str()) && self.local(n).is_none()
            }
            ExprKind::Field(b, _) => self.generic_enum_name(b).is_some(),
            ExprKind::StructLit(..) => self.generic_struct_lit(e),
            ExprKind::IfExpr(..) | ExprKind::SwitchExpr(_) => true,
            _ => false,
        }
    }
}

impl<'a> Checker<'a> {
    /// The fixes of the old forms, by the place of the diagnostic. All old forms of a statement
    /// are removed together, so they are proven together: `bare` checked the same module as if
    /// no value had type arguments, and every expression of the statement has the same type and
    /// calls the same instance there. A statement with another error means nothing yet and gets
    /// no fix; the body of a block is not part of its head.
    pub(super) fn proven_old_forms(&self, bare: &Checker) -> HashMap<u32, (String, Fix)> {
        let mut doubts: Vec<u32> = (self.diags.iter().chain(&self.const_diags))
            .filter(|d| !d.id.starts_with("R27.type_arg_inferred"))
            .map(|d| d.pos.offset)
            .collect();
        doubts.extend(self.untyped.iter().map(|k| k.0));
        // an instance only `bare` asks for: a type is another one there
        doubts.extend(bare.requests.iter().map(|r| r.pos.offset));
        let (with, without) = (self.meanings(), bare.meanings());
        let differs = |(k, m): (&(u32, u32), _)| (without.get(k) != Some(m)).then_some(k.0);
        doubts.extend(with.iter().filter_map(differs));
        doubts.sort_unstable();
        let proven = |f: &OldForm| {
            let (from, to) = f.statement.unwrap_or((0, u32::MAX));
            let next = doubts.partition_point(|o| *o < from);
            doubts.get(next).is_none_or(|o| *o >= to)
        };
        self.old_forms
            .iter()
            .filter(|(_, f)| proven(f))
            .map(|(&from, f)| {
                let fix = Fix {
                    offset: from,
                    end: f.end,
                    text: String::new(),
                };
                (from, (f.plain.clone(), fix))
            })
            .collect()
    }

    /// What each expression means, by span: its type and the instance it calls or builds.
    fn meanings(&self) -> HashMap<(u32, u32), [String; 3]> {
        let mut out: HashMap<(u32, u32), [String; 3]> = HashMap::new();
        for (k, t) in &self.exprs {
            out.entry(*k).or_default()[0] = self.tk(*t);
        }
        for (k, c) in &self.callees {
            out.entry(*k).or_default()[1] = c.clone();
        }
        for (k, id) in &self.enum_bases {
            out.entry(*k).or_default()[2] = self.types[*id as usize].key.to_string();
        }
        out
    }
}
