//! Types of the C program: definitions, descriptors for the runtime (`dif_ty`), ownership
//! operations (copy, release) and the helpers of struct, enum, `?T` and `T|E` values
//! (equality, text form, hash). The runtime owns everything that is generic.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write;

use super::builtins::c_number;
use super::{names, parts, Emitter};
use crate::checker::{Num, Ty, TypeBody};
use crate::files::{IO_ERR, IO_ERR_KEY};

/// A C identifier from a type name (`io.Err` is `io_Err`).
pub(super) fn cid(name: &str) -> String {
    name.replace('.', "_")
}

/// A name for use in C: every letter and digit stays, the rest is `_`.
pub(super) fn sanitize(name: &str) -> String {
    // the key of the standard type reads in C like its name
    let name = name.replace(IO_ERR_KEY, IO_ERR);
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

/// Name and fields of an enum variant.
type Variant = (String, Vec<(Ty, String)>);

/// C code of a type that is written only if something refers to it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum Helper {
    Eq(Ty),
    Put(Ty),
    Print(Ty),
    /// The `dif_ty`, with the functions only it points to (`dg_…`).
    Descriptor(Ty),
    /// `dif_ioerr_val`: the `io.Err` of the runtime's error record.
    IoErr,
    /// `dif_ioerr_text`: `io.Err.text()`.
    IoErrText,
}

impl<'a> Emitter<'a> {
    // ---- names ----

    /// The name part of the C names of a declared type.
    pub(super) fn tcid(&self, id: u32) -> String {
        self.sfx(Ty::Named(id))
    }

    /// `tcid` of the type called `name` in file `k`.
    pub(super) fn type_cid(&self, name: &str, k: usize) -> String {
        match self.type_id(name, k) {
            Some(id) => self.tcid(id as u32),
            None => cid(name),
        }
    }

    pub(super) fn c_ty(&self, t: Ty) -> String {
        match t {
            Ty::Int | Ty::IntLit => "int64_t".into(),
            Ty::Bool => "bool".into(),
            Ty::Str => "dif_str".into(),
            Ty::Rune => "uint32_t".into(),
            Ty::Num(n) => c_number(n).into(),
            Ty::FloatLit => "double".into(),
            Ty::List(_) => "dif_list *".into(),
            Ty::Map(_) => "dif_map *".into(),
            Ty::Named(id) => format!("d_{}", self.tcid(id)),
            Ty::Opt(_) | Ty::Res(_) => format!("dif{}", self.sfx(t)),
            Ty::Func(_) => format!("dfn{}", self.sfx(t)),
            Ty::Void | Ty::Err => "void".into(),
        }
    }

    /// Name part of the helpers (`dif_eq_…`, `dif_put_…`, `dif_print_…`) of a type.
    pub(super) fn sfx(&self, t: Ty) -> String {
        self.type_names.get(&t).cloned().unwrap_or_default()
    }

    /// The C name of a helper, for a reference to it: whoever writes the name needs the helper.
    pub(super) fn helper(&self, h: Helper) -> String {
        self.uses.borrow_mut().insert(h);
        self.helper_name(h)
    }

    fn helper_name(&self, h: Helper) -> String {
        match h {
            Helper::Eq(t) => format!("dif_eq_{}", self.sfx(t)),
            Helper::Put(t) => format!("dif_put_{}", self.sfx(t)),
            Helper::Print(t) => format!("dif_print_{}", self.sfx(t)),
            Helper::Descriptor(t) => format!("dty_{}", self.sfx(t)),
            Helper::IoErr => "dif_ioerr_val".into(),
            Helper::IoErrText => "dif_ioerr_text".into(),
        }
    }

    /// The type that the helper is for.
    fn helper_type(&self, h: Helper) -> String {
        match h {
            Helper::Eq(t) | Helper::Put(t) | Helper::Print(t) | Helper::Descriptor(t) => {
                self.sfx(t)
            }
            Helper::IoErr | Helper::IoErrText => IO_ERR.into(),
        }
    }

    /// The descriptor (`dif_ty`) of a type.
    pub(super) fn dty(&self, t: Ty) -> String {
        match t {
            Ty::Int | Ty::IntLit => "dif_ty_int".into(),
            Ty::Bool => "dif_ty_bool".into(),
            Ty::Str => "dif_ty_str".into(),
            Ty::Rune => "dif_ty_rune".into(),
            Ty::Num(n) => format!("dif_ty_{}", n.c_part()),
            Ty::FloatLit => "dif_ty_f64".into(),
            t => self.helper(Helper::Descriptor(t)),
        }
    }

    pub(super) fn io_err(&self) -> Ty {
        let id = self.info.types.iter().position(|t| t.name == IO_ERR);
        id.map_or(Ty::Err, |i| Ty::Named(i as u32))
    }

    pub(super) fn elem_of(&self, t: Ty) -> Ty {
        match t {
            Ty::List(i) => self.info.lists[i as usize],
            _ => Ty::Err,
        }
    }

    /// Does the type have helpers generated for it (struct, enum, `?T`, `T|E`)?
    pub(super) fn composite(t: Ty) -> bool {
        matches!(t, Ty::Named(_) | Ty::Opt(_) | Ty::Res(_) | Ty::Func(_))
    }

    /// Does a value of the type hold counted memory (text, list, map)?
    pub(super) fn managed(&self, t: Ty) -> bool {
        match t {
            Ty::Str | Ty::List(_) | Ty::Map(_) | Ty::Func(_) => true,
            Ty::Opt(i) => self.managed(self.info.opts[i as usize]),
            Ty::Res(i) => {
                let (v, e) = self.info.ress[i as usize];
                self.managed(v) || self.managed(e)
            }
            Ty::Named(id) => match &self.info.types[id as usize].body {
                TypeBody::Struct(fs) => fs.iter().any(|f| self.managed(f.1)),
                TypeBody::Enum(vs) => vs
                    .iter()
                    .any(|v| v.1.iter().any(|f| self.boxed(id, f.0) || self.managed(f.0))),
            },
            _ => false,
        }
    }

    /// Does a value of type `t` hold the enum `target` by value (struct field, array,
    /// `?T`, `T|E`, or the payload of another enum)?
    fn holds(&self, t: Ty, target: u32, seen: &mut HashSet<u32>) -> bool {
        match t {
            Ty::Named(id) if id == target => true,
            Ty::Named(id) => {
                seen.insert(id)
                    && match &self.info.types[id as usize].body {
                        TypeBody::Struct(fs) => fs.iter().any(|f| self.holds(f.1, target, seen)),
                        TypeBody::Enum(vs) => vs
                            .iter()
                            .any(|v| v.1.iter().any(|f| self.holds(f.0, target, seen))),
                    }
            }
            Ty::Opt(i) => self.holds(self.info.opts[i as usize], target, seen),
            Ty::Res(i) => {
                let (v, e) = self.info.ress[i as usize];
                self.holds(v, target, seen) || self.holds(e, target, seen)
            }
            _ => false,
        }
    }

    /// Is a payload field of type `t` in enum `eid` kept in a counted block (R5)? It is
    /// when the field leads back to the enum; then the field is a `T *` into the block.
    pub(super) fn boxed(&self, eid: u32, t: Ty) -> bool {
        self.holds(t, eid, &mut HashSet::new())
    }

    /// The C lvalue of payload field `j` of variant `k`: `path` is `<value>.u.v<k>.f<j>`.
    pub(super) fn fld(&self, eid: u32, k: usize, j: usize, path: String) -> String {
        match &self.info.types[eid as usize].body {
            TypeBody::Enum(vs) if self.boxed(eid, vs[k].1[j].0) => format!("(*{path})"),
            _ => path,
        }
    }

    // ---- ownership ----

    /// A second owner of the value `v` (borrowed or owned): a counted copy.
    pub(super) fn copy(&self, t: Ty, v: &str) -> String {
        match t {
            Ty::Str => format!("dif_str_inc({v})"),
            Ty::List(_) => format!("dif_list_inc((dif_list *)({v}))"),
            Ty::Map(_) => format!("dif_map_inc((dif_map *)({v}))"),
            Ty::Func(_) => format!(
                "({{ {} c_ = ({v}); (void)dif_env_inc(c_.env); c_; }})",
                self.c_ty(t)
            ),
            t if self.managed(t) => format!(
                "({{ {} c_ = ({v}); dif_inc(&{}, &c_); c_; }})",
                self.c_ty(t),
                self.dty(t)
            ),
            _ => v.to_string(),
        }
    }

    /// An expression that releases the value in the place `p` (an lvalue).
    pub(super) fn drop_e(&self, t: Ty, p: &str) -> String {
        match t {
            Ty::Str => format!("dif_str_dec({p})"),
            Ty::List(i) => format!(
                "dif_list_dec(&{}, {p})",
                self.dty(self.info.lists[i as usize])
            ),
            Ty::Map(i) => {
                let (k, v) = self.info.maps[i as usize];
                format!("dif_map_dec(&{}, &{}, {p})", self.dty(k), self.dty(v))
            }
            Ty::Func(_) => format!("dif_env_dec(({p}).env)"),
            t => format!("dif_dec(&{}, &({p}))", self.dty(t)),
        }
    }

    /// The value of a released place: nothing owned, safe to release again.
    pub(super) fn zero(&self, t: Ty) -> String {
        match t {
            Ty::Str => "DIF_EMPTY".into(),
            Ty::List(_) | Ty::Map(_) => "NULL".into(),
            t => format!("(({}){{0}})", self.c_ty(t)),
        }
    }

    /// Statements: release the place `p` and leave it empty.
    pub(super) fn rel(&self, t: Ty, p: &str) -> String {
        format!("{}; {p} = {};", self.drop_e(t, p), self.zero(t))
    }

    /// An expression that takes the value out of the temporary `t` and leaves it empty.
    pub(super) fn take_temp(name: &str) -> String {
        format!("DIF_MOVE({name})")
    }

    // ---- definitions ----

    /// The names of all types with a definition: a block pointer needs no more of its type.
    pub(super) fn type_names(&self) -> Vec<String> {
        let defined = |t: &Ty| matches!(t, Ty::Named(_) | Ty::Opt(_) | Ty::Res(_));
        let types = self.universe().into_iter().filter(defined);
        types.map(|t| self.c_ty(t)).collect()
    }

    /// Name and definition of every type of the module, after the types it contains (a value has
    /// a fixed size, R5).
    pub(super) fn type_defs(&self) -> Vec<(String, String)> {
        let types = self.universe().into_iter();
        types.filter_map(|t| self.type_def(t)).collect()
    }

    /// All types that can have a definition, each after those it contains. Only the types
    /// themselves decide the order: the checker numbers them as the program mentions them.
    pub(super) fn universe(&self) -> Vec<Ty> {
        let shown = names::all_types(self.info).filter(|t| !self.info.hidden.contains(t));
        let mut types: Vec<Ty> = shown.collect();
        let mut levels = HashMap::new();
        types.sort_by_key(|&t| (self.level(t, &mut levels), &self.type_names[&t]));
        types
    }

    /// How many types are inside each other in `t`.
    fn level(&self, t: Ty, known: &mut HashMap<Ty, usize>) -> usize {
        if let Some(&level) = known.get(&t) {
            return level;
        }
        let inner = self.contained(t).into_iter();
        let level = inner.map(|u| self.level(u, known) + 1).max().unwrap_or(0);
        known.insert(t, level);
        level
    }

    /// The types whose definition has to stand before that of `t`.
    fn contained(&self, t: Ty) -> Vec<Ty> {
        let info = self.info;
        match t {
            Ty::Opt(i) => vec![info.opts[i as usize]],
            Ty::Res(i) => vec![info.ress[i as usize].0, info.ress[i as usize].1],
            Ty::Named(i) => match &info.types[i as usize].body {
                TypeBody::Struct(fs) => fs.iter().map(|f| f.1).collect(),
                TypeBody::Enum(vs) => {
                    let fields = vs.iter().flat_map(|v| v.1.iter().map(|f| f.0));
                    fields.filter(|&f| !self.boxed(i, f)).collect()
                }
            },
            Ty::Func(i) => {
                let (ret, params) = &info.ftys[i as usize];
                let types = params.iter().map(|p| p.0).chain([*ret]);
                types.filter(|t| matches!(t, Ty::Func(_))).collect()
            }
            _ => Vec::new(),
        }
    }

    fn type_def(&self, t: Ty) -> Option<(String, String)> {
        let members = |fs: &mut dyn Iterator<Item = (Ty, String)>| -> Vec<String> {
            fs.map(|(t, n)| format!("{} {n};", self.c_ty(t))).collect()
        };
        let body = match t {
            Ty::Opt(i) => {
                let v = self.info.opts[i as usize];
                format!("bool some; {} v;", self.c_ty(v))
            }
            Ty::Res(i) => {
                let (v, e) = self.info.ress[i as usize];
                let value = if v == Ty::Void {
                    String::new()
                } else {
                    format!(" {} v;", self.c_ty(v))
                };
                format!("bool ok;{value} {} e;", self.c_ty(e))
            }
            Ty::Named(i) => {
                let d = &self.info.types[i as usize];
                match &d.body {
                    TypeBody::Struct(fs) => {
                        let mut m = members(&mut fs.iter().map(|f| (f.1, format!("f_{}", f.0))));
                        if m.is_empty() {
                            m.push("char unused;".into());
                        }
                        m.join(" ")
                    }
                    TypeBody::Enum(vs) => {
                        let arms: Vec<String> = vs
                            .iter()
                            .enumerate()
                            .filter(|(_, v)| !v.1.is_empty())
                            .map(|(k, v)| {
                                let m: Vec<String> = (v.1.iter().enumerate())
                                    .map(|(j, f)| {
                                        let star = if self.boxed(i, f.0) { " *" } else { " " };
                                        format!("{}{star}f{j};", self.c_ty(f.0))
                                    })
                                    .collect();
                                format!("struct {{ {} }} v{k};", m.join(" "))
                            })
                            .collect();
                        if arms.is_empty() {
                            "int64_t tag;".into()
                        } else {
                            format!("int64_t tag; union {{ {} }} u;", arms.join(" "))
                        }
                    }
                }
            }
            _ => return None,
        };
        let n = self.c_ty(t);
        let def = format!("struct {n} {{ {body} }};\n");
        Some((n, def))
    }

    /// The helpers in `roots` and all that these refer to in turn.
    pub(super) fn helpers(&self, roots: BTreeSet<Helper>) -> Vec<parts::Helper> {
        let mut todo: Vec<Helper> = roots.into_iter().collect();
        let mut written = BTreeMap::new();
        while let Some(h) = todo.pop() {
            if written.contains_key(&h) {
                continue;
            }
            written.insert(h, self.definition(h));
            todo.extend(self.uses.take());
        }
        let text = |(h, def)| parts::Helper {
            name: self.helper_name(h),
            of: self.helper_type(h),
            header: self.helper_header(h),
            def,
        };
        let mut helpers: Vec<parts::Helper> = written.into_iter().map(text).collect();
        helpers.sort_by(|a, b| a.name.cmp(&b.name));
        helpers
    }

    fn helper_header(&self, h: Helper) -> String {
        let n = self.helper_name(h);
        match h {
            Helper::Eq(t) => {
                let ct = self.c_ty(t);
                format!("static inline bool {n}({ct} a, {ct} b)")
            }
            Helper::Put(t) => format!("static inline void {n}(dif_buf *b, {} v)", self.c_ty(t)),
            Helper::Print(t) => format!("static inline void {n}({} v)", self.c_ty(t)),
            Helper::Descriptor(_) => format!("DIF_CONST dif_ty {n}"),
            Helper::IoErr => format!(
                "static inline {} {n}(dif_ioerr e)",
                self.c_ty(self.io_err())
            ),
            Helper::IoErrText => {
                format!("static inline dif_str {n}({} v)", self.c_ty(self.io_err()))
            }
        }
    }

    fn definition(&self, h: Helper) -> String {
        let head = self.helper_header(h);
        match h {
            Helper::Eq(t) => {
                format!("{head} {{\n    (void)a;\n    (void)b;\n{}}}\n", self.eq_body(t))
            }
            Helper::Put(t) => format!("{head} {{\n    (void)v;\n{}}}\n", self.put_body(t)),
            Helper::Print(t) => format!(
                "{head} {{\n    dif_buf b = dif_buf_new();\n    {}(&b, v);\n    dif_print_buf(&b);\n}}\n",
                self.helper(Helper::Put(t))
            ),
            Helper::Descriptor(Ty::List(i)) => {
                let e = self.dty(self.info.lists[i as usize]);
                format!("{head} = DIF_LIST_TY(&{e});\n")
            }
            Helper::Descriptor(Ty::Map(i)) => {
                let (k, v) = self.info.maps[i as usize];
                format!("{head} = DIF_MAP_TY(&{}, &{});\n", self.dty(k), self.dty(v))
            }
            Helper::Descriptor(t) => self.composite_descriptor(t, &head),
            Helper::IoErr => self.io_err_definition(&head),
            Helper::IoErrText => format!(
                "{head} {{\n    dif_buf b = dif_buf_new();\n    {}\n    return dif_take(&b);\n}}\n",
                self.put_io_sentence("&b", "v")
            ),
        }
    }

    fn io_err_definition(&self, head: &str) -> String {
        let t = self.c_ty(self.io_err());
        format!(
            "{head} {{\n    {t} r = {{0}};\n    r.tag = e.kind;\n    if (e.kind == DIF_IO_OTHER) {{\n        r.u.v3.f0 = e.path;\n        r.u.v3.f1 = e.reason;\n    }} else {{\n        if (e.kind == DIF_IO_NOTFOUND) r.u.v0.f0 = e.path;\n        if (e.kind == DIF_IO_NOPERM) r.u.v1.f0 = e.path;\n        if (e.kind == DIF_IO_INVALID_UTF8) r.u.v2.f0 = e.path;\n        dif_str_dec(e.reason);\n    }}\n    return r;\n}}\n"
        )
    }

    /// A statement appending `v.text()` of the `io.Err` `v` to buffer `b`.
    pub(super) fn put_io_sentence(&self, b: &str, v: &str) -> String {
        let path = |variant: usize| format!("{v}.u.v{variant}.f0");
        let (missing, denied, text, other) = (path(0), path(1), path(2), path(3));
        format!(
            "switch ({v}.tag) {{\n        case DIF_IO_NOTFOUND: dif_put_missing({b}, {missing}); break;\n        case DIF_IO_NOPERM: dif_put_denied({b}, {denied}); break;\n        case DIF_IO_INVALID_UTF8: dif_put_not_utf8({b}, {text}); break;\n        default: dif_put_io_other({b}, {other}, {v}.u.v3.f1);\n        }}"
        )
    }

    /// `a == b` for values of type `t` (borrowed operands, each used once).
    pub(super) fn eq(&self, t: Ty, a: &str, b: &str) -> String {
        match t {
            Ty::Str => format!("dif_eq({a}, {b})"),
            t if Self::composite(t) => format!("{}({a}, {b})", self.helper(Helper::Eq(t))),
            Ty::List(i) => {
                format!(
                    "dif_list_eq(&{}, {a}, {b})",
                    self.dty(self.info.lists[i as usize])
                )
            }
            Ty::Map(i) => {
                let (k, v) = self.info.maps[i as usize];
                format!("dif_map_eq(&{}, &{}, {a}, {b})", self.dty(k), self.dty(v))
            }
            _ => format!("({a} == {b})"),
        }
    }

    /// A statement appending the text of `v` to buffer `b`; a `str` or `rune` inside a
    /// collection, struct or enum is quoted (R28).
    pub(super) fn put(&self, t: Ty, b: &str, v: &str, quoted: bool) -> String {
        match t {
            Ty::Int | Ty::IntLit => format!("dif_put_i64({b}, {v});"),
            Ty::Num(Num::F64) | Ty::FloatLit => format!("dif_put_f64({b}, {v});"),
            Ty::Num(n) if n.signed() => format!("dif_put_i64({b}, (int64_t)({v}));"),
            Ty::Num(_) => format!("dif_put_u64({b}, (uint64_t)({v}));"),
            Ty::Bool => format!("dif_put_bool({b}, {v});"),
            Ty::Rune if quoted => format!("dif_put_rune_quoted({b}, {v});"),
            Ty::Rune => format!("dif_put_rune({b}, {v});"),
            Ty::Str if quoted => format!("dif_put_quoted({b}, {v});"),
            Ty::Str => format!("dif_put_str({b}, {v});"),
            t if Self::composite(t) => format!("{}({b}, {v});", self.helper(Helper::Put(t))),
            Ty::List(i) => {
                format!(
                    "dif_list_put(&{}, {b}, {v});",
                    self.dty(self.info.lists[i as usize])
                )
            }
            Ty::Map(i) => {
                let (k, e) = self.info.maps[i as usize];
                format!("dif_map_put(&{}, &{}, {b}, {v});", self.dty(k), self.dty(e))
            }
            _ => format!("dif_put_c({b}, \"?\");"),
        }
    }

    pub(super) fn lit(b: &str, s: &str) -> String {
        format!(
            "dif_put({b}, {}, {});",
            super::c_string(s.as_bytes()),
            s.len()
        )
    }

    /// Statements that give the counted members of the value at `p` (a `const T *` or
    /// `T *`) one more owner, or release them.
    fn members(&self, t: Ty, p: &str, release: bool) -> String {
        let one = |t: Ty, place: &str| -> String {
            if !self.managed(t) {
                return String::new();
            }
            if release {
                format!("    {};\n", self.drop_e(t, place))
            } else {
                format!("    (void){};\n", self.copy_in_place(t, place))
            }
        };
        let mut c = String::new();
        match t {
            Ty::Opt(i) => {
                let inner = one(self.info.opts[i as usize], &format!("{p}->v"));
                if !inner.is_empty() {
                    let _ = write!(c, "    if ({p}->some) {{\n{inner}    }}\n");
                }
            }
            Ty::Res(i) => {
                let (v, e) = self.info.ress[i as usize];
                let vs = if v == Ty::Void {
                    String::new()
                } else {
                    one(v, &format!("{p}->v"))
                };
                let es = one(e, &format!("{p}->e"));
                if !vs.is_empty() || !es.is_empty() {
                    let _ = write!(c, "    if ({p}->ok) {{\n{vs}    }} else {{\n{es}    }}\n");
                }
            }
            Ty::Func(_) if release => c.push_str(&format!("    dif_env_dec({p}->env);\n")),
            Ty::Func(_) => c.push_str(&format!("    (void)dif_env_inc({p}->env);\n")),
            Ty::Named(id) => match &self.info.types[id as usize].body {
                TypeBody::Struct(fs) => {
                    for (f, ft) in fs {
                        c.push_str(&one(*ft, &format!("{p}->f_{f}")));
                    }
                }
                TypeBody::Enum(vs) => {
                    for (k, v) in vs.iter().enumerate() {
                        let mut body = String::new();
                        for (j, f) in v.1.iter().enumerate() {
                            let place = format!("{p}->u.v{k}.f{j}");
                            if self.boxed(id, f.0) {
                                let _ = if release {
                                    writeln!(body, "    dif_box_dec(&{}, {place});", self.dty(f.0))
                                } else {
                                    writeln!(body, "    dif_box_inc({place});")
                                };
                            } else {
                                body.push_str(&one(f.0, &place));
                            }
                        }
                        if !body.is_empty() {
                            let _ = write!(c, "    if ({p}->tag == {k}) {{\n{body}    }}\n");
                        }
                    }
                }
            },
            _ => {}
        }
        c
    }

    /// `copy` of a value in a place: raises the count, discards the copy.
    fn copy_in_place(&self, t: Ty, place: &str) -> String {
        match t {
            Ty::Str | Ty::List(_) | Ty::Map(_) | Ty::Func(_) => self.copy(t, place),
            t => format!("dif_inc(&{}, &({place}))", self.dty(t)),
        }
    }

    /// The hash of a value of a composite type: mixes the members (R30).
    fn hash_body(&self, t: Ty) -> String {
        let h = |ty: Ty, place: &str| -> String {
            let d = self.dty(ty);
            format!("    h = dif_hash_mix(h, {d}.hash(&{d}, &({place})));\n")
        };
        let mut c = String::new();
        match t {
            Ty::Opt(i) => {
                c.push_str("    h = dif_hash_mix(h, v->some);\n");
                let _ = write!(
                    c,
                    "    if (v->some) {{\n{}    }}\n",
                    h(self.info.opts[i as usize], "v->v")
                );
            }
            Ty::Res(i) => {
                let (vt, e) = self.info.ress[i as usize];
                c.push_str("    h = dif_hash_mix(h, v->ok);\n");
                let vs = if vt == Ty::Void {
                    String::new()
                } else {
                    h(vt, "v->v")
                };
                let _ = write!(
                    c,
                    "    if (v->ok) {{\n{vs}    }} else {{\n{}    }}\n",
                    h(e, "v->e")
                );
            }
            Ty::Func(_) => c.push_str("    h = dif_hash_mix(h, dif_env_hash(v->env));\n"),
            Ty::Named(id) => match &self.info.types[id as usize].body {
                TypeBody::Struct(fs) => {
                    for (f, ft) in fs {
                        c.push_str(&h(*ft, &format!("v->f_{f}")));
                    }
                }
                TypeBody::Enum(vs) => {
                    c.push_str("    h = dif_hash_mix(h, (uint64_t)v->tag);\n");
                    for (k, v) in vs.iter().enumerate().filter(|(_, v)| !v.1.is_empty()) {
                        let mut body = String::new();
                        for (j, f) in v.1.iter().enumerate() {
                            if self.boxed(id, f.0) {
                                let d = self.dty(f.0);
                                let _ = writeln!(
                                    body,
                                    "    h = dif_hash_mix(h, dif_box_hash(&{d}, v->u.v{k}.f{j}));"
                                );
                            } else {
                                body.push_str(&h(f.0, &format!("v->u.v{k}.f{j}")));
                            }
                        }
                        let _ = write!(c, "    if (v->tag == {k}) {{\n{body}    }}\n");
                    }
                }
            },
            _ => {}
        }
        c
    }

    /// The statements of `dif_eq_…`.
    fn eq_body(&self, t: Ty) -> String {
        match t {
            Ty::Opt(i) => {
                let same = self.eq(self.info.opts[i as usize], "a.v", "b.v");
                format!("    return a.some == b.some && (!a.some || {same});\n")
            }
            Ty::Res(i) => {
                let (v, e) = self.info.ress[i as usize];
                let err = self.eq(e, "a.e", "b.e");
                let same = if v == Ty::Void {
                    format!("(a.ok || {err})")
                } else {
                    format!("(a.ok ? {} : {err})", self.eq(v, "a.v", "b.v"))
                };
                format!("    return a.ok == b.ok && {same};\n")
            }
            Ty::Func(_) => "    return a.fn == b.fn && dif_env_eq(a.env, b.env);\n".into(),
            Ty::Named(id) => match &self.info.types[id as usize].body {
                TypeBody::Struct(fs) if fs.is_empty() => "    return true;\n".into(),
                TypeBody::Struct(fs) => {
                    let all: Vec<String> = fs
                        .iter()
                        .map(|(f, t)| self.eq(*t, &format!("a.f_{f}"), &format!("b.f_{f}")))
                        .collect();
                    format!("    return {};\n", all.join(" && "))
                }
                TypeBody::Enum(vs) => self.eq_enum(id, vs),
            },
            _ => unreachable!("`==` of this type is no function of its own"),
        }
    }

    fn eq_enum(&self, id: u32, variants: &[Variant]) -> String {
        let mut c = String::from("    if (a.tag != b.tag) return false;\n");
        for (k, v) in (variants.iter().enumerate()).filter(|(_, v)| !v.1.is_empty()) {
            let field = |(j, f): (usize, &(Ty, String))| {
                let (x, y) = (format!("a.u.v{k}.f{j}"), format!("b.u.v{k}.f{j}"));
                if self.boxed(id, f.0) {
                    format!("dif_box_eq(&{}, {x}, {y})", self.dty(f.0))
                } else {
                    self.eq(f.0, &x, &y)
                }
            };
            let all: Vec<String> = v.1.iter().enumerate().map(field).collect();
            let _ = writeln!(c, "    if (a.tag == {k}) return {};", all.join(" && "));
        }
        c.push_str("    return true;\n");
        c
    }

    /// The statements of `dif_put_…`.
    fn put_body(&self, t: Ty) -> String {
        let lit = |s: &str| Self::lit("b", s);
        match t {
            Ty::Opt(i) => {
                let v = self.put(self.info.opts[i as usize], "b", "v.v", true);
                format!(
                    "    if (!v.some) {{\n        {}\n        return;\n    }}\n    {}\n    {v}\n    {}\n",
                    lit("none"),
                    lit("some("),
                    lit(")")
                )
            }
            Ty::Res(i) => {
                let (v, e) = self.info.ress[i as usize];
                let value = if v == Ty::Void {
                    String::new()
                } else {
                    let v = self.put(v, "b", "v.v", true);
                    format!("        {}\n        {v}\n        {}\n", lit("("), lit(")"))
                };
                format!(
                    "    if (v.ok) {{\n        {}\n{value}        return;\n    }}\n    {}\n    {}\n    {}\n",
                    lit("ok"),
                    lit("err("),
                    self.put(e, "b", "v.e", true),
                    lit(")")
                )
            }
            Ty::Func(_) => "    dif_put_c(b, v.env->text);\n".into(),
            t if self.info.secret == Some(t) => format!("    {}\n", lit("***")),
            Ty::Named(id) => {
                let d = &self.info.types[id as usize];
                // `io.Err` is written without its module in the text form (R28)
                let shown = d.base.rsplit('.').next().unwrap_or(&d.base);
                match &d.body {
                    TypeBody::Struct(fs) => self.put_struct(shown, fs),
                    TypeBody::Enum(vs) => self.put_enum(id, shown, vs),
                }
            }
            _ => unreachable!("the text form of this type is no function of its own"),
        }
    }

    fn put_struct(&self, shown: &str, fields: &[(String, Ty)]) -> String {
        let mut c = format!("    {}\n", Self::lit("b", &format!("{shown}{{")));
        for (k, (f, t)) in fields.iter().enumerate() {
            let sep = if k == 0 { "" } else { ", " };
            let name = Self::lit("b", &format!("{sep}{f}: "));
            let value = self.put(*t, "b", &format!("v.f_{f}"), true);
            let _ = writeln!(c, "    {name}\n    {value}");
        }
        let _ = writeln!(c, "    {}", Self::lit("b", "}"));
        c
    }

    fn put_enum(&self, id: u32, shown: &str, variants: &[Variant]) -> String {
        let mut c = String::new();
        for (k, v) in variants.iter().enumerate() {
            let name = Self::lit("b", &format!("{shown}.{}", v.0));
            let _ = writeln!(c, "    if (v.tag == {k}) {{\n        {name}");
            for (j, f) in v.1.iter().enumerate() {
                let sep = Self::lit("b", if j == 0 { "(" } else { ", " });
                let x = format!("v.u.v{k}.f{j}");
                let put = if self.boxed(id, f.0) {
                    format!("dif_box_put(&{}, b, {x});", self.dty(f.0))
                } else {
                    self.put(f.0, "b", &x, true)
                };
                let _ = writeln!(c, "        {sep}\n        {put}");
            }
            if !v.1.is_empty() {
                let _ = writeln!(c, "        {}", Self::lit("b", ")"));
            }
            c.push_str("    }\n");
        }
        c
    }

    /// The descriptor `head` of a composite type, after the functions it points to: counted
    /// members, equality, text form, hash.
    fn composite_descriptor(&self, t: Ty, head: &str) -> String {
        let (n, ct) = (self.sfx(t), self.c_ty(t));
        let mut c = String::new();
        let (mut inc, mut dec) = ("NULL".into(), "NULL".into());
        if self.managed(t) {
            (inc, dec) = (format!("dg_inc_{n}"), format!("dg_dec_{n}"));
            let _ = write!(
                c,
                "static inline void {inc}(const dif_ty *t, const void *p) {{\n    (void)t;\n{}}}\n\
                 static inline void {dec}(const dif_ty *t, void *p) {{\n    (void)t;\n{}}}\n",
                self.members(t, &format!("((const {ct} *)p)"), false),
                self.members(t, &format!("(({ct} *)p)"), true)
            );
        }
        let _ = write!(
            c,
            "static inline bool dg_eq_{n}(const dif_ty *t, const void *a, const void *b) {{\n    (void)t;\n    return {}(*(const {ct} *)a, *(const {ct} *)b);\n}}\n",
            self.helper(Helper::Eq(t))
        );
        let _ = write!(
            c,
            "static inline void dg_put_{n}(const dif_ty *t, dif_buf *b, const void *p) {{\n    (void)t;\n    {}(b, *(const {ct} *)p);\n}}\n",
            self.helper(Helper::Put(t))
        );
        let _ = write!(
            c,
            "static inline uint64_t dg_hash_{n}(const dif_ty *t, const void *p) {{\n    (void)t;\n    const {ct} *v = (const {ct} *)p;\n    (void)v;\n    uint64_t h = 7;\n{}    return h;\n}}\n",
            self.hash_body(t)
        );
        let _ = writeln!(
            c,
            "{head} = {{sizeof({ct}), NULL, NULL, {inc}, {dec}, dg_eq_{n}, dg_put_{n}, NULL, dg_hash_{n}}};"
        );
        c
    }
}
