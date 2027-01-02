//! Builtin functions and methods (§4), conversions (R31), literals and loops over
//! collections, `io` and `os`: the part of the backend that mostly calls the runtime.

use std::fmt::Write;

use super::options::Operands;
use super::types::Helper;
use super::{before_name, Arg, Emitter};
use crate::ast::*;
use crate::checker::{Num, Ty};
use crate::diag::Pos;

/// An integer type: `(bits, signed)`, the bits as C.
fn int_kind(t: Ty) -> Option<(String, bool)> {
    match t {
        Ty::Int | Ty::IntLit => Some(("64".into(), true)),
        Ty::Num(Num::F64) => None,
        Ty::Num(n) if n.in_c().is_some() => {
            Some((format!("DIF_BITS({})", c_number(n)), n.signed()))
        }
        Ty::Num(n) => Some((n.bits().to_string(), n.signed())),
        _ => None,
    }
}

/// The C type of a number type.
pub(super) fn c_number(n: Num) -> &'static str {
    match n {
        Num::I8 => "int8_t",
        Num::I16 => "int16_t",
        Num::I32 => "int32_t",
        Num::U8 => "uint8_t",
        Num::U16 => "uint16_t",
        Num::U32 => "uint32_t",
        Num::U64 => "uint64_t",
        Num::F64 => "double",
        Num::CInt => "int",
        Num::CLong => "long",
        Num::CSize => "size_t",
    }
}

/// The runtime function that converts to `t`, and what it needs to know before the place: the
/// name of a C type, which its bits do not tell.
fn conversion(t: Ty, name: &str) -> (String, String) {
    match t {
        Ty::Num(n) if n.in_c().is_some() => {
            (format!("dif_c_{name}"), format!("\"{}\", ", n.name()))
        }
        _ => (format!("dif_{name}"), String::new()),
    }
}

impl<'a> Emitter<'a> {
    /// The C text of an optional value that is `some(v)` if `cond` holds.
    fn some_if(&self, opt: Ty, setup: &str, cond: &str, v: &str) -> String {
        format!(
            "({{ {setup} {} o_ = {{0}}; if ({cond}) {{ o_.some = true; o_.v = {v}; }} o_; }})",
            self.c_ty(opt)
        )
    }

    // ---- print, assert, repeat ----

    /// `to` is `print`, `eprint` or `write`, as in the names of the runtime.
    pub(super) fn print(&mut self, a: &'a Expr, to: &str) -> String {
        let t = self.ty(a);
        let v = self.bor(a);
        match t {
            Ty::Str => format!("dif_{to}_str({v})"),
            Ty::Int if to == "print" => format!("dif_print_int({v})"),
            Ty::Bool if to == "print" => format!("dif_print_bool({v})"),
            t if Self::composite(t) && to == "print" => {
                format!("{}({v})", self.helper(Helper::Print(t)))
            }
            t => {
                let put = self.put(t, "&b_", &v, false);
                format!("({{ dif_buf b_ = dif_buf_new(); {put} dif_{to}_buf(&b_); }})")
            }
        }
    }

    pub(super) fn assert(&mut self, e: &'a Expr, a: &'a Expr) -> String {
        let text = super::c_string(format!("assertion failed: {}", self.text_of(a)).as_bytes());
        let at = self.place(e.pos);
        self.checked(a, |operands, n| {
            format!("dif_assert_fail({text}, {at}, {n}, {operands});")
        })
    }

    pub(super) fn repeat(&mut self, e: &'a Expr, args: &'a [Expr]) -> String {
        let Ty::List(i) = self.ty(e) else {
            unreachable!("repeat without a list type")
        };
        let el = self.info.lists[i as usize];
        let items = [Arg::Val(&args[0], el), Arg::Val(&args[1], Ty::Int)];
        let (pre, v) = self.ordered(&items);
        let drop = self.drop_e(el, "x_");
        let body = format!(
            "({{ {} x_ = {}; dif_list *r_ = dif_list_repeat(&{}, &x_, {}, {}); {drop}; r_; }})",
            self.c_ty(el),
            v[0],
            self.dty(el),
            v[1],
            self.place(e.pos)
        );
        Self::with_pre(pre, body)
    }

    /// `range(n)`, `range(a, b)` as a value: the list of ints (§4.1). A loop directly over it
    /// counts instead (`for_range`).
    pub(super) fn range(&mut self, args: &'a [Expr]) -> String {
        let items: Vec<Arg<'a>> = args.iter().map(|a| Arg::Val(a, Ty::Int)).collect();
        let (pre, v) = self.ordered(&items);
        let body = match &v[..] {
            [n] => format!("dif_range(INT64_C(0), {n})"),
            [a, b] => format!("dif_range({a}, {b})"),
            _ => unreachable!("range takes 1 or 2 arguments (checker)"),
        };
        Self::with_pre(pre, body)
    }

    // ---- literals and index ----

    pub(super) fn list_lit(&mut self, e: &'a Expr, items: &'a [Expr]) -> String {
        let t = self.ty(e);
        let el = self.elem_of(t);
        if items.is_empty() {
            return "NULL".into();
        }
        let ct = self.c_ty(el);
        let mut c = String::new();
        let _ = write!(c, "({{ {ct} le_[{}]; ", items.len());
        let items: Vec<Arg<'a>> = items.iter().map(|x| Arg::Val(x, el)).collect();
        let (pre, values) = self.waiting(&items);
        if !pre.is_empty() {
            let _ = write!(c, "{}; ", pre.trim_end_matches(", "));
        }
        for (k, v) in values.iter().enumerate() {
            let _ = write!(c, "le_[{k}] = {v}; ");
        }
        let _ = write!(
            c,
            "dif_list_from(&{}, le_, {}); }})",
            self.dty(el),
            items.len()
        );
        c
    }

    pub(super) fn map_lit(&mut self, e: &'a Expr, entries: &'a [(Expr, Expr)]) -> String {
        let Ty::Map(i) = self.ty(e) else {
            unreachable!("a map literal without a map type")
        };
        if entries.is_empty() {
            return "NULL".into();
        }
        let (kt, vt) = self.info.maps[i as usize];
        let t = self.ty(e);
        let m = self.mtemp(t);
        let mut c = String::from("({ ");
        for (k, v) in entries {
            let (ko, vo) = self.entry((k, kt), (v, vt));
            let _ = write!(
                c,
                "{{ {} k_ = {ko}; {} v_ = {vo}; dif_map_set(&{}, &{}, &{m}, &k_, &v_, {}); }} ",
                self.c_ty(kt),
                self.c_ty(vt),
                self.dty(kt),
                self.dty(vt),
                self.place(k.pos)
            );
        }
        let _ = write!(c, "{}; }})", Self::take_temp(&m));
        c
    }

    /// `m[k]`: `some(v)` or `none`.
    pub(super) fn map_get(
        &mut self,
        e: &'a Expr,
        base: &'a Expr,
        idx: &'a Expr,
        bp: crate::diag::Pos,
    ) -> String {
        let Ty::Map(i) = self.ty(base) else {
            unreachable!("an index of a map")
        };
        let (kt, vt) = self.info.maps[i as usize];
        let outer = self.held.clone();
        let pre = self.before_key(base, idx);
        let (map, key) = (self.bor(base), self.bor(idx));
        let key = self.wrap(kt, self.ty(idx), key);
        self.held = outer;
        let copy = self.copy(vt, "*p_");
        let body = format!(
            "({{ {kc} k_ = {}; const {vc} *p_ = (const {vc} *)dif_map_get(&{}, &{}, {map}, &k_, {}); {} }})",
            key,
            self.dty(kt),
            self.dty(vt),
            self.place(bp),
            {
                let opt = self.c_ty(self.ty(e));
                format!("{opt} o_ = {{0}}; if (p_) {{ o_.some = true; o_.v = {copy}; }} o_;")
            },
            kc = self.c_ty(kt),
            vc = self.c_ty(vt),
        );
        Self::with_pre(pre, body)
    }

    /// The C that evaluates what comes before the key `idx` of the map `base`, where C leaves
    /// that order open (R29). The key itself always comes before the lookup.
    fn before_key(&mut self, base: &'a Expr, idx: &'a Expr) -> String {
        let start = place_start(base);
        let is_variable = matches!(start.kind, ExprKind::Ident(_) | ExprKind::SelfRef);
        let mut parts = place_indices(base);
        parts.extend((!is_variable).then_some(start));
        parts.push(idx);
        if self.conflict(&parts) {
            Self::sequence(self.hold_indices(base))
        } else {
            String::new()
        }
    }

    // ---- conversions T(x) (R31) ----

    pub(super) fn convert(&mut self, e: &'a Expr, a: &'a Expr) -> String {
        let (tt, st) = (self.ty(e), self.ty(a));
        let v = self.expr(a);
        if tt == st {
            return v;
        }
        let at = self.place(e.pos);
        let ct = self.c_ty(tt);
        match (tt, st) {
            (Ty::Str, Ty::Rune) => format!("dif_rune_str({v})"),
            (Ty::Rune, s) => match int_kind(s) {
                Some((_, true)) => format!("dif_rune_s((int64_t)({v}), {at})"),
                _ => format!("dif_rune_u((uint64_t)({v}), {at})"),
            },
            (Ty::Num(Num::F64), s) => match int_kind(s) {
                Some((_, true)) => format!("dif_s2f((int64_t)({v}), {at})"),
                _ => format!("dif_u2f((uint64_t)({v}), {at})"),
            },
            (t, Ty::Num(Num::F64)) => {
                let (bits, sgn) = int_kind(t).unwrap_or(("64".into(), true));
                let f = if sgn { "f2s" } else { "f2u" };
                let (f, name) = conversion(t, f);
                format!("(({ct}){f}({v}, {bits}, {sgn}, {name}{at}))")
            }
            (t, s) => {
                let (bits, sgn) = int_kind(t).unwrap_or(("64".into(), true));
                let (f, from) = match int_kind(s) {
                    Some((_, true)) => ("conv_s", "int64_t"),
                    _ => ("conv_u", "uint64_t"),
                };
                let (f, name) = conversion(t, f);
                format!("(({ct}){f}(({from})({v}), {bits}, {sgn}, {name}{at}))")
            }
        }
    }

    // ---- methods of builtin types ----

    pub(super) fn builtin_method(
        &mut self,
        e: &'a Expr,
        base: &'a Expr,
        m: &str,
        args: &'a [Expr],
    ) -> String {
        let bt = self.ty(base);
        let at = self.name_pos(base);
        match bt {
            Ty::Str => self.str_method(e, base, m, args, at),
            Ty::Rune => {
                let v = self.expr(base);
                if m == "to_digit" {
                    let setup = format!("uint32_t r_ = {v};");
                    let cond = "r_ >= '0' && r_ <= '9'";
                    return self.some_if(self.ty(e), &setup, cond, "(int64_t)(r_ - '0')");
                }
                format!("dif_rune_{m}({v})")
            }
            Ty::Num(Num::F64) if m == "fixed" => {
                let (pre, v) = self.ordered(&[Arg::Val(base, bt), Arg::Val(&args[0], Ty::Int)]);
                Self::with_pre(
                    pre,
                    format!("dif_f64_fixed({}, {}, {})", v[0], v[1], self.place(at)),
                )
            }
            Ty::Num(Num::F64) => {
                let mut items = vec![Arg::Val(base, bt)];
                items.extend(args.iter().map(|a| Arg::Val(a, bt)));
                let (pre, v) = self.ordered(&items);
                let f = match m {
                    "abs" => "fabs",
                    "min" => "fmin",
                    "max" => "fmax",
                    "ln" => "log",
                    f => f,
                };
                Self::with_pre(pre, format!("{f}({})", v.join(", ")))
            }
            Ty::List(_) => self.seq_method(e, base, m, args, at),
            Ty::Map(_) => self.map_method(base, m, args, at),
            t if t == self.io_err() => {
                let v = self.bor(base);
                format!("{}({v})", self.helper(Helper::IoErrText))
            }
            t => self.int_method(e, base, t, m, args, at),
        }
    }

    fn int_method(
        &mut self,
        e: &'a Expr,
        base: &'a Expr,
        t: Ty,
        m: &str,
        args: &'a [Expr],
        at: Pos,
    ) -> String {
        if m == "pad" {
            // the decimal text, filled on the left (§4.3)
            let items = [
                Arg::Val(base, t),
                Arg::Val(&args[0], Ty::Int),
                Arg::Val(&args[1], Ty::Rune),
            ];
            let (pre, v) = self.ordered(&items);
            let put = self.put(t, "&b_", &v[0], false);
            let put = put.trim_end_matches(';');
            let body = format!(
                "({{ dif_buf b_ = dif_buf_new(); {put}; dif_fill(&b_, 0, {}, 1, {}); dif_take(&b_); }})",
                v[1], v[2]
            );
            return Self::with_pre(pre, body);
        }
        let mut items = vec![Arg::Val(base, t)];
        items.extend(args.iter().map(|a| Arg::Val(a, t)));
        let (pre, v) = self.ordered(&items);
        let ct = self.c_ty(t);
        let body = match m {
            "wrap_add" | "wrap_sub" | "wrap_mul" => {
                let f = format!("w{}", &m[5..]);
                format!("{}({}, {})", self.arith(&f, t), v[0], v[1])
            }
            "abs" => {
                let min = match t {
                    Ty::Num(Num::CInt) => "INT_MIN".to_string(),
                    Ty::Num(Num::CLong) => "LONG_MIN".to_string(),
                    Ty::Num(n) => format!("INT{}_MIN", n.bits()),
                    _ => "INT64_MIN".to_string(),
                };
                format!(
                    "(({ct})dif_abs((int64_t)({}), {min}, {}))",
                    v[0],
                    self.place(at)
                )
            }
            "min" | "max" => {
                let o = if m == "min" { "<" } else { ">" };
                format!(
                    "({{ {ct} a_ = {}; {ct} b_ = {}; a_ {o} b_ ? a_ : b_; }})",
                    v[0], v[1]
                )
            }
            _ => {
                // to_T(): some(T(self)) if the value fits
                let Ty::Opt(i) = self.ty(e) else {
                    unreachable!("to_T without an optional type")
                };
                let to = self.info.opts[i as usize];
                let (bits, sgn) = int_kind(to).unwrap_or(("64".into(), true));
                let fits = match int_kind(t) {
                    Some((_, true)) => format!("dif_fits_s((int64_t)v_, {bits}, {sgn})"),
                    _ => format!("dif_fits_u((uint64_t)v_, {bits}, {sgn})"),
                };
                let setup = format!("{ct} v_ = {};", v[0]);
                self.some_if(
                    Ty::Opt(i),
                    &setup,
                    &fits,
                    &format!("(({})v_)", self.c_ty(to)),
                )
            }
        };
        Self::with_pre(pre, body)
    }

    fn str_method(
        &mut self,
        e: &'a Expr,
        base: &'a Expr,
        m: &str,
        args: &'a [Expr],
        at: Pos,
    ) -> String {
        let mut items = vec![Arg::Ref(base)];
        for a in args {
            items.push(match self.ty(a) {
                Ty::Str => Arg::Ref(a),
                t => Arg::Val(a, t),
            });
        }
        let (pre, v) = self.ordered(&items);
        let at = self.place(at);
        let body = match m {
            "len" => format!("({}.n)", v[0]),
            "is_empty" => format!("({}.n == 0)", v[0]),
            "runes" => format!("dif_str_runes({})", v[0]),
            "split" => format!("dif_str_split({}, {}, {at})", v[0], v[1]),
            "split_once" => {
                let setup = format!(
                    "dif_list *r_ = dif_str_split_once({}, {}, {at});",
                    v[0], v[1]
                );
                self.some_if(self.ty(e), &setup, "r_", "r_")
            }
            "lines" => format!("dif_str_lines({})", v[0]),
            "trim" => format!("dif_str_trim({}, true, true)", v[0]),
            "trim_start" => format!("dif_str_trim({}, true, false)", v[0]),
            "trim_end" => format!("dif_str_trim({}, false, true)", v[0]),
            "lower" => format!("dif_str_lower({})", v[0]),
            "upper" => format!("dif_str_upper({})", v[0]),
            "contains" | "starts_with" | "ends_with" => format!("dif_{m}({}, {})", v[0], v[1]),
            "find" => {
                let setup = format!("int64_t r_ = dif_find({}, {});", v[0], v[1]);
                self.some_if(self.ty(e), &setup, "r_ >= 0", "r_")
            }
            "replace" => format!("dif_str_replace({}, {}, {}, {at})", v[0], v[1], v[2]),
            "repeat" => format!("dif_str_repeat({}, {}, {at})", v[0], v[1]),
            "pad_left" | "pad_right" => {
                format!(
                    "dif_str_pad({}, {}, {})",
                    v[0],
                    v[1],
                    (m == "pad_left") as i32
                )
            }
            "slice" if v.len() == 2 => format!("dif_str_slice_from({}, {}, {at})", v[0], v[1]),
            "slice" => format!("dif_str_slice({}, {}, {}, {at})", v[0], v[1], v[2]),
            "parse_int" => {
                let setup = "int64_t r_ = 0;";
                let cond = format!("dif_parse_int({}, &r_)", v[0]);
                self.some_if(self.ty(e), setup, &cond, "r_")
            }
            _ => {
                let setup = "double r_ = 0;";
                let cond = format!("dif_parse_f64({}, &r_)", v[0]);
                self.some_if(self.ty(e), setup, &cond, "r_")
            }
        };
        Self::with_pre(pre, body)
    }

    /// Does the method `m` change its receiver `base`?
    pub(super) fn changes_receiver(&self, base: &Expr, m: &str) -> bool {
        match self.ty(base) {
            Ty::Named(id) => {
                let method = self.methods.get(&(id as usize, m));
                method.is_some_and(|f| self.changes_self(f))
            }
            Ty::List(_) => matches!(
                m,
                "push" | "pop" | "insert" | "remove" | "sort" | "reverse" | "swap" | "sort_by"
            ),
            Ty::Map(_) => matches!(m, "remove" | "add"),
            _ => false,
        }
    }

    /// Methods of lists and arrays.
    fn seq_method(
        &mut self,
        e: &'a Expr,
        base: &'a Expr,
        m: &str,
        args: &'a [Expr],
        at: Pos,
    ) -> String {
        let bt = self.ty(base);
        let el = self.elem_of(bt);
        let ect = self.c_ty(el);
        let d = match m {
            "len" | "is_empty" | "any" | "all" | "join" => String::new(),
            _ => self.dty(el),
        };
        let at = self.place(at);
        let mut items = vec![if self.changes_receiver(base, m) {
            Arg::Addr(base)
        } else {
            Arg::Ref(base)
        }];
        match m {
            "push" => items.push(Arg::Val(&args[0], el)),
            "insert" => {
                items.push(Arg::Val(&args[0], Ty::Int));
                items.push(Arg::Val(&args[1], el));
            }
            "contains" | "index_of" | "count" => items.push(Arg::RefAt(&args[0], el)),
            "filter" | "map" | "sort_by" | "any" | "all" => {
                items.push(Arg::Ref(&args[0]));
            }
            // a literal holds no memory that the call must release
            "join" if self.plain(&args[0]) => items.push(Arg::Val(&args[0], Ty::Str)),
            "join" => items.push(Arg::Ref(&args[0])),
            _ => items.extend(args.iter().map(|a| Arg::Val(a, Ty::Int))),
        }
        let (pre, v) = self.ordered(&items);
        let body = match m {
            "len" | "is_empty" => {
                let n = format!("dif_list_len({})", v[0]);
                if m == "len" {
                    n
                } else {
                    format!("({n} == 0)")
                }
            }
            "push" => format!(
                "({{ {ect} x_ = {}; dif_list_push(&{d}, {}, &x_); }})",
                v[1], v[0]
            ),
            "insert" => format!(
                "({{ int64_t i_ = {}; {ect} x_ = {}; dif_list_insert(&{d}, {}, i_, &x_, {at}); }})",
                v[1], v[2], v[0]
            ),
            "pop" => {
                let opt = self.c_ty(self.ty(e));
                format!(
                    "({{ {ect} x_ = {{0}}; {opt} o_ = {{0}}; if (dif_list_pop(&{d}, {}, &x_)) {{ o_.some = true; o_.v = x_; }} o_; }})",
                    v[0]
                )
            }
            "remove" => format!(
                "({{ {ect} x_ = {empty}; dif_list_remove(&{d}, {}, {}, &x_, {at}); x_; }})",
                v[0],
                v[1],
                empty = self.zero_init(el)
            ),
            "first" | "last" => {
                let opt = self.c_ty(self.ty(e));
                let copy = self.copy(el, "*p_");
                format!(
                    "({{ const {ect} *p_ = (const {ect} *)dif_list_{m}(&{d}, {}); {opt} o_ = {{0}}; if (p_) {{ o_.some = true; o_.v = {copy}; }} o_; }})",
                    v[0]
                )
            }
            "contains" => format!(
                "({{ {ect} x_ = {}; dif_list_contains(&{d}, {}, &x_); }})",
                v[1], v[0]
            ),
            "index_of" => {
                let setup = format!(
                    "{ect} x_ = {}; int64_t r_ = dif_list_index_of(&{d}, {}, &x_);",
                    v[1], v[0]
                );
                self.some_if(self.ty(e), &setup, "r_ >= 0", "r_")
            }
            "count" => format!(
                "({{ {ect} x_ = {}; dif_list_count(&{d}, {}, &x_); }})",
                v[1], v[0]
            ),
            "swap" => format!("dif_list_swap(&{d}, {}, {}, {}, {at})", v[0], v[1], v[2]),
            "sort" | "reverse" => format!("dif_list_{m}(&{d}, {})", v[0]),
            "slice" if v.len() == 2 => {
                format!("dif_list_slice_from(&{d}, {}, {}, {at})", v[0], v[1])
            }
            "slice" => format!("dif_list_slice(&{d}, {}, {}, {}, {at})", v[0], v[1], v[2]),
            "filter" | "map" | "any" | "all" => {
                // one loop over the elements; the function gets a copy of each (spec 4.7)
                let fty = self.c_ty(self.ty(&args[0]));
                let elem = format!("((const {ect} *)dif_list_data(s_))[i_]");
                let n = "dif_list_len(s_)";
                let call = format!("f_.fn(f_.env, {})", self.copy(el, "p_[0]"));
                let head = format!(
                    "{fty} f_ = {}; {} s_ = {}; (void)s_;",
                    v[1],
                    self.c_ty(bt),
                    v[0]
                );
                let stop = match m {
                    "any" => " && !r_",
                    "all" => " && r_",
                    _ => "",
                };
                let lp = format!(
                    "for (int64_t i_ = 0, n_ = {n}; i_ < n_{stop}; i_++) {{ const {ect} *p_ = &{elem};"
                );
                match m {
                    "filter" => format!(
                        "({{ {head} dif_list *r_ = NULL; {lp} if ({call}) {{ {ect} x_ = {}; dif_list_push(&{d}, &r_, &x_); }} }} r_; }})",
                        self.copy(el, "p_[0]")
                    ),
                    "map" => {
                        let rt = self.elem_of(self.ty(e));
                        format!(
                            "({{ {head} dif_list *r_ = NULL; {lp} {} y_ = {call}; dif_list_push(&{}, &r_, &y_); }} r_; }})",
                            self.c_ty(rt),
                            self.dty(rt)
                        )
                    }
                    "any" => format!("({{ {head} bool r_ = false; {lp} r_ = {call}; }} r_; }})"),
                    _ => format!("({{ {head} bool r_ = true; {lp} r_ = {call}; }} r_; }})"),
                }
            }
            "sort_by" => {
                let Ty::Func(fi) = self.ty(&args[0]) else {
                    return String::new();
                };
                let ad = self.less_adapter(fi, el);
                let fty = self.c_ty(self.ty(&args[0]));
                format!(
                    "({{ {fty} f_ = {}; dif_list_sort_by(&{d}, {}, {ad}, &f_); }})",
                    v[1], v[0]
                )
            }
            _ => format!("dif_list_join({}, {})", v[0], v[1]),
        };
        Self::with_pre(pre, body)
    }

    /// The C function that lets the runtime call `less` of function type `fi` on two elements.
    fn less_adapter(&mut self, fi: u32, el: Ty) -> String {
        let name = format!("dsb{}", self.sfx(Ty::Func(fi)));
        if !self.shared.contains_key(&name) {
            let start = self.mark("");
            let (ect, fty) = (self.c_ty(el), self.c_ty(Ty::Func(fi)));
            let (a, b) = (
                self.copy(el, &format!("*(const {ect} *)a")),
                self.copy(el, &format!("*(const {ect} *)b")),
            );
            let call = format!("f->fn(f->env, {a}, {b})");
            let header = format!("static bool {name}(void *ctx, const void *a, const void *b)");
            let _ = writeln!(self.lit_protos, "{header};");
            let _ = writeln!(
                self.lit_defs,
                "{header} {{ {fty} *f = ctx; return {call}; }}"
            );
            self.share(&name, start);
        }
        name
    }

    fn map_method(&mut self, base: &'a Expr, m: &str, args: &'a [Expr], at: Pos) -> String {
        let Ty::Map(i) = self.ty(base) else {
            unreachable!("map method on a non-map")
        };
        let (kt, vt) = self.info.maps[i as usize];
        let (kd, vd) = match m {
            "len" => (String::new(), String::new()),
            _ => (self.dty(kt), self.dty(vt)),
        };
        let place = self.place(at);
        let mut items = vec![if self.changes_receiver(base, m) {
            Arg::Addr(base)
        } else {
            Arg::Ref(base)
        }];
        if m == "add" {
            items.push(Arg::Val(&args[0], kt));
            items.push(Arg::Val(&args[1], vt));
        } else {
            items.extend(args.iter().map(|a| Arg::RefAt(a, kt)));
        }
        let (pre, v) = self.ordered(&items);
        let kc = self.c_ty(kt);
        let body = match m {
            "len" => format!("dif_map_len({})", v[0]),
            "has" => format!(
                "({{ {kc} k_ = {}; dif_map_has(&{kd}, &{vd}, {}, &k_, {place}); }})",
                v[1], v[0]
            ),
            "remove" => format!(
                "({{ {kc} k_ = {}; dif_map_remove(&{kd}, &{vd}, {}, &k_, {place}); }})",
                v[1], v[0]
            ),
            "add" => {
                let vc = self.c_ty(vt);
                let sum = self.op("+", vt, "*p_".into(), "x_".into(), at);
                format!(
                    "({{ {kc} k_ = {}; {vc} x_ = {}; {vc} *p_ = ({vc} *)dif_map_slot(&{kd}, &{vd}, {}, &k_, {place}); *p_ = {sum}; }})",
                    v[1], v[2], v[0]
                )
            }
            "keys" => format!("dif_map_keys(&{kd}, &{vd}, {})", v[0]),
            _ => format!("dif_map_values(&{kd}, &{vd}, {})", v[0]),
        };
        Self::with_pre(pre, body)
    }

    // ---- io and os ----

    pub(super) fn module_call(
        &mut self,
        e: &'a Expr,
        base: &'a Expr,
        module: &str,
        name: &str,
        args: &'a [Expr],
    ) -> String {
        if module == "c" {
            return self.convert(e, &args[0]);
        }
        let at = self.name_pos(base);
        if let Some(func) = self.std_function(module, name) {
            let items = self.args_of(func, args, None);
            return self.func_call(func, &items, at, self.ty(e));
        }
        let at = self.place(at);
        let r = self.c_ty(self.ty(e));
        let items: Vec<Arg<'a>> = args
            .iter()
            .map(|a| match self.ty(a) {
                Ty::Int => Arg::Val(a, Ty::Int),
                _ => Arg::Ref(a),
            })
            .collect();
        if matches!(name, "eprint" | "write") {
            return self.print(&args[0], name);
        }
        let (pre, v) = self.ordered(&items);
        let body = match (module, name) {
            ("io", "read_file") => format!(
                "({{ dif_str o_; dif_ioerr x_; {r} r_ = {{0}}; if (dif_io_read_file({}, &o_, &x_)) {{ r_.ok = true; r_.v = o_; }} else {{ r_.e = {io_err}(x_); }} r_; }})",
                v[0],
                io_err = self.helper(Helper::IoErr)
            ),
            ("io", "write_file") => format!(
                "({{ dif_ioerr x_; {r} r_ = {{0}}; if (dif_io_write_file({}, {}, &x_)) {{ r_.ok = true; }} else {{ r_.e = {io_err}(x_); }} r_; }})",
                v[0], v[1],
                io_err = self.helper(Helper::IoErr)
            ),
            ("io", "write_lines") => format!(
                "({{ dif_ioerr x_; {r} r_ = {{0}}; if (dif_io_write_lines({}, {}, &x_)) {{ r_.ok = true; }} else {{ r_.e = {io_err}(x_); }} r_; }})",
                v[0], v[1],
                io_err = self.helper(Helper::IoErr)
            ),
            ("io", "read_line") => format!(
                "({{ dif_str o_; dif_ioerr x_; {r} r_ = {{0}}; int k_ = dif_io_read_line(&o_, &x_); if (k_ > 0) {{ r_.ok = true; r_.v.some = true; r_.v.v = o_; }} else if (k_ == 0) {{ r_.ok = true; }} else {{ r_.e = {io_err}(x_); }} r_; }})",
                io_err = self.helper(Helper::IoErr)
            ),
            ("io", "copy_file") => format!(
                "({{ dif_ioerr x_; {r} r_ = {{0}}; if (dif_io_copy_file({}, {}, &x_)) {{ r_.ok = true; }} else {{ r_.e = {io_err}(x_); }} r_; }})",
                v[0], v[1],
                io_err = self.helper(Helper::IoErr)
            ),
            ("os", "fs_names" | "fs_status" | "process_run") => format!(
                "({{ dif_list *o_; dif_ioerr x_; {r} r_ = {{0}}; if (dif_os_{name}({}, &o_, &x_)) {{ r_.ok = true; r_.v = o_; }} else {{ r_.e = {io_err}(x_); }} r_; }})",
                v.join(", "),
                io_err = self.helper(Helper::IoErr)
            ),
            ("os", "fs_make_dir" | "fs_remove" | "fs_rename") => format!(
                "({{ dif_ioerr x_; {r} r_ = {{0}}; if (dif_os_{name}({}, &x_)) {{ r_.ok = true; }} else {{ r_.e = {io_err}(x_); }} r_; }})",
                v.join(", "),
                io_err = self.helper(Helper::IoErr)
            ),
            ("os", "cache_dir") => format!(
                "({{ dif_str o_; dif_ioerr x_; {r} r_ = {{0}}; if (dif_os_cache_dir({}, &o_, &x_)) {{ r_.ok = true; r_.v = o_; }} else {{ r_.e = {io_err}(x_); }} r_; }})",
                v[0],
                io_err = self.helper(Helper::IoErr)
            ),
            ("os", "panic") => format!("dif_os_panic({}, {at})", v[0]),
            ("os", "time_now") => format!("dif_os_clock(CLOCK_REALTIME, {at})"),
            ("os", "time_ticks") => format!("dif_os_clock(CLOCK_MONOTONIC, {at})"),
            ("os", "time_sleep") => format!("dif_os_sleep({})", v[0]),
            ("os", "random_seed") => format!("dif_os_random_seed({at})"),
            ("os", "args") => format!("dif_os_args({at})"),
            ("os", "program") => "dif_os_program()".to_string(),
            ("os", "exit") => format!("dif_os_exit({}, {at})", v[0]),
            _ => {
                let setup = "dif_str s_ = DIF_EMPTY;";
                let cond = format!("dif_os_env({}, &s_, {at})", v[0]);
                self.some_if(self.ty(e), setup, &cond, "s_")
            }
        };
        Self::with_pre(pre, body)
    }

    /// The function `name` of a standard module, if it is written in difficulty.
    pub(super) fn std_function(&self, module: &str, name: &str) -> Option<&'a Func> {
        let k = self.files.standard(module)?;
        self.stored[k].funcs.get(name).copied()
    }

    /// A call of a function or method. An abort in the standard library names the place where the
    /// program called it. The place before comes back however the call ends: the library may have
    /// called the caller.
    pub(super) fn func_call(
        &mut self,
        func: &'a Func,
        items: &Operands<'a>,
        at: Pos,
        result: Ty,
    ) -> String {
        let file = self.files.of_offset(func.pos.offset);
        let library = |k: usize| self.files.list[k].std.is_some();
        if !library(file) || library(self.cur) {
            return self.apply(&self.cname(func), items, at);
        }
        let before = before_name(self.library_calls);
        self.library_calls += 1;
        let call = self.apply(&self.cname(func), items, at);
        self.library_calls -= 1;
        let place = self.place(at);
        let start = format!("DIF_BEFORE({before}); dif_caller = (dif_place){{{place}}};");
        if result == Ty::Void {
            return format!("({{ {start} {call}; DIF_AFTER({before}); }})");
        }
        let c_ty = self.c_ty(result);
        format!("({{ {start} DIF_RESULT({c_ty}) {call} DIF_RESULT_AFTER({before}); }})")
    }

    // ---- loops over collections, results and stdin ----

    pub(super) fn for_stmt(
        &mut self,
        vars: &'a [Param],
        iter: &'a Expr,
        body: &'a Block,
        d: usize,
    ) {
        let (src, tried) = match &iter.kind {
            ExprKind::Try(x, or) => (&**x, Some(or.as_ref())),
            _ => (iter, None),
        };
        if let ExprKind::Call(f, args) = &src.kind {
            match &f.kind {
                ExprKind::Ident(n) if n == "range" => return self.for_range(vars, args, body, d),
                ExprKind::Field(b, n) if n == "lines" && self.module_of(b) == Some("io") => {
                    return self.for_lines(vars, tried, iter, body, d);
                }
                _ => {}
            }
        }
        // `try` over a result that holds the list or map: unpacked once, as in any expression
        let (src, tried) = match self.ty(src) {
            Ty::Res(_) | Ty::Opt(_) => (iter, None),
            _ => (src, tried),
        };
        // `xs.slice(a, b)`: an index loop over `xs` itself, no copy of the part
        let part = match &src.kind {
            ExprKind::Call(f, args) if tried.is_none() => match (&f.kind, args.as_slice()) {
                (ExprKind::Field(b, m), [lo, hi @ ..])
                    if m == "slice" && matches!(self.ty(b), Ty::List(_)) =>
                {
                    Some((&**b, lo, hi.first()))
                }
                _ => None,
            },
            _ => None,
        };
        // `s.runes()`: decode in place, no list of runes
        let runes = match &src.kind {
            ExprKind::Call(f, args) if tried.is_none() && args.is_empty() => match &f.kind {
                ExprKind::Field(b, m) if m == "runes" && self.ty(b) == Ty::Str => Some(&**b),
                _ => None,
            },
            _ => None,
        };
        let st = runes.map_or(self.ty(src), |_| Ty::Str);
        let s = format!("s{}", self.uid);
        let i = format!("i{}", self.uid);
        self.uid += 1;
        self.line(d, "{");
        self.push_scope();
        let v = self.bor(runes.unwrap_or_else(|| part.map_or(src, |p| p.0)));
        let (lo, hi) = (format!("lo{}", &s[1..]), format!("hi{}", &s[1..]));
        match st {
            Ty::List(_) => self.line(d + 1, &format!("dif_list *{s} = dif_list_inc({v});")),
            Ty::Map(_) => self.line(d + 1, &format!("dif_map *{s} = dif_map_inc({v});")),
            t => self.line(
                d + 1,
                &format!("{} {s} = {};", self.c_ty(t), self.copy(t, &v)),
            ),
        }
        self.own_local(st, s.clone());
        if let Some((base, a, b)) = part {
            let ca = self.at(Ty::Int, a);
            let cb = b.map_or(format!("dif_list_len({s})"), |b| self.at(Ty::Int, b));
            let at = self.place(self.name_pos(base));
            self.line(d + 1, &format!("int64_t {lo} = {ca}, {hi} = {cb};"));
            self.line(
                d + 1,
                &format!(
                    "if ({lo} < 0 || {lo} > {hi} || {hi} > dif_list_len({s})) dif_panicf({at}, \"slice %\" PRId64 \"..%\" PRId64 \" out of bounds for length %\" PRId64, {lo}, {hi}, dif_list_len({s}));"
                ),
            );
        }
        let (n, kd, vd);
        match st {
            Ty::List(_) => {
                n = if part.is_some() {
                    hi.clone()
                } else {
                    format!("dif_list_len({s})")
                };
                (kd, vd) = (String::new(), String::new());
            }
            Ty::Map(m) => {
                let (k, v) = self.info.maps[m as usize];
                n = format!("dif_map_cnt({s})");
                (kd, vd) = (self.dty(k), self.dty(v));
            }
            Ty::Str if runes.is_some() => {
                n = format!("{s}.n");
                (kd, vd) = (String::new(), String::new());
            }
            _ => unreachable!("a loop over something that is no collection"),
        }
        let start = if part.is_some() { lo.as_str() } else { "0" };
        if runes.is_some() {
            let k = format!("k{}", &s[1..]);
            self.line(
                d + 1,
                &format!("for (int64_t {i} = 0, n_ = {n}, {k} = 0; {i} < n_; {k}++) {{"),
            );
            self.line(d + 2, &format!("uint32_t c{k}; if ((unsigned char){s}.p[{i}] < 0x80) c{k} = (unsigned char){s}.p[{i}++]; else {i} += dif_utf8_step({s}.p + {i}, n_ - {i}, &c{k});"));
            self.line(d + 2, &format!("(void){k};"));
        } else {
            self.line(
                d + 1,
                &format!("for (int64_t {i} = {start}, n_ = {n}; {i} < n_; {i}++) {{"),
            );
        }
        // the elements of the iteration: (variable, type, expression of the element)
        let mut vals: Vec<(&Param, Ty, String)> = Vec::new();
        let mut tried_elem: Option<(Ty, String)> = None;
        match st {
            Ty::Map(m) => {
                let (kt, vt) = self.info.maps[m as usize];
                self.line(
                    d + 2,
                    &format!("if (!dif_map_key_at(&{kd}, &{vd}, {s}, {i})) continue;"),
                );
                let k = format!(
                    "(*(const {} *)dif_map_key_at(&{kd}, &{vd}, {s}, {i}))",
                    self.c_ty(kt)
                );
                let v = format!(
                    "(*(const {} *)dif_map_val_at(&{kd}, &{vd}, {s}, {i}))",
                    self.c_ty(vt)
                );
                vals.push((&vars[0], kt, k));
                vals.push((&vars[1], vt, v));
            }
            Ty::Str => {
                let k = format!("k{}", &s[1..]);
                if vars.len() == 2 {
                    vals.push((&vars[0], Ty::Int, k.clone()));
                }
                vals.push((&vars[vars.len() - 1], Ty::Rune, format!("c{k}")));
            }
            _ => {
                let el = self.elem_of(st);
                let x = match st {
                    Ty::List(_) => format!("((const {} *)dif_list_data({s}))[{i}]", self.c_ty(el)),
                    _ => format!("{s}.a[{i}]"),
                };
                if tried.is_some() {
                    tried_elem = Some((el, x));
                } else {
                    if vars.len() == 2 {
                        vals.push((&vars[0], Ty::Int, format!("({i} - {start})")));
                    }
                    let last = vars.len() - 1;
                    vals.push((&vars[last], el, x));
                }
            }
        }
        self.push_scope();
        self.open_loop(self.scopes.len() - 1);
        if let Some((el, x)) = tried_elem {
            // `for T x in try xs`: every element unpacked like `try` (R12)
            let y = format!("y{}", self.uid);
            self.uid += 1;
            let copy = self.copy(el, &x);
            self.line(d + 2, &format!("{} {y} = {copy};", self.c_ty(el)));
            let or = tried.flatten();
            let leave = self.try_leave(el, &y, or, iter.pos);
            let ok = if matches!(el, Ty::Res(_)) {
                "ok"
            } else {
                "some"
            };
            self.line(d + 2, &format!("if (!{y}.{ok}) {leave}"));
            if vars.len() == 2 {
                self.line(
                    d + 2,
                    &format!(
                        "int64_t d_{} = {i}; (void)d_{};",
                        vars[0].name, vars[0].name
                    ),
                );
            }
            let last = vars.len() - 1;
            let vt = self.ty_of(&vars[last].ty);
            self.line(
                d + 2,
                &format!(
                    "{} d_{} = {y}.v; (void)d_{};",
                    self.c_ty(vt),
                    vars[last].name,
                    vars[last].name
                ),
            );
            self.own_local(vt, format!("d_{}", vars[last].name));
        }
        for (p, t, x) in vals {
            let vt = self.ty_of(&p.ty);
            let copy = self.copy(t, &x);
            self.line(d + 2, &format!("{} d_{} = {copy};", self.c_ty(vt), p.name));
            self.line(d + 2, &format!("(void)d_{};", p.name));
            self.own_local(vt, format!("d_{}", p.name));
        }
        self.block(body, d + 3);
        let ends = matches!(
            body.stmts.last(),
            Some(Stmt::Return(..) | Stmt::Break(_) | Stmt::Continue(_))
        );
        self.pop_scope(d + 2, !ends);
        self.loops.pop();
        self.line(d + 1, "}");
        self.pop_scope(d + 1, true);
        self.line(d, "}");
    }

    /// `for T x in range(a, b)`: bounds once before the loop, the variable a fresh
    /// copy in every step (R11).
    fn for_range(&mut self, vars: &'a [Param], args: &'a [Expr], body: &'a Block, d: usize) {
        let (lo, hi) = match args {
            [n] => ("INT64_C(0)".to_string(), self.expr(n)),
            [a, b] => (self.expr(a), self.expr(b)),
            _ => return,
        };
        let (l, h, i) = (
            self.temp("int64_t".into(), "t"),
            self.temp("int64_t".into(), "t"),
            self.temp("int64_t".into(), "t"),
        );
        self.line(d, &format!("{l} = {lo};"));
        self.line(d, &format!("{h} = {hi};"));
        // a count, no list: one variable is the value, two are index and value
        self.line(d, &format!("for ({i} = {l}; {i} < {h}; {i}++) {{"));
        let (index, v) = match vars {
            [i, v] => (Some(i), v),
            _ => (None, &vars[0]),
        };
        if let Some(x) = index {
            self.line(d + 1, &format!("int64_t d_{} = {i} - {l};", x.name));
            self.line(d + 1, &format!("(void)d_{};", x.name));
        }
        self.line(d + 1, &format!("int64_t d_{} = {i};", v.name));
        self.line(d + 1, &format!("(void)d_{};", v.name));
        self.open_loop(self.scopes.len());
        self.block(body, d + 2);
        self.loops.pop();
        self.line(d, "}");
    }

    /// `for … in [try] io.lines()`: one line per step, read when the step starts (R11).
    fn for_lines(
        &mut self,
        vars: &'a [Param],
        tried: Option<Option<&'a TryOr>>,
        iter: &'a Expr,
        body: &'a Block,
        d: usize,
    ) {
        let io_err = self.io_err();
        let res = self
            .info
            .ress
            .iter()
            .position(|r| *r == (Ty::Str, io_err))
            .map_or(Ty::Err, |i| Ty::Res(i as u32));
        let n = self.uid;
        self.uid += 1;
        let (y, i, k) = (format!("y{n}"), format!("i{n}"), format!("k{n}"));
        let rt = self.c_ty(res);
        self.line(d, "{");
        self.line(d + 1, &format!("int {k} = 1;"));
        self.line(d + 1, &format!("for (int64_t {i} = 0; {k} >= 0; {i}++) {{"));
        self.line(d + 2, "dif_str l_; dif_ioerr ie_;");
        self.line(d + 2, &format!("(void){i};"));
        self.line(d + 2, &format!("{k} = dif_io_read_line(&l_, &ie_);"));
        self.line(d + 2, &format!("if ({k} == 0) break;"));
        self.line(d + 2, &format!("{rt} {y} = {{0}};"));
        self.line(
            d + 2,
            &format!(
                "if ({k} > 0) {{ {y}.ok = true; {y}.v = l_; }} else {{ {y}.e = {}(ie_); }}",
                self.helper(Helper::IoErr)
            ),
        );
        self.push_scope();
        self.open_loop(self.scopes.len() - 1);
        // the element is owned by the variable (or the failure leaves the function)
        let last = vars.len() - 1;
        if let Some(or) = tried {
            let leave = self.try_leave(res, &y, or, iter.pos);
            self.line(d + 2, &format!("if (!{y}.ok) {leave}"));
        }
        if vars.len() == 2 {
            self.line(
                d + 2,
                &format!(
                    "int64_t d_{} = {i}; (void)d_{};",
                    vars[0].name, vars[0].name
                ),
            );
        }
        let vt = self.ty_of(&vars[last].ty);
        let from = if tried.is_some() {
            format!("{y}.v")
        } else {
            y.clone()
        };
        self.line(
            d + 2,
            &format!(
                "{} d_{} = {from}; (void)d_{};",
                self.c_ty(vt),
                vars[last].name,
                vars[last].name
            ),
        );
        self.own_local(vt, format!("d_{}", vars[last].name));
        self.block(body, d + 3);
        let ends = matches!(
            body.stmts.last(),
            Some(Stmt::Return(..) | Stmt::Break(_) | Stmt::Continue(_))
        );
        self.pop_scope(d + 2, !ends);
        self.loops.pop();
        self.line(d + 1, "}");
        self.line(d, "}");
    }
}
