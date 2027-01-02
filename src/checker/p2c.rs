//! Part 2c of the checker: `use std.…`, the types of collections and number widths,
//! literals, index, conversions, builtin methods and `for` over collections and
//! results (R2, R5, R8, R11, R14, R16, R28–R31, §4).

use super::*;
use crate::files::{foreign_key, C_KEY, IO_ERR, IO_ERR_KEY};
use missing::interpolatable;

/// The standard modules (R16).
pub const STD_MODULES: &[&str] = &[
    "c", "cli", "csv", "fs", "http", "io", "json", "math", "os", "process", "random", "secret",
    "time",
];

/// Signature of a builtin method or function (§4).
struct Sig {
    params: Vec<Ty>,
    ret: Ty,
    /// The method changes `self`: it needs a place before the dot (R7).
    changes: bool,
}

fn sig(params: &[Ty], ret: Ty, changes: bool) -> Sig {
    Sig {
        params: params.to_vec(),
        ret,
        changes,
    }
}

const VOID_VALUE: &str =
    "`void` is not the type of a value: it says that a function returns nothing";

const STR_METHODS: &[&str] = &[
    "len",
    "is_empty",
    "runes",
    "split",
    "split_once",
    "lines",
    "trim",
    "trim_start",
    "trim_end",
    "lower",
    "upper",
    "contains",
    "starts_with",
    "ends_with",
    "find",
    "replace",
    "repeat",
    "pad_left",
    "pad_right",
    "slice",
    "parse_int",
    "parse_f64",
];
const RUNE_METHODS: &[&str] = &["is_digit", "is_letter", "is_space", "to_digit"];
const INT_METHODS: &[&str] = &[
    "abs", "min", "max", "pad", "wrap_add", "wrap_sub", "wrap_mul", "to_int", "to_i8", "to_i16",
    "to_i32", "to_u8", "to_u16", "to_u32", "to_u64",
];
const F64_METHODS: &[&str] = &[
    "round", "trunc", "floor", "ceil", "sqrt", "abs", "min", "max", "fixed", "sin", "cos", "tan",
    "asin", "acos", "atan", "atan2", "exp", "ln", "log2", "log10", "pow",
];
const LIST_METHODS: &[&str] = &[
    "len", "is_empty", "push", "pop", "insert", "remove", "first", "last", "contains", "index_of",
    "count", "sort", "reverse", "swap", "slice", "join", "filter", "map", "sort_by", "any", "all",
];
const MAP_METHODS: &[&str] = &["len", "has", "remove", "add", "keys", "values"];
const IO_ERR_METHODS: &[&str] = &["text"];
/// Functions of `io` and `os` that the compiler and the runtime provide; `std_text` has the rest.
const IO_FUNCS: &[&str] = &["lines", "read_line", "read_file", "eprint", "write"];
const OS_FUNCS: &[&str] = &["args", "exit", "env", "cache_dir"];

/// What the compiler itself provides, by the type or module it belongs to.
pub fn built_in_names() -> [(&'static str, &'static [&'static str]); 9] {
    [
        ("functions", BUILTINS),
        ("str", STR_METHODS),
        ("rune", RUNE_METHODS),
        ("int", INT_METHODS),
        ("f64", F64_METHODS),
        ("list", LIST_METHODS),
        ("map", MAP_METHODS),
        ("io", IO_FUNCS),
        ("os", OS_FUNCS),
    ]
}

fn without_parens(mut e: &Expr) -> &Expr {
    while let ExprKind::Paren(inner) = &e.kind {
        e = inner;
    }
    e
}

impl<'a> Checker<'a> {
    // ---- use std.… (R16) ----

    pub(super) fn use_decl(&mut self, u: &'a UseDecl, after_other: bool) {
        self.uses_2c = true;
        let std = match u.std_module() {
            Some(module) => match STD_MODULES.iter().find(|m| **m == module) {
                Some(&known) => Some(known),
                None => {
                    let msg = format!("unknown standard module `{module}`");
                    let hint = format!("available: {}", STD_MODULES.join(", "));
                    self.err("R16.unknown_module", u.name_pos, msg, Some(hint));
                    return;
                }
            },
            None => None,
        };
        let (bound, bound_pos) = u.bound();
        // `use std.io` itself is what makes `io` taken; against another `use` it is a clash of two
        let used = self.uses.iter().any(|o| o.bound().0 == bound);
        if std != Some(bound) && !used && self.predefined(bound, bound_pos) {
            if let Some(d) = self.diags.last_mut() {
                d.hint = Some("give the module another name with `as`".into());
            }
            return;
        }
        let same = |o: &&&UseDecl| match std {
            Some(_) => o.std_module() == u.std_module(),
            None => o.target == u.target,
        };
        let first = self.uses.iter().find(same).copied();
        if after_other {
            let hint = "move it to the top of the file".to_string();
            let msg = format!(
                "`use {}` comes after another declaration, but every `use` belongs above them",
                u.path.join(".")
            );
            self.err("R16.use_order", u.pos, msg, Some(hint));
        }
        if let Some(first) = first {
            if !after_other {
                self.used_twice(u, first);
            }
            return;
        }
        if let Some(&other) = self.uses.iter().find(|o| o.bound().0 == bound) {
            self.use_name_taken(u, other.bound().1);
            return;
        }
        self.uses.push(u);
        let Some(known) = std else {
            return;
        };
        self.imports.push(known);
        if known == "c" {
            return;
        }
        // functions of `os` return it too; only `use std.io` gives the file its name
        let io_err = self
            .standard_io_err()
            .unwrap_or_else(|| self.add_io_err(u.pos));
        if known == "io" {
            self.type_ids.insert(IO_ERR, io_err);
        }
    }

    /// Adds the standard error type: one for the program, however many files use it.
    fn add_io_err(&mut self, pos: Pos) -> u32 {
        let strs = |names: &[&'static str]| names.iter().map(|n| (Ty::Str, *n)).collect();
        let variants = vec![
            VariantInfo {
                name: "NotFound",
                pos,
                fields: strs(&["path"]),
            },
            VariantInfo {
                name: "NoPermission",
                pos,
                fields: strs(&["path"]),
            },
            VariantInfo {
                name: "InvalidUtf8",
                pos,
                fields: strs(&["path"]),
            },
            VariantInfo {
                name: "Other",
                pos,
                fields: strs(&["path", "reason"]),
            },
        ];
        self.types.push(TypeInfo {
            key: IO_ERR_KEY,
            opaque: None,
            name: IO_ERR,
            pos,
            kind: Kind::Enum(variants),
            methods: HashMap::new(),
        });
        self.types.len() as u32 - 1
    }

    fn used_twice(&mut self, u: &UseDecl, first: &UseDecl) {
        let (path, earlier) = (u.path.join("."), first.path.join("."));
        let hint = if path == earlier {
            "remove this line".to_string()
        } else {
            format!("`{path}` is the same file as `{earlier}`: remove this line")
        };
        let msg = format!("`{path}` is already used");
        self.err("R16.use_twice", u.pos, msg, Some(hint));
    }

    /// The name of a `use` line is taken by `prev`, another `use` or a declaration.
    pub(super) fn use_name_taken(&mut self, u: &UseDecl, prev: Pos) {
        let (name, at) = u.bound();
        let msg = format!("`{name}` is already declared at {}", self.at(prev));
        let folders = u.path.len() > 1 && u.std_module().is_none() && u.alias.is_none();
        let against_use = self.uses.iter().any(|o| o.bound().0 == name);
        let hint = if folders && against_use {
            // `use b.x as bx`
            let path = u.path.join(".");
            format!(
                "give one of them another name: use {path} as {}",
                u.path.concat()
            )
        } else {
            "give the module another name with `as`".to_string()
        };
        self.err("R4.already_declared", at, msg, Some(hint));
    }

    /// The standard module `name` stands for in this file (`sio` -> `io`).
    pub(super) fn std_bound(&self, name: &str) -> Option<&'static str> {
        let u = self.uses.iter().find(|u| u.bound().0 == name)?;
        let module = u.std_module()?;
        STD_MODULES.iter().find(|m| **m == module).copied()
    }

    /// The `use` line of a module of the program that binds `name`.
    pub(super) fn user_module(&self, name: &str) -> Option<&'a UseDecl> {
        let mut own = self.uses.iter().filter(|u| u.std_module().is_none());
        own.find(|u| u.bound().0 == name).copied()
    }

    /// `io` or `os`, or their alias, as a name that is a module here (imported, not shadowed).
    pub(super) fn module_name(&self, e: &Expr) -> Option<&'static str> {
        let ExprKind::Ident(n) = &e.kind else {
            return None;
        };
        self.std_bound(n).filter(|_| self.local(n).is_none())
    }

    /// The enum a name before `.` stands for: `E`, or `io.Err`.
    pub(super) fn enum_of(&self, base: &Expr) -> Option<u32> {
        match &base.kind {
            ExprKind::Ident(tn) if self.local(tn).is_none() => self.enum_id(tn),
            ExprKind::Field(m, n) => {
                let module = self.module_name(m)?;
                self.enum_id(&format!("{module}.{n}"))
            }
            _ => None,
        }
    }

    // ---- types (R2) ----

    /// A written type (`T`, `?T`, `T|E`, `[]T`, `[N]T`, `map[K]V`, R2); `ret` allows
    /// `void` as `T` or `E`.
    pub(super) fn ty(&mut self, t: &TypeRef, ret: bool) -> Ty {
        self.ty_with(t, ret)
    }

    /// A parameter type; a function type `R(T1, mut T2)` is a type like any other (R26).
    pub(super) fn param_ty(&mut self, t: &TypeRef) -> Ty {
        self.ty_with(t, false)
    }

    fn ty_with(&mut self, t: &TypeRef, ret: bool) -> Ty {
        if t.name == "?" {
            return Ty::Err;
        }
        let mut s = t.name.as_str();
        let r = self.ty_top(&mut s, t.pos, ret, true);
        if self.is_2c(r) {
            self.uses_2c = true;
        }
        r
    }

    pub(super) fn ty_top(&mut self, s: &mut &str, pos: Pos, ret: bool, top: bool) -> Ty {
        let opt = s.starts_with('?');
        if opt {
            *s = &s[1..];
        }
        // `void(…)` is a function type: `void` is fine there, and only there
        let ret0 = ret;
        let ret = ret || top;
        let mut ty = self.ty_base(s, pos, ret);
        if opt {
            ty = self.opt_of(ty, pos);
        }
        if let Some(r) = s.strip_prefix('|') {
            *s = r;
            let et = self.ty_base(s, pos, ret);
            ty = self.res(ty, et);
        }
        if s.starts_with('(') {
            // one `(…)` per level: `int(int)(int)` returns an `int(int)`
            while s.starts_with('(') {
                let ps = self.fn_param_types(s, pos);
                ty = self.func_ty(ty, ps);
            }
            return ty;
        }
        let void_inside = match ty {
            Ty::Res(i) => {
                self.ress[i as usize].0 == Ty::Void || self.ress[i as usize].1 == Ty::Void
            }
            t => t == Ty::Void,
        };
        if void_inside && !ret0 {
            self.err("R8.void_not_type", pos, VOID_VALUE, None);
            return Ty::Err;
        }
        ty
    }

    /// The parameter types of the function type text at the `(`, each with its `mut`.
    fn fn_param_types(&mut self, s: &mut &str, pos: Pos) -> Vec<(Ty, bool)> {
        *s = &s[1..];
        let mut ps = Vec::new();
        while !s.is_empty() && !s.starts_with(')') {
            let unread = s.len();
            let m = s.strip_prefix("mut ");
            if let Some(r) = m {
                *s = r;
            }
            let t = self.ty_top(s, pos, false, true);
            ps.push((t, m.is_some()));
            *s = s.strip_prefix(',').unwrap_or(s);
            // standing still would fill the memory: rather end with an error
            assert!(s.len() < unread, "a type text is not read: `{s}`");
        }
        *s = s.strip_prefix(')').unwrap_or(s);
        ps
    }

    fn opt_of(&mut self, ty: Ty, pos: Pos) -> Ty {
        if ty == Ty::Void {
            let msg = "?void has no value that could be missing";
            self.err("R12.opt_void", pos, msg, Some("use void|E".into()));
            return Ty::Err;
        }
        self.opt(ty)
    }

    fn ty_elem(&mut self, s: &mut &str, pos: Pos) -> Ty {
        if let Some(r) = s.strip_prefix('(') {
            *s = r;
            let t = self.ty_top(s, pos, false, true);
            *s = s.strip_prefix(')').unwrap_or(s);
            return t;
        }
        let opt = s.starts_with('?');
        if opt {
            *s = &s[1..];
        }
        let t = self.ty_base(s, pos, false);
        if opt {
            self.opt_of(t, pos)
        } else {
            t
        }
    }

    fn standard_io_err(&self) -> Option<u32> {
        let at = self.types.iter().position(|t| t.key == IO_ERR_KEY);
        at.map(|id| id as u32)
    }

    pub(super) fn is_standard(&self, id: u32) -> bool {
        self.types[id as usize].key == IO_ERR_KEY
    }

    /// Is `t` the type `name` of the standard module `std`? Decided by its declaration: a type of
    /// the program with the same name is another one.
    pub(super) fn is_declared_in(&self, std: &str, name: &str, t: Ty) -> bool {
        let Ty::Named(id) = t else { return false };
        let file = &self.whole.files.list[self.module_of_type(id)];
        file.std == Some(std) && self.types[id as usize].key == name
    }

    pub(super) fn is_secret(&self, t: Ty) -> bool {
        self.is_declared_in("secret", "Text", t)
    }

    /// The way out where a secret has no form, for reading as for writing.
    pub(super) fn plain_instead(&self) -> String {
        let module = self.secret_module();
        format!(
            "use a str: `.plain` gives it, and `{module}.Text{{plain: …}}` makes a secret of it"
        )
    }

    /// The name of `std.secret` in the file being checked, or else in the first one that uses it.
    pub(super) fn secret_module(&self) -> &str {
        let all = self.whole.modules;
        let uses = all[self.cur_mod..].iter().chain(all).flat_map(|m| &m.decls);
        let mut bound = uses.filter_map(|d| match d {
            Decl::Use(u) if u.std_file() == Some("secret") => Some(u.bound().0),
            _ => None,
        });
        bound.next().unwrap_or("secret")
    }

    fn ty_base(&mut self, s: &mut &str, pos: Pos, ret: bool) -> Ty {
        if let Some((k, key)) = foreign_key(s) {
            // the arguments of an instance may just have been filled in: it may not exist yet
            let base = generics::base_of(key);
            let generic = self.generic_of_key(k, base).filter(|_| key != base);
            if let Some((name, _)) = generic {
                return self.generic_application(k, name, &mut &key[base.len()..], pos);
            }
            return self.type_of_key(k, key).map_or(Ty::Err, Ty::Named);
        }
        // only an instance key names it so
        if let Some(rest) = s.strip_prefix(IO_ERR_KEY) {
            *s = rest;
            return self.standard_io_err().map_or(Ty::Err, Ty::Named);
        }
        // `(T)`: a compound type that is one part of another, `?(void())`, `int|(?int)`
        if let Some(r) = s.strip_prefix('(') {
            *s = r;
            let t = self.ty_top(s, pos, false, true);
            *s = s.strip_prefix(')').unwrap_or(s);
            return t;
        }
        // the parser writes the removed `[N]T` as `[]T` (R5)
        if let Some(r) = s.strip_prefix("[]") {
            *s = r;
            let el = self.ty_elem(s, pos);
            return self.list(el);
        }
        if let Some(r) = s.strip_prefix("map[") {
            *s = r;
            let k = self.ty_elem(s, pos);
            *s = s.strip_prefix(']').unwrap_or(s);
            let v = self.ty_elem(s, pos);
            return self.map(k, v);
        }
        let end = s
            .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.' | '$')))
            .unwrap_or(s.len());
        let (n, rest) = s.split_at(end);
        *s = rest;
        if let Some((&g, _)) = self.gen_types.get_key_value(n) {
            return self.generic_application(self.cur_mod, g, s, pos);
        }
        match n {
            "int" => Ty::Int,
            "bool" => Ty::Bool,
            "str" => Ty::Str,
            "rune" => Ty::Rune,
            "void" if ret => Ty::Void,
            "void" => {
                self.err("R8.void_not_type", pos, VOID_VALUE, None);
                Ty::Err
            }
            "f32" => {
                self.err(
                    "S1.f32_unavailable",
                    pos,
                    "`f32` is not available in v0",
                    Some("use f64".into()),
                );
                Ty::Err
            }
            n if Num::from_name(n).is_some() => Ty::Num(Num::from_name(n).unwrap_or(Num::F64)),
            n => {
                let found = self.named_ty(n, pos);
                // the parser reads arguments after any type of a module; none takes them here
                if !s.starts_with('[') {
                    return found;
                }
                skip_arguments(s);
                if found != Ty::Err {
                    let msg = format!(
                        "`{n}[…]` is not how a list is written: `[]` goes in front of the element type"
                    );
                    self.err("R5.list_form", pos, msg, Some(format!("[]{n}")));
                }
                Ty::Err
            }
        }
    }

    fn named_ty(&mut self, n: &str, pos: Pos) -> Ty {
        match self.type_ids.get(n).copied() {
            Some(id) => Ty::Named(id),
            None if self.no_module_type(n, pos) || self.no_c_type(n, pos) => Ty::Err,
            None => {
                let prims = ["int", "bool", "str", "rune", "f64", "u8", "i32"];
                let written_so = |k: &&str| !k.contains('#');
                let known = self.type_ids.keys().copied().filter(written_so);
                let names = prims.into_iter().chain(known);
                let spelled: Vec<String> = names.map(|k| self.spell(k)).collect();
                let written = n.strip_prefix("_.").unwrap_or(n);
                let hint = closest(written, spelled.iter().map(String::as_str))
                    .map(|c| format!("did you mean {c}?"));
                // with `std.io` in the file, `io.Err` is the standard type and no module's
                let hint = match written {
                    IO_ERR if self.a_module_shows_io_err() => {
                        Some("give the module `io` another name with `as`".into())
                    }
                    _ => hint,
                };
                if !self.unimported(n, pos) {
                    let msg = format!("unknown type `{written}`");
                    self.err("R4.unknown_type", pos, msg, hint);
                }
                Ty::Err
            }
        }
    }

    /// Reports a key `_.M.…` whose `M` is a standard module the file has not imported.
    pub(super) fn unimported(&mut self, key: &str, pos: Pos) -> bool {
        let module = key.strip_prefix("_.").and_then(|k| k.split('.').next());
        let Some(&std) = module.and_then(|m| STD_MODULES.iter().find(|s| **s == m)) else {
            return false;
        };
        if std == "c" && !key.strip_prefix("_.c.").is_some_and(is_c_number) {
            return false;
        }
        let taken = self.std_bound(std).is_some() || self.user_module(std).is_some();
        if !taken {
            self.not_imported(std, pos);
        }
        !taken
    }

    /// The name the file calls a standard module by.
    pub(super) fn std_name(&self, std: &'static str) -> &str {
        let line = self.uses.iter().find(|u| u.std_module() == Some(std));
        line.map_or(std, |u| u.bound().0)
    }

    /// A type text of the compiler as the code of this file writes it, for hints: `sio.Err`.
    pub(super) fn spell(&self, text: &str) -> String {
        written_as(text, self.std_name("io"), self.std_name("c"))
    }

    /// `c.int`, in code of this file `sc.int` after `use std.c as sc`.
    pub(super) fn number_text(&self, n: Num) -> String {
        match n.in_c() {
            Some(name) if self.pasting.get() => format!("{}.{name}", self.std_name("c")),
            _ => n.name().into(),
        }
    }

    pub(super) fn code_ty(&self, t: Ty) -> String {
        let outer = self.pasting.replace(true);
        let text = self.tn(t);
        self.pasting.set(outer);
        self.spell(&text)
    }

    pub(super) fn not_imported(&mut self, m: &str, pos: Pos) {
        if self.unknown.iter().any(|n| n == m) {
            return;
        }
        self.unknown.push(m.to_string());
        let alias = self.uses.iter().find(|u| u.std_module() == Some(m));
        let hint = match alias {
            Some(u) => format!("`{m}` is imported as `{}`", u.bound().0),
            None if STD_MODULES.contains(&m) => format!("add use std.{m} at the top of the file"),
            None => self.own_module_hint(m),
        };
        self.err(
            "R16.not_imported",
            pos,
            format!("`{m}` is not imported"),
            Some(hint),
        );
    }

    /// The hint for a module of the program without a `use` line: its alias, a near name or the line.
    fn own_module_hint(&self, m: &str) -> String {
        let near = closest(m, self.uses.iter().map(|u| u.bound().0));
        self.module_hint(m)
            .or_else(|| near.map(|c| format!("did you mean {c}?")))
            .unwrap_or_else(|| format!("add use {m} at the top of the file"))
    }

    // ---- literals and their types (R8) ----

    /// The number type a literal at place `want` takes: through `?` and `|E`.
    pub(super) fn peeled(&self, mut w: Ty) -> Ty {
        while let Some(i) = self.inner(w) {
            w = i;
        }
        w
    }

    /// `t` is a literal expression: give it the type of its place (R8).
    pub(super) fn adopt(&mut self, want: Ty, t: Ty, v: Val, e: &Expr) -> (Ty, Val) {
        let target = self.peeled(want);
        let (ty, v) = match (t, v) {
            (Ty::IntLit, Val::Int(n)) if target.is_float() => {
                (Ty::Num(Num::F64), Val::Float(n as f64))
            }
            (Ty::IntLit, Val::Int(n)) => {
                let ty = if target.is_int() { target } else { Ty::Int };
                if !self.lit_fits(ty, n, e) {
                    return (Ty::Err, Val::Runtime);
                }
                (ty, Val::Int(n))
            }
            (Ty::FloatLit, v) => (Ty::Num(Num::F64), v),
            (t, v) => (t, v),
        };
        self.exprs.insert((e.pos.offset, e.end), ty);
        (ty, v)
    }

    /// Does the constant `n` fit the integer type `ty`? Reports R8 if not.
    pub(super) fn lit_fits(&mut self, ty: Ty, n: i128, e: &Expr) -> bool {
        let Some((lo, hi)) = ty.range() else {
            return true;
        };
        if n < lo || n > hi {
            if ty == Ty::Int || ty == Ty::IntLit {
                self.out_of_range(e.pos);
            } else {
                let msg = format!("expected {}, found {n}", self.tn(ty));
                let hint = format!("the value does not fit in {}", self.tn(ty));
                self.err("R8.type_mismatch", e.pos, msg, Some(hint));
            }
            return false;
        }
        self.folded.insert((e.pos.offset, e.end), n as i64);
        true
    }

    /// A value read where its type is settled: a literal without place becomes `int` or
    /// `f64`, a typed constant must fit its type (R8). `want` is the type of the place.
    pub(super) fn finish(&mut self, t: Ty, v: Val, e: &Expr, want: Option<Ty>) -> (Ty, Val) {
        match (t, v) {
            (Ty::IntLit | Ty::FloatLit, _) => self.adopt(want.unwrap_or(Ty::Int), t, v, e),
            (_, Val::Int(n)) if t.range().is_some() => {
                if !self.lit_fits(t, n, e) {
                    return (Ty::Err, Val::Runtime);
                }
                (t, v)
            }
            _ => (t, v),
        }
    }

    /// The read of a value for a place `want`: literals take its type.
    pub(super) fn settle(&mut self, want: Ty, t: Ty, v: Val, e: &Expr) -> (Ty, Val) {
        let (t, v) = self.finish(t, v, e, Some(want));
        self.expect(want, t, e);
        (t, v)
    }

    /// The hint for a value of the wrong number type: the conversion (R31).
    pub(super) fn conv_hint(&self, want: Ty, got: Ty, e: &Expr) -> Option<String> {
        let inner = match want {
            Ty::Opt(i) => self.opts[i as usize],
            t => t,
        };
        if got == Ty::Str && self.is_secret(inner) {
            let module = self.secret_module();
            return Some(format!("{module}.Text{{plain: {}}}", self.text(e)));
        }
        let ok = (want.is_int() && (got.is_number() || got == Ty::Rune))
            || (want.is_float() && got.is_int())
            || (want == Ty::Rune && got.is_int())
            || (want == Ty::Str && got == Ty::Rune);
        ok.then(|| format!("{}({})", self.tn(want), self.text(e)))
    }

    /// `f64` text form (R29): shortest digits, no exponent from 1e-6 to below 1e21.
    pub(super) fn f64_text(x: f64) -> String {
        if x.is_nan() {
            return "NaN".into();
        }
        if x.is_infinite() {
            return if x < 0.0 { "-inf" } else { "inf" }.into();
        }
        if x == 0.0 {
            return if x.is_sign_negative() { "-0" } else { "0" }.into();
        }
        let sign = if x < 0.0 { "-" } else { "" };
        let s = format!("{:e}", x.abs());
        let (mant, exp) = s.split_once('e').unwrap_or((&s, "0"));
        let exp: i32 = exp.parse().unwrap_or(0);
        let digits: String = mant.chars().filter(|c| *c != '.').collect();
        if !(-6..=20).contains(&exp) {
            return format!("{sign}{mant}e{exp}");
        }
        if exp >= 0 {
            let int_len = exp as usize + 1;
            let padded = format!("{digits:0<int_len$}");
            let (a, b) = padded.split_at(int_len);
            if b.is_empty() {
                format!("{sign}{a}")
            } else {
                format!("{sign}{a}.{b}")
            }
        } else {
            format!("{sign}0.{}{digits}", "0".repeat((-exp - 1) as usize))
        }
    }

    pub(super) fn float_lit(&mut self, e: &Expr, text: &str) -> (Ty, Val) {
        self.uses_2c = true;
        let f: f64 = text.parse().unwrap_or(0.0);
        let mantissa = text.split(['e', 'E']).next().unwrap_or("");
        let nonzero = mantissa.chars().any(|c| ('1'..='9').contains(&c));
        if f.is_infinite() || (f == 0.0 && nonzero) {
            let msg = format!("expected f64, found {text}");
            let hint = "the value does not fit in f64".to_string();
            self.err("R8.type_mismatch", e.pos, msg, Some(hint));
            return (Ty::Err, Val::Runtime);
        }
        (Ty::FloatLit, Val::Float(f))
    }

    pub(super) fn list_lit(&mut self, e: &'a Expr, items: &'a [Expr], place: Ty) -> (Ty, Val) {
        self.uses_2c = true;
        let known = |vs: &[(Ty, Val)]| {
            if vs.iter().all(|(_, v)| *v != Val::Runtime) {
                Val::Known
            } else {
                Val::Runtime
            }
        };
        match place {
            Ty::List(i) => {
                let t = self.lists[i as usize];
                let vs: Vec<_> = items.iter().map(|x| self.at_place(t, x, None)).collect();
                (place, known(&vs))
            }
            _ if items.is_empty() => {
                let msg = "`[]` has no type here: nothing says what the list holds";
                let hint = "give it a variable with a type first, for example []int xs = []";
                self.err("R8.empty_list_place", e.pos, msg, Some(hint.into()));
                (Ty::Err, Val::Runtime)
            }
            _ => {
                let (t, vs) = self.common(items);
                (self.list(t), known(&vs))
            }
        }
    }

    /// A value in a list or map without a place, which `kind` names.
    fn part(&mut self, x: &'a Expr, kind: &str) -> (Ty, Val) {
        let (t, v) = self.expr(x);
        if t != Ty::Void {
            return (t, v);
        }
        self.void_value(x, &format!("to put into a {kind}"));
        (Ty::Err, Val::Runtime)
    }

    /// Items without a place get one type, whatever their order (R5, Teil 2c): the type
    /// of the first that is not a literal, else `f64` if one is a float literal, else `int`.
    fn common(&mut self, items: &'a [Expr]) -> (Ty, Vec<(Ty, Val)>) {
        let all: Vec<_> = items.iter().collect();
        let raw = self.side_by_side(&all, |c, x| c.part(x, "list"));
        let concrete = raw
            .iter()
            .map(|r| r.0)
            .find(|t| !t.is_lit() && *t != Ty::Err);
        let t = match concrete {
            Some(t) => t,
            None if raw.iter().any(|r| r.0 == Ty::FloatLit) => Ty::Num(Num::F64),
            None if raw.iter().any(|r| r.0 == Ty::IntLit) => Ty::Int,
            None => return (Ty::Err, raw),
        };
        let vs = items
            .iter()
            .zip(raw)
            .map(|(x, (xt, xv))| self.settle(t, xt, xv, x))
            .collect();
        (t, vs)
    }

    /// A key that is a literal or a `const`, for the duplicate check (R30).
    fn key_text(&self, k: &Expr, v: Val) -> Option<String> {
        match (&k.kind, v) {
            (ExprKind::Str(segs), _) => {
                let mut s = String::from("s");
                for seg in segs {
                    match seg {
                        StrSeg::Lit(t) => s.push_str(t),
                        _ => return None,
                    }
                }
                Some(s)
            }
            (_, Val::Int(n)) => Some(format!("n{n}")),
            (ExprKind::Bool(b), _) => Some(format!("b{b}")),
            _ => None,
        }
    }

    pub(super) fn map_lit(
        &mut self,
        e: &'a Expr,
        entries: &'a [(Expr, Expr)],
        place: Ty,
    ) -> (Ty, Val) {
        self.uses_2c = true;
        let (kt, vt, ty) = match place {
            Ty::Map(i) => {
                let (k, v) = self.maps[i as usize];
                (Some(k), Some(v), Some(place))
            }
            _ if entries.is_empty() => {
                let msg = "`{}` has no type here: nothing says what the map holds";
                let hint = "give it a variable with a type first, for example map[str]int m = {}";
                self.err("R8.empty_map_place", e.pos, msg, Some(hint.into()));
                return (Ty::Err, Val::Runtime);
            }
            _ => (None, None, None),
        };
        let mut known = true;
        let mut seen: Vec<(String, Pos)> = Vec::new();
        let dup = |c: &mut Self, k: &Expr, v: Val, seen: &mut Vec<(String, Pos)>| {
            let Some(key) = c.key_text(k, v) else { return };
            match seen.iter().find(|(s, _)| *s == key) {
                Some((_, first)) => {
                    let msg = format!("duplicate key {}", c.text(k));
                    let hint = format!("first used at {}", c.at(*first));
                    c.err("R30.duplicate_key", k.pos, msg, Some(hint));
                }
                None => seen.push((key, k.pos)),
            }
        };
        let ty = match (kt, vt, ty) {
            (Some(kt), Some(vt), Some(ty)) => {
                for (k, v) in entries {
                    let (_, kv) = self.at_place(kt, k, None);
                    let (_, vv) = self.at_place(vt, v, None);
                    dup(self, k, kv, &mut seen);
                    known &= kv != Val::Runtime && vv != Val::Runtime;
                }
                ty
            }
            _ => {
                let keys: Vec<_> = entries.iter().map(|(k, _)| k).collect();
                let keys = self.side_by_side(&keys, |c, k| c.part(k, "map"));
                let vals: Vec<_> = entries.iter().map(|(_, v)| v).collect();
                let vals = self.side_by_side(&vals, |c, v| c.part(v, "map"));
                let pick = |raw: &[(Ty, Val)]| {
                    let concrete = raw
                        .iter()
                        .map(|r| r.0)
                        .find(|t| !t.is_lit() && *t != Ty::Err);
                    match concrete {
                        Some(t) => t,
                        None if raw.iter().any(|r| r.0 == Ty::FloatLit) => Ty::Num(Num::F64),
                        None if raw.iter().any(|r| r.0 == Ty::IntLit) => Ty::Int,
                        None => Ty::Err,
                    }
                };
                let (kt, vt) = (pick(&keys), pick(&vals));
                for ((k, v), ((ktt, kvv), (vtt, vvv))) in
                    entries.iter().zip(keys.into_iter().zip(vals))
                {
                    let (_, kv) = self.settle(kt, ktt, kvv, k);
                    let (_, vv) = self.settle(vt, vtt, vvv, v);
                    dup(self, k, kv, &mut seen);
                    known &= kv != Val::Runtime && vv != Val::Runtime;
                }
                self.map(kt, vt)
            }
        };
        (ty, if known { Val::Known } else { Val::Runtime })
    }

    // ---- index (R5, R6, R30) ----

    /// `base[idx]` with the type of `base` known; `bp` is the position of `[`.
    pub(super) fn index_of(
        &mut self,
        e: &'a Expr,
        (base, bt): (&'a Expr, Ty),
        idx: &'a Expr,
        written: bool,
    ) -> (Ty, Val) {
        self.uses_2c = true;
        match bt {
            Ty::Err => {
                self.rvalue(idx);
                (Ty::Err, Val::Runtime)
            }
            Ty::List(i) => {
                self.at_place(Ty::Int, idx, None);
                (self.lists[i as usize], Val::Runtime)
            }
            Ty::Map(i) => {
                let (k, v) = self.maps[i as usize];
                self.at_place(k, idx, None);
                (self.opt(v), Val::Runtime)
            }
            Ty::Str if !written => {
                self.at_place(Ty::Int, idx, None);
                (Ty::Rune, Val::Runtime)
            }
            Ty::Str => {
                self.rvalue(idx);
                self.str_write_error(e.pos, base);
                (Ty::Err, Val::Runtime)
            }
            t => {
                self.rvalue(idx);
                let msg = format!("cannot index {}", self.tn(t));
                self.err("R8.index_type", e.pos, msg, None);
                (Ty::Err, Val::Runtime)
            }
        }
    }

    fn str_write_error(&mut self, pos: Pos, base: &Expr) {
        let (cs, s) = (self.free_name("cs"), self.text(base));
        let hint = format!("change []rune {cs} = {s}.runes() and build a new str from {cs}");
        let msg = format!("`{s}` is a str, and a str cannot be changed in place");
        self.err("R8.index_str", pos, msg, Some(hint));
    }

    /// Reports `s[i]` of a `str` passed with `mut`: it can be read but is no place.
    pub(super) fn str_char_passed_mut(&mut self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Index(base, _, _)
                if self.exprs.get(&(base.pos.offset, base.end)) == Some(&Ty::Str) =>
            {
                self.str_write_error(e.pos, base);
                true
            }
            ExprKind::Paren(x) => self.str_char_passed_mut(x),
            _ => false,
        }
    }

    /// `stem`, or `stem2` and so on if any word of the source is already that name.
    fn free_name(&self, stem: &str) -> String {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let taken = |name: &str| self.src.split(|c| !word(c)).any(|w| w == name);
        let numbered = (2..).map(|n| format!("{stem}{n}"));
        let mut names = std::iter::once(stem.to_string()).chain(numbered);
        names.find(|n| !taken(n)).unwrap_or_default()
    }

    /// The way to a method that a `str` or a list does not have, if another form does it.
    fn access_hint(&self, bt: Ty, base: &Expr, m: &str, args: &[Expr]) -> Option<String> {
        match (bt, m, args) {
            (Ty::Str, "rune", []) => Some(format!("{}[0]", self.text(base))),
            (Ty::Str, "rune" | "char_at" | "at" | "charAt" | "char" | "get", [i]) => {
                let (s, i) = (self.text(base), self.text(i));
                Some(format!("{s}[{i}], the character that starts at byte {i}"))
            }
            (Ty::List(_), "at" | "get", [i]) => {
                Some(format!("{}[{}]", self.text(base), self.text(i)))
            }
            _ => None,
        }
    }

    /// Is `e` an entry of a map, `m[k]` or a part of one (`m[k].f`)? Not a place (R30).
    pub(super) fn map_entry(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Index(b, _, _) => {
                matches!(self.exprs.get(&(b.pos.offset, b.end)), Some(Ty::Map(_)))
                    || self.map_entry(b)
            }
            ExprKind::Field(b, _) | ExprKind::Paren(b) => self.map_entry(b),
            _ => false,
        }
    }

    pub(super) fn map_place_error(&mut self, place: &Expr) {
        let msg = format!(
            "`{}` changes an entry inside its map, which is not possible",
            flat(self.text(place))
        );
        let entry = self.written_entry(place);
        let hint = format!("read it, change the copy, and store it: {entry} = …");
        self.err("R30.map_entry_change", place.pos, msg, Some(hint));
    }

    /// The `m[k]` in `m[k].x`; `m[k]` itself where its type is not known.
    fn written_entry(&self, place: &Expr) -> String {
        match &place.kind {
            ExprKind::Index(base, ..)
                if matches!(
                    self.exprs.get(&(base.pos.offset, base.end)),
                    Some(Ty::Map(_))
                ) =>
            {
                flat(self.text(place))
            }
            ExprKind::Field(inner, _) | ExprKind::Index(inner, ..) | ExprKind::Paren(inner) => {
                self.written_entry(inner)
            }
            _ => "m[k]".to_string(),
        }
    }

    // ---- conversions T(x) (R31) ----

    pub(super) fn convert(&mut self, e: &'a Expr, name: &str, args: &'a [Expr]) -> (Ty, Val) {
        self.uses_2c = true;
        let target = match name {
            "int" => Ty::Int,
            "rune" => Ty::Rune,
            "str" => Ty::Str,
            "bool" => Ty::Bool,
            n => Num::from_name(n).map_or(Ty::Err, Ty::Num),
        };
        let user = target == Ty::Err;
        if user && self.struct_in_parens(e, name, args) {
            return (Ty::Err, Val::Runtime);
        }
        let name = &self.spell(name);
        if args.len() != 1 {
            let msg = format!("`{name}` takes 1 argument, found {}", args.len());
            for a in args {
                self.rvalue(a);
            }
            self.err("R8.arg_count", e.pos, msg, None);
            return (Ty::Err, Val::Runtime);
        }
        let a = &args[0];
        let (st, sv) = self.rvalue(a);
        if st == Ty::Err {
            return (Ty::Err, Val::Runtime);
        }
        if st == target {
            return (target, sv);
        }
        let ok = convertible(target, st);
        let tname = if user {
            name.to_string()
        } else {
            self.tn(target)
        };
        if !ok || user {
            let text = self.text(a);
            // a `str` shows any value, so there the value only has to be there
            let takes = |v: Ty| v == target || target == Ty::Str || convertible(target, v);
            let hint = match (target, st) {
                (_, Ty::Opt(_) | Ty::Res(_)) if !user => self
                    .inner(st)
                    .filter(|&v| takes(v))
                    .map(|_| self.missing_hint(&[st], |how| self.unwrapped(how, a, st, true))),
                (t, Ty::Str) if t.is_int() => Some(format!("use {text}.parse_int()")),
                (t, Ty::Str) if t.is_float() => Some(format!("use {text}.parse_f64()")),
                (Ty::Str, Ty::List(i)) if self.lists[i as usize] == Ty::Rune => {
                    let (rs, r) = (self.operand_text(a), self.free_name("r"));
                    let join = format!("{rs}.map(rune {r}: str({r})).join(\"\")");
                    Some(if self.in_text {
                        let name = self.free_name("text");
                        format!("store it in a variable first: str {name} = {join}, then \"{{{name}}}\"")
                    } else {
                        join
                    })
                }
                (Ty::Str, _) if !interpolatable(text) => {
                    let name = self.free_name("name");
                    Some(format!("store it in a variable first, then \"{{{name}}}\""))
                }
                (Ty::Str, _) => Some(format!("build text with interpolation: \"{{{text}}}\"")),
                (Ty::Bool, _) => Some(format!("compare explicitly: {text} != 0")),
                (_, Ty::Bool) => Some(format!("use if {text} {{ 1 }} else {{ 0 }}")),
                _ => None,
            };
            let msg = format!("cannot convert {} to {tname}", self.tn(st));
            self.err("R31.convert", e.pos, msg, hint);
            return (Ty::Err, Val::Runtime);
        }
        // known at compile time: the conversion is done here, a failure is R14
        let round = "round explicitly first with round(), trunc(), floor() or ceil()";
        let abort = |c: &mut Self, id: &'static str, msg: String, hint: Option<&str>| {
            c.err(id, e.pos, msg, hint.map(String::from));
            (Ty::Err, Val::Runtime)
        };
        match (target, sv) {
            (t, Val::Int(n)) if t.is_int() => {
                let (lo, hi) = t.range().unwrap_or((0, 0));
                if n < lo || n > hi {
                    return abort(
                        self,
                        "R14.conv_range",
                        format!("{n} does not fit in {tname}"),
                        None,
                    );
                }
                (t, Val::Int(n))
            }
            (t, Val::Float(f)) if t.is_int() => {
                let (lo, hi) = t.range().unwrap_or((0, 0));
                let x = Self::f64_text(f);
                if !f.is_finite() || f.fract() != 0.0 {
                    return abort(
                        self,
                        "R14.conv_inexact",
                        format!("{x} is not an exact {tname}"),
                        Some(round),
                    );
                }
                if f.abs() >= 1.0e38 || (f as i128) < lo || (f as i128) > hi {
                    return abort(
                        self,
                        "R14.conv_range",
                        format!("{x} does not fit in {tname}"),
                        Some(round),
                    );
                }
                (t, Val::Int(f as i128))
            }
            (Ty::Num(Num::F64), Val::Int(n)) => {
                if (n as f64) as i128 != n {
                    return abort(
                        self,
                        "R14.conv_inexact",
                        format!("{n} is not an exact f64"),
                        None,
                    );
                }
                (target, Val::Float(n as f64))
            }
            (Ty::Rune, Val::Int(n)) => {
                if !(0..=0x10FFFF).contains(&n) || (0xD800..=0xDFFF).contains(&n) {
                    return abort(
                        self,
                        "R14.conv_rune",
                        format!("{n} is not a valid rune"),
                        None,
                    );
                }
                (target, Val::Int(n))
            }
            (t, v) => (t, if v == Val::Runtime { v } else { Val::Known }),
        }
    }

    // ---- builtin methods (§4) ----

    pub(super) fn method_names(&self, bt: Ty) -> &'static [&'static str] {
        match bt {
            Ty::Str => STR_METHODS,
            Ty::Rune => RUNE_METHODS,
            Ty::Num(Num::F64) => F64_METHODS,
            t if t.is_int() => INT_METHODS,
            Ty::List(_) => LIST_METHODS,
            Ty::Map(_) => MAP_METHODS,
            Ty::Named(id) if self.is_standard(id) => IO_ERR_METHODS,
            _ => &[],
        }
    }

    fn builtin_sig(&mut self, bt: Ty, m: &str) -> Option<Sig> {
        let (int, boolean, st) = (Ty::Int, Ty::Bool, Ty::Str);
        match bt {
            Ty::Str => Some(match m {
                "len" => sig(&[], int, false),
                "is_empty" => sig(&[], boolean, false),
                "runes" => sig(&[], self.list(Ty::Rune), false),
                "split" => sig(&[st], self.list(st), false),
                "split_once" => {
                    let parts = self.list(st);
                    sig(&[st], self.opt(parts), false)
                }
                "lines" => sig(&[], self.list(st), false),
                "trim" | "trim_start" | "trim_end" | "lower" | "upper" => sig(&[], st, false),
                "contains" | "starts_with" | "ends_with" => sig(&[st], boolean, false),
                "find" => sig(&[st], self.opt(int), false),
                "replace" => sig(&[st, st], st, false),
                "repeat" | "pad_left" | "pad_right" => sig(&[int], st, false),
                "slice" => sig(&[int, int], st, false),
                "parse_int" => sig(&[], self.opt(int), false),
                "parse_f64" => sig(&[], self.opt(Ty::Num(Num::F64)), false),
                _ => return None,
            }),
            Ty::Rune => Some(match m {
                "is_digit" | "is_letter" | "is_space" => sig(&[], boolean, false),
                "to_digit" => sig(&[], self.opt(int), false),
                _ => return None,
            }),
            Ty::Num(Num::F64) => Some(match m {
                "min" | "max" | "atan2" | "pow" => sig(&[bt], bt, false),
                "fixed" => sig(&[int], st, false),
                m if F64_METHODS.contains(&m) => sig(&[], bt, false),
                _ => return None,
            }),
            t if t.is_int() => {
                if let Some(target) = m.strip_prefix("to_") {
                    let to = if target == "int" {
                        Ty::Int
                    } else {
                        Ty::Num(Num::from_name(target).filter(|n| *n != Num::F64)?)
                    };
                    return Some(sig(&[], self.opt(to), false));
                }
                Some(match m {
                    "abs" if t.signed() => sig(&[], bt, false),
                    "min" | "max" => sig(&[bt], bt, false),
                    "pad" => sig(&[int, Ty::Rune], st, false),
                    _ => return None,
                })
            }
            Ty::List(i) => {
                let el = self.lists[i as usize];
                Some(match m {
                    "len" => sig(&[], int, false),
                    "is_empty" => sig(&[], boolean, false),
                    "push" => sig(&[el], Ty::Void, true),
                    "pop" => sig(&[], self.opt(el), true),
                    "insert" => sig(&[int, el], Ty::Void, true),
                    "remove" => sig(&[int], el, true),
                    "first" | "last" => sig(&[], self.opt(el), false),
                    "contains" => sig(&[el], boolean, false),
                    "index_of" => sig(&[el], self.opt(int), false),
                    "count" => sig(&[el], int, false),
                    "sort" | "reverse" => sig(&[], Ty::Void, true),
                    "swap" => sig(&[int, int], Ty::Void, true),
                    "slice" => sig(&[int, int], self.list(el), false),
                    "join" if el == st => sig(&[st], st, false),
                    "filter" | "any" | "all" => {
                        let f = self.func_ty(boolean, vec![(el, false)]);
                        let r = if m == "filter" {
                            self.list(el)
                        } else {
                            boolean
                        };
                        sig(&[f], r, false)
                    }
                    "sort_by" => {
                        let f = self.func_ty(boolean, vec![(el, false), (el, false)]);
                        sig(&[f], Ty::Void, true)
                    }
                    // the result type comes from the literal: see `builtin_method`
                    "map" => sig(&[], Ty::Err, false),
                    _ => return None,
                })
            }
            Ty::Map(i) => {
                let (k, v) = self.maps[i as usize];
                Some(match m {
                    "len" => sig(&[], int, false),
                    "has" => sig(&[k], boolean, false),
                    "remove" => sig(&[k], boolean, true),
                    "add" => sig(&[k, v], Ty::Void, true),
                    "keys" => sig(&[], self.list(k), false),
                    "values" => sig(&[], self.list(v), false),
                    _ => return None,
                })
            }
            Ty::Named(id) if self.is_standard(id) && m == "text" => Some(sig(&[], st, false)),
            _ => None,
        }
    }

    /// A method of a builtin type (§4).
    pub(super) fn builtin_method(
        &mut self,
        e: &'a Expr,
        base: &'a Expr,
        bt: Ty,
        (m, args): (&'a str, &'a [Expr]),
        place: Ty,
    ) -> (Ty, Val) {
        self.uses_2c = true;
        let Some(mut s) = self.builtin_sig(bt, m) else {
            if self.append_to_list(bt, base, (m, e.pos), args) {
                return (Ty::Err, Val::Runtime);
            }
            for a in args {
                self.rvalue(a);
            }
            let names = self.method_names(bt);
            let msg = format!("`{}` has no method `{m}`", self.tn(bt));
            let near = || match (bt, m) {
                (Ty::Num(Num::F64), "log") => Some("did you mean ln, log2 or log10?".into()),
                _ => closest(m, names.iter().copied()).map(|c| format!("did you mean {c}?")),
            };
            let hint = self.access_hint(bt, base, m, args).or_else(near);
            self.err("R4.no_method", e.pos, msg, hint);
            return (Ty::Err, Val::Runtime);
        };
        if self.literal_without_types(bt, m, &s.params, args) {
            return (Ty::Err, Val::Runtime);
        }
        if let (Ty::List(i), "map") = (bt, m) {
            // no generics: the result type is the return type of the literal (§4.7)
            let el = self.lists[i as usize];
            if let [a] = args {
                if matches!(&a.kind, ExprKind::FuncLit(l) if l.ret.is_none()) {
                    return (self.map_short_lit(e, el, a, place), Val::Runtime);
                }
            }
            let r = if args.len() == 1 {
                self.literal_ret(&args[0])
            } else {
                None
            };
            // neither a literal (also not one of the removed block form) nor the name of a function
            let value = (args.first())
                .filter(|a| args.len() == 1 && !matches!(a.kind, ExprKind::FuncLit(_)));
            if let (None, Some(a)) = (r, value) {
                self.last_callee = None;
                let ret = self.map_value(e, el, a);
                self.last_effect = Some(false);
                return (ret, Val::Runtime);
            }
            let f = match r {
                Some(r) => self.func_ty(r, vec![(el, false)]),
                // no literal yet: the parameter is a function, a block after the call stands for it
                None if args.is_empty() && self.block_slot.is_some() => {
                    self.func_ty(Ty::Void, vec![(el, false)])
                }
                None => Ty::Err,
            };
            s.params = vec![f];
            let at = base.end + self.src[self.off(base.end)..].find(m).unwrap_or(0) as u32;
            let pos = self.pos_at(at);
            self.name_pos.insert((e.pos.offset, e.end), pos);
            s.ret = match r {
                Some(r) if r != Ty::Void && r != Ty::Err => self.list(r),
                _ => Ty::Err,
            };
            if r == Some(Ty::Void) && f != Ty::Err {
                self.map_needs_value(f, &args[0]);
            }
        }
        let mut changeable = false;
        if s.changes {
            let tname = format!("{}.{m}", self.tn(bt));
            if self.map_entry(base) {
                self.map_place_error(base);
            } else {
                match self.root_of(base) {
                    Some((root, false)) if is_place(base) => {
                        self.call_changes
                            .entry((e.pos.offset, e.end))
                            .or_default()
                            .push((root, e.pos));
                        // the result alone is wanted: say how to get it without the change
                        let text = self.text(base);
                        let hint = match m {
                            "pop" => Some(format!(
                                "use {text}.last() if the list is not needed afterwards"
                            )),
                            "remove" if args.len() == 1 => Some(format!(
                                "use {text}[{}] if the list is not needed afterwards",
                                self.text(&args[0])
                            )),
                            _ => None,
                        };
                        if let Some(h) = hint {
                            self.lost_hints.insert(e.pos.offset, h);
                        }
                        self.changed(base);
                        changeable = true;
                    }
                    Some((root, true)) if is_place(base) => {
                        let msg = format!("cannot change const `{root}`");
                        let hint = format!("`{tname}` changes self");
                        self.err("R4.change_const", base.pos, msg, Some(hint));
                    }
                    _ => {
                        let msg = format!("`{tname}` changes self and needs a variable");
                        let hint = "store the value in a variable first".to_string();
                        self.err("R7.changes_self_needs_var", e.pos, msg, Some(hint));
                    }
                }
            }
        }
        if m == "slice" && args.len() == 1 {
            s.params.truncate(1);
        }
        if args.len() != s.params.len()
            && !self.block_fills(args.len(), s.params.len(), s.params.last().copied())
        {
            for a in args {
                self.rvalue(a);
            }
            let takes = match s.params.len() {
                _ if m == "slice" => "1 or 2 arguments".to_string(),
                1 => "1 argument".to_string(),
                n => format!("{n} arguments"),
            };
            let msg = format!("`{m}` takes {takes}, found {}", args.len());
            self.err("R8.arg_count", e.pos, msg, None);
            return (Ty::Err, Val::Runtime);
        }
        for (a, p) in args.iter().zip(&s.params) {
            if matches!(p, Ty::Func(_)) {
                self.arg_value(e, *p, a);
            } else if let (Ty::Int, Val::Int(n)) = self.at_place(*p, a, None) {
                if m == "fixed" && !(0..=20).contains(&n) {
                    let bound = if n < 0 { "at least 0" } else { "at most 20" };
                    let msg = format!("fixed: {n} digits, {bound}");
                    self.err("R14.fixed_digits", a.pos, msg, None);
                }
            }
        }
        self.preset_ret = None;
        if let ("slice", [from, to]) = (m, args) {
            self.slice_to_end(base, from, to);
        }
        if let (Ty::Map(i), "add") = (bt, m) {
            let v = self.maps[i as usize].1;
            if !v.is_number() && v != Ty::Err {
                let msg = format!("`add` needs number values, found {}", self.tn(v));
                let hint = match args {
                    [k, x] => format!(
                        "use {}[{}] = {}",
                        self.text(base),
                        self.text(k),
                        self.text(x)
                    ),
                    _ => String::new(),
                };
                self.err("R8.add_needs_number", e.pos, msg, Some(hint));
            }
        }
        if m == "sort" {
            let el = match bt {
                Ty::List(i) => self.lists[i as usize],
                _ => Ty::Err,
            };
            if !self.is_ordered(el) {
                let pos = self
                    .pos_at(base.end + self.src[self.off(base.end)..].find(m).unwrap_or(0) as u32);
                if self.unordered_param(el) {
                    self.ordered_needed(el, "sort", pos);
                    return (Ty::Void, Val::Runtime);
                }
                let msg = format!(
                    "`sort` needs an ordered element type, found {}",
                    self.tn(el)
                );
                let hint = "only numbers, rune and str can be sorted".to_string();
                self.err("R28.sort_unordered", pos, msg, Some(hint));
            }
        }
        self.last_callee = None;
        self.last_effect = Some(changeable);
        (s.ret, Val::Runtime)
    }

    /// The return type of the function value `a` passed to `map`, before it is checked: that of
    /// a literal, a named function, a function parameter or a variant constructor.
    fn literal_ret(&mut self, a: &'a Expr) -> Option<Ty> {
        match &a.kind {
            ExprKind::FuncLit(l) if self.is_literal(a) => {
                let r = self.ty(l.ret.as_ref()?, true);
                self.preset_ret = Some(r);
                self.untold_literals.insert(a.pos.offset);
                Some(r)
            }
            ExprKind::Ident(n) => match self.local(n).map(|l| l.ty) {
                Some(Ty::Func(i)) => Some(self.ftys[i as usize].0),
                Some(_) => None,
                None => self.funcs.get(n.as_str()).map(|&id| self.fns[id].ret),
            },
            ExprKind::Field(base, _) => self.enum_of(base).map(Ty::Named),
            _ => None,
        }
    }

    /// Line and column of a byte offset (for diagnostics only).
    pub(super) fn pos_at(&self, offset: u32) -> Pos {
        let (line, col) = self.whole.files.line_col(offset % self.stride);
        Pos { line, col, offset }
    }

    // ---- functions of `io` and `os` (§4.6) ----

    pub(super) fn module_call(
        &mut self,
        e: &'a Expr,
        module: &'static str,
        name: &'a str,
        args: &'a [Expr],
    ) -> (Ty, Val) {
        self.uses_2c = true;
        if module == "c" {
            return self.c_conversion(e, name, args);
        }
        let funcs = if module == "io" { IO_FUNCS } else { OS_FUNCS };
        let (int, st) = (Ty::Int, Ty::Str);
        if let Some(id) = self.std_function(module, name) {
            let full = format!("{}.{name}", self.std_name(module));
            return match self.args_of(e, id, &full, args, Vec::new()) {
                true => self.std_effect(e, self.fns[id].ret, id),
                false => (Ty::Err, Val::Runtime),
            };
        }
        let io_err = self.standard_io_err().map_or(Ty::Err, Ty::Named);
        // (parameters, result, effect)
        let spec: Option<(Vec<Ty>, Ty, bool)> = match (module, name) {
            ("io", "lines") => {
                let io = self.std_name("io");
                let hint = format!("for str line in try {io}.lines() {{ … }}");
                let msg = format!(
                    "`{io}.lines()` is used outside the head of a for loop, the only place where it works"
                );
                self.err("R11.io_lines_outside_for", e.pos, msg, Some(hint));
                return (Ty::Err, Val::Runtime);
            }
            ("io", "read_line") => {
                let o = self.opt(st);
                Some((vec![], self.res(o, io_err), true))
            }
            ("io", "read_file") => Some((vec![st], self.res(st, io_err), false)),
            ("io", "eprint" | "write") => None,
            ("os", "args") => Some((vec![], self.list(st), false)),
            ("os", "exit") => Some((vec![int], Ty::Void, true)),
            ("os", "env") => Some((vec![st], self.opt(st), false)),
            ("os", "cache_dir") => Some((vec![st], self.res(st, io_err), true)),
            ("os", "mtime") => return self.mtime_moved(e, args),
            // what the files in `std` are made of; no program can name it
            ("os", "panic") if self.in_library() => Some((vec![st], Ty::Void, true)),
            ("os", "time_now" | "time_ticks" | "random_seed") if self.in_library() => {
                Some((vec![], int, false))
            }
            ("os", "program") if self.in_library() => Some((vec![], st, false)),
            ("os", "time_sleep") if self.in_library() => Some((vec![int], Ty::Void, true)),
            ("os", "file_write") if self.in_library() => {
                Some((vec![st, st, int], self.res(Ty::Void, io_err), true))
            }
            ("os", "file_copy") if self.in_library() => {
                Some((vec![st, st, Ty::Bool], self.res(Ty::Void, io_err), true))
            }
            ("os", "fs_names") if self.in_library() => {
                let names = self.list(st);
                Some((vec![st], self.res(names, io_err), false))
            }
            ("os", "fs_status") if self.in_library() => {
                let numbers = self.list(int);
                Some((vec![st], self.res(numbers, io_err), false))
            }
            ("os", "fs_real_path" | "fs_read_link") if self.in_library() => {
                Some((vec![st], self.res(st, io_err), false))
            }
            ("os", "fs_make_dir" | "fs_remove") if self.in_library() => {
                Some((vec![st], self.res(Ty::Void, io_err), true))
            }
            ("os", "fs_rename") if self.in_library() => {
                Some((vec![st, st], self.res(Ty::Void, io_err), true))
            }
            ("os", "process_run") if self.in_library() => {
                let texts = self.list(st);
                Some((vec![texts, st, int], self.res(texts, io_err), true))
            }
            ("os", "net_open") if self.in_library() => {
                Some((vec![st, int, int], self.res(int, io_err), true))
            }
            ("os", "net_secure") if self.in_library() => {
                Some((vec![int, st, int], self.res(Ty::Void, io_err), true))
            }
            ("os", "net_read") if self.in_library() => {
                let bytes = self.list(Ty::Num(Num::U8));
                Some((vec![int, int], self.res(bytes, io_err), true))
            }
            ("os", "net_write") if self.in_library() => {
                let bytes = self.list(Ty::Num(Num::U8));
                Some((vec![int, st, int, int], bytes, true))
            }
            ("os", "net_close") if self.in_library() => Some((vec![int], Ty::Void, true)),
            ("os", "net_text") if self.in_library() => {
                let bytes = self.list(Ty::Num(Num::U8));
                Some((vec![bytes], self.res(st, io_err), false))
            }
            _ => {
                for a in args {
                    self.rvalue(a);
                }
                let msg = format!("`{module}` has no function `{name}`");
                let written = crate::std_text::functions(module);
                let names = funcs
                    .iter()
                    .copied()
                    .chain(written.iter().map(String::as_str));
                let hint = closest(name, names).map(|c| format!("did you mean {c}?"));
                self.err("R4.no_function", e.pos, msg, hint);
                return (Ty::Err, Val::Runtime);
            }
        };
        let full = format!("{module}.{name}");
        if matches!(name, "eprint" | "write") {
            if args.len() != 1 {
                let msg = format!("`{full}` takes 1 argument, found {}", args.len());
                self.err("R8.arg_count", e.pos, msg, None);
                return (Ty::Void, Val::Runtime);
            }
            let (t, _) = self.rvalue(&args[0]);
            if t == Ty::Void {
                let msg = format!("`{}` has no value to print", self.text(&args[0]));
                self.err("R28.no_print_value", args[0].pos, msg, None);
            }
        } else if let Some((params, ret, effect)) = spec {
            if args.len() != params.len() {
                for a in args {
                    self.rvalue(a);
                }
                let n = params.len();
                let plural = if n == 1 { "" } else { "s" };
                let msg = format!("`{full}` takes {n} argument{plural}, found {}", args.len());
                self.err("R8.arg_count", e.pos, msg, None);
                return (Ty::Err, Val::Runtime);
            }
            for (a, p) in args.iter().zip(&params) {
                self.at_place(*p, a, None);
            }
            return self.module_effect(e, ret, effect);
        }
        self.module_effect(e, Ty::Void, true)
    }

    /// `time.sleep(5)` waits 5 nanoseconds.
    pub(super) fn sleep_unit(&mut self, written: &str, args: &'a [Expr]) {
        let [arg] = args else { return };
        let (k, name) = self.declaration(self.cur_mod, written);
        if name == "sleep" && self.whole.files.list[k].std == Some("time") {
            let effect = format!("`{written}` returns at once");
            self.time_unit("R29.sleep_unit", arg, &effect);
        }
    }

    /// `process.run(args, limit: 5)` stops the program after 5 nanoseconds, `http.get(url, limit: 5)`
    /// the request.
    pub(super) fn limit_unit(&mut self, id: usize, value: &'a Expr) {
        let file = &self.whole.files.list[self.module_at(self.fns[id].decl.pos)];
        let effect = match file.std {
            Some("process") => "`limit` stops the program at once",
            Some("http") => "`limit` ends the request at once",
            _ => return,
        };
        self.time_unit("R29.limit_unit", value, effect);
    }

    /// `mode: 644` has the bits of 0o1204. Three or four digits that an octal number may have are
    /// surely meant as one.
    pub(super) fn mode_digits(&mut self, id: usize, value: &'a Expr) {
        let file = &self.whole.files.list[self.module_at(self.fns[id].decl.pos)];
        let literal = without_parens(value);
        let ExprKind::Int(n, None) = literal.kind else {
            return;
        };
        let written = self.text(literal);
        let digits = written.replace('_', "");
        let octal = matches!(digits.len(), 3 | 4) && u64::from_str_radix(&digits, 8).is_ok();
        if file.std != Some("io") || !octal {
            return;
        }
        let msg = format!("`{written}` is a decimal number here, which is the mode 0o{n:o}");
        let (right, end) = (format!("0o{digits}"), literal.end);
        let d = Diag::new("R29.mode_decimal", literal.pos, msg).hint(format!("write {right}"));
        self.diags.push(d.fix(literal.pos.offset, end, right));
    }

    /// A number without a unit under a millisecond is surely not meant in nanoseconds.
    fn time_unit(&mut self, id: &'static str, value: &'a Expr, effect: &str) {
        let literal = without_parens(value);
        let ExprKind::Int(n @ 1..=999_999, None) = literal.kind else {
            return;
        };
        let written = self.text(literal);
        let plural = if n == 1 { "" } else { "s" };
        let msg = format!("`{written}` is {n} nanosecond{plural} here, so {effect}");
        // a unit stands only behind a decimal number
        let digits = match crate::lexer::is_decimal(written) {
            true => written.to_string(),
            false => n.to_string(),
        };
        let hint = format!("write {digits}s for seconds or {digits}ms for milliseconds");
        self.err(id, literal.pos, msg, Some(hint));
    }

    /// Is this file one of the standard library?
    fn in_library(&self) -> bool {
        self.whole.files.list[self.cur_mod].std.is_some()
    }

    /// `os.mtime(p)`, which `fs.info(p)` replaced. No fix: that follows no links.
    fn mtime_moved(&mut self, e: &'a Expr, args: &'a [Expr]) -> (Ty, Val) {
        for a in args {
            self.rvalue(a);
        }
        let path = args.first().map_or("path", |a| self.text(a));
        let hint = format!(
            "with `use std.fs`, fs.info({}) gives an fs.Info with the field mtime; it follows no link",
            flat(path)
        );
        let msg = "`os` has no function `mtime`: `fs.info` says when a file was changed";
        self.err("R4.no_function", e.pos, msg, Some(hint));
        (Ty::Err, Val::Runtime)
    }

    /// The function `name` of a standard module, if it is written in difficulty.
    fn std_function(&self, module: &str, name: &str) -> Option<usize> {
        let k = self.whole.files.standard(module)?;
        let public = self.whole.modules[k].public.contains(name);
        self.stored[k].funcs.get(name).copied().filter(|_| public)
    }

    /// As for a function of the program: what it does decides (R13).
    fn std_effect(&mut self, e: &Expr, ret: Ty, id: usize) -> (Ty, Val) {
        if let Some(cur) = self.cur {
            self.facts[cur].calls.push(id);
        }
        self.effect_in_default(e, Some(id));
        self.last_callee = Some(id);
        self.last_effect = None;
        (ret, Val::Runtime)
    }

    fn module_effect(&mut self, e: &Expr, ret: Ty, effect: bool) -> (Ty, Val) {
        if effect {
            if let Some(id) = self.cur {
                self.facts[id].prints = true;
            }
            self.effect_in_default(e, None);
        }
        self.last_callee = None;
        self.last_effect = Some(effect);
        (ret, Val::Runtime)
    }

    // ---- `for` over collections and results (R11) ----

    pub(super) fn for_stmt(&mut self, vars: &'a [Param], iter: &'a Expr, body: &'a Block) {
        self.uses_2c = true;
        let source = self.source(vars, iter);
        let types: Vec<Ty> = vars.iter().map(|v| self.ty(&v.ty, false)).collect();
        self.loop_vars(vars, &types, &source);
        self.scopes.push(Vec::new());
        for (v, t) in vars.iter().zip(types) {
            self.declare(&v.name, v.pos, t, false, Val::Runtime, None);
        }
        self.ctx.push(Ctx::Loop);
        self.block(body);
        self.ctx.pop();
        self.scopes.pop();
    }

    /// What a loop goes over. The type behind `try` decides whether `try` unpacks every element
    /// or once, before the loop, the result that holds the list or map (R11).
    fn source(&mut self, vars: &'a [Param], iter: &'a Expr) -> Source<'a> {
        let (src, tried) = match &iter.kind {
            ExprKind::Try(x, or) => {
                self.note_opened(x, Some(iter));
                (&**x, Some(or.as_ref()))
            }
            _ => (iter, None),
        };
        let from = |items, shown, unpacks| Source {
            items,
            shown,
            unpacks,
        };
        if self.is_lines(src) {
            if let Some(id) = self.cur {
                self.facts[id].prints = true;
            }
            let io_err = self.type_ids.get(IO_ERR).map_or(Ty::Err, |&i| Ty::Named(i));
            let line = self.res(Ty::Str, io_err);
            return match tried {
                Some(or) => {
                    let line = self.try_with(iter, line, None, or).0;
                    from(Items::Each(line), src, Unpacks::Each)
                }
                None => from(Items::Each(line), src, Unpacks::Nothing),
            };
        }
        // a list, also `range(…)` (a list of int that the loop never builds), or a map
        let t = self.loop_source(vars, src);
        let Some(or) = tried else {
            let items = self.items(vars, src, t);
            return from(items, src, Unpacks::Nothing);
        };
        if let Some(el) = self.tried_element(t) {
            let el = self.try_with(iter, el, None, or).0;
            return from(Items::Each(el), src, Unpacks::Each);
        }
        self.tried_once.insert((iter.pos.offset, iter.end));
        let t = self.typed(iter, |c| c.try_with(iter, t, None, or)).0;
        let items = self.items(vars, iter, t);
        from(items, iter, Unpacks::Once)
    }

    fn is_lines(&self, src: &Expr) -> bool {
        matches!(&src.kind, ExprKind::Call(f, args)
            if args.is_empty() && matches!(&f.kind, ExprKind::Field(b, n)
                if n == "lines" && self.module_name(b) == Some("io")))
    }

    /// The type of the elements that `try` unpacks one by one: `T|E` or `?T` in a list.
    fn tried_element(&self, t: Ty) -> Option<Ty> {
        let Ty::List(i) = t else { return None };
        let el = self.lists[i as usize];
        self.inner(el).is_some().then_some(el)
    }

    /// What one step takes from `src` of type `t`.
    fn items(&mut self, vars: &[Param], src: &Expr, t: Ty) -> Items {
        match t {
            Ty::List(i) => return Items::Each(self.lists[i as usize]),
            Ty::Map(i) => {
                let (key, value) = self.maps[i as usize];
                return Items::Entries(key, value);
            }
            Ty::Err => return Items::Unknown,
            _ => {}
        }
        let hint = match t {
            Ty::Int => Some("for int i in range(n)".to_string()),
            Ty::Str => Some("for rune r in s.runes()".to_string()),
            _ => self.unpack_hint(vars, src, t),
        };
        let msg = format!("cannot loop over {}", self.tn(t));
        self.err("R11.not_iterable", src.pos, msg, hint);
        Items::Unknown
    }

    /// The loop over the list or map in the result or optional `src` of type `t`.
    fn unpack_hint(&self, vars: &[Param], src: &Expr, t: Ty) -> Option<String> {
        let x = self.operand_text(src);
        let (items, empty) = match self.inner(t)? {
            Ty::List(i) => (Items::Each(self.lists[i as usize]), format!("{x} ?? []")),
            Ty::Map(i) => {
                let (key, value) = self.maps[i as usize];
                (Items::Entries(key, value), format!("({x} ?? {{}})"))
            }
            _ => return None,
        };
        let source = match self.try_fit(t) {
            missing::Try::Plain => format!("try {x}"),
            missing::Try::Or => format!("try {x} or …"),
            missing::Try::Invalid => empty,
        };
        self.loop_head(vars, &items, &source)
    }

    /// The head of a loop with the names of `vars` and the types of `items`.
    fn loop_head(&self, vars: &[Param], items: &Items, source: &str) -> Option<String> {
        let last = &vars.last()?.name;
        let first = &vars[0].name;
        let vars = match *items {
            Items::Each(el) if vars.len() == 1 => format!("{} {last}", self.code_ty(el)),
            Items::Each(el) => format!("int {first}, {} {last}", self.code_ty(el)),
            Items::Entries(key, value) => {
                let v = match vars.len() {
                    1 if first == "v" => "value",
                    1 => "v",
                    _ => last,
                };
                format!("{} {first}, {} {v}", self.code_ty(key), self.code_ty(value))
            }
            Items::Unknown => return None,
        };
        Some(format!("for {vars} in {source}"))
    }

    /// The loop variables of declared `types` against what the source gives.
    fn loop_vars(&mut self, vars: &[Param], types: &[Ty], source: &Source) {
        let want = match source.items {
            Items::Unknown => return,
            Items::Each(el) if vars.len() == 1 => vec![el],
            Items::Each(el) => vec![Ty::Int, el],
            Items::Entries(..) if vars.len() == 1 => {
                let text = self.text(source.shown);
                let hint = self.loop_head(vars, &source.items, text);
                let msg = format!(
                    "`{}` is a map, but this loop has only one variable for key and value",
                    flat(text)
                );
                self.err("R11.map_loop_vars", source.shown.pos, msg, hint);
                return;
            }
            Items::Entries(key, value) => vec![key, value],
        };
        for ((v, have), want) in vars.iter().zip(types).zip(want) {
            if *have == want || *have == Ty::Err || want == Ty::Err {
                continue;
            }
            let msg = format!("expected {}, found {}", self.tn(*have), self.tn(want));
            let hint = match source.items {
                Items::Each(_) if self.inner(want) == Some(*have) => {
                    self.unpack_each_hint(vars, *have, want, source)
                }
                _ => None,
            };
            self.err("R8.type_mismatch", v.pos, msg, hint);
        }
    }

    /// The loop that unpacks every element of type `element` to the `value` in it: its head does
    /// it if the function can hand on what is missing, else its body.
    fn unpack_each_hint(
        &self,
        vars: &[Param],
        value: Ty,
        element: Ty,
        source: &Source,
    ) -> Option<String> {
        if matches!(source.unpacks, Unpacks::Each) {
            return None;
        }
        let xs = self.operand_text(source.shown);
        let tried = match self.try_fit(element) {
            missing::Try::Plain => format!("try {xs}"),
            missing::Try::Or => format!("try {xs} or …"),
            missing::Try::Invalid => {
                let name = &vars.last()?.name;
                let from = self.text(source.shown);
                let head = self.loop_head(vars, &Items::Each(element), from)?;
                return Some(format!(
                    "{head}, and in its body {name} ?? … or switch {name}"
                ));
            }
        };
        self.loop_head(vars, &Items::Each(value), &tried)
    }
}

/// What one step of a loop takes from its source.
enum Items {
    /// An element, with its index if there are two variables.
    Each(Ty),
    /// A key and its value.
    Entries(Ty, Ty),
    /// The source has an error of its own.
    Unknown,
}

/// What the `try` in front of a source unpacks.
#[derive(Clone, Copy)]
enum Unpacks {
    Nothing,
    Each,
    Once,
}

struct Source<'a> {
    items: Items,
    /// The expression whose elements or entries the loop takes.
    shown: &'a Expr,
    unpacks: Unpacks,
}

/// Does `T(x)` exist for a target and a source type (R31)?
pub(super) fn convertible(target: Ty, s: Ty) -> bool {
    match target {
        t if t.is_int() => s.is_int() || s.is_float() || s == Ty::Rune,
        t if t.is_float() => s.is_int(),
        Ty::Rune => s.is_int(),
        Ty::Str => s == Ty::Rune,
        _ => false,
    }
}

impl Num {
    pub fn from_name(n: &str) -> Option<Num> {
        Num::ALL.into_iter().find(|x| x.key() == n)
    }

    /// How types are written in the syntax tree and in keys.
    pub(crate) fn key(self) -> String {
        match self.in_c() {
            Some(name) => format!("{C_KEY}{name}"),
            None => self.name().into(),
        }
    }
}

impl<'a> Checker<'a> {
    /// Notes `xs.slice(a, xs.len())`, unless `a` changes something: the length is read after it.
    fn slice_to_end(&mut self, base: &Expr, from: &Expr, to: &Expr) {
        let ExprKind::Call(f, none) = &to.kind else {
            return;
        };
        let ExprKind::Field(measured, len) = &f.kind else {
            return;
        };
        let same = len == "len" && none.is_empty() && is_name(base) && path(base) == path(measured);
        let in_from = |at: u32| (from.pos.offset..from.end).contains(&at);
        let changes = self.call_changes.keys().any(|(at, _)| in_from(*at));
        if !same || changes {
            return;
        }
        let end = self.text(to);
        let msg = format!("`{end}` is the end, where `slice` goes by itself");
        let hint = format!("write {}.slice({})", self.text(base), flat(self.text(from)));
        let note = Diag::new("H2.slice_to_end", to.pos, msg).hint(hint);
        self.hints.push(note.fix(from.end, to.end, ""));
    }

    /// Does the builtin method `m` of `bt` change `self`?
    pub(super) fn builtin_changes(&mut self, bt: Ty, m: &str) -> bool {
        self.builtin_sig(bt, m).is_some_and(|s| s.changes)
    }
}

/// A variable or a field of one, without an index.
fn is_name(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Ident(_) | ExprKind::SelfRef => true,
        ExprKind::Field(b, _) => is_name(b),
        _ => false,
    }
}

/// Is `c.<name>` a type of `std.c`?
pub(crate) fn is_c_number(name: &str) -> bool {
    Num::ALL.iter().any(|n| n.in_c() == Some(name))
}

/// Drops the `[…]` at the start of `s`.
fn skip_arguments(s: &mut &str) {
    let mut depth = 0;
    let end = s.find(|c| {
        depth += i32::from(c == '[') - i32::from(c == ']');
        depth == 0
    });
    *s = end.map_or("", |end| &s[end + 1..]);
}
