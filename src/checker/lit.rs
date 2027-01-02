//! Function literals, blocks and function-typed parameters (R26, with R6 and R13 of part 2d).
//! A literal is checked like a function body of its own; the names it uses from outside are
//! captured by value, so it never changes anything outside.

use super::*;

/// A function literal with a return type.
pub(crate) const LONG_LITERAL: &str = "R26.literal_return_type";

/// Most characters of a literal in a hint.
const MOST_SHOWN: usize = 80;

/// Where a literal stands, which decides where its return type can be written.
#[derive(Clone, Copy)]
pub(super) enum Spot<'a> {
    /// The value of the variable, which has this function type.
    Variable(&'a str, Ty),
    /// The argument of a `map` whose list is the value of the variable.
    MapInto(&'a str),
    /// The argument of a `map` whose list has a place without a type.
    Map,
    /// The place has its type from a declaration elsewhere.
    Fixed,
}

fn start_of(p: &Param) -> u32 {
    p.mut_pos.unwrap_or(p.ty.pos).offset
}

fn end_of(p: &Param) -> u32 {
    p.pos.offset + p.name.len() as u32
}

impl<'a> Checker<'a> {
    fn local_idx(&self, name: &str) -> Option<usize> {
        self.scopes
            .iter()
            .rposition(|s| s.iter().any(|l| l.name == name))
    }

    /// `name` (a local) is used: every open literal that lies inside its scope captures it.
    pub(super) fn capture(&mut self, name: &str, ty: Ty) {
        let Some(idx) = self.local_idx(name) else {
            return;
        };
        for f in &mut self.frames {
            if f.base > idx && !f.captured.iter().any(|c| c.0 == name) {
                f.captured.push((name.to_string(), ty));
            }
        }
    }

    pub(super) fn capture_self(&mut self, ty: Ty) {
        for f in &mut self.frames {
            if !f.captured.iter().any(|c| c.0 == "self") {
                f.captured.push(("self".to_string(), ty));
            }
        }
    }

    /// A method used in another way than a call: methods are not values (R26).
    pub(super) fn method_not_value(&mut self, name: &str, pos: Pos) {
        let msg = format!("`{name}` is a function and can only be called or passed as an argument");
        self.err("R26.function_not_value", pos, msg, None);
    }

    /// A change to `root` inside a literal: lost if `root` comes from outside it (R6).
    pub(super) fn lit_changed(&mut self, root: &str, pos: Pos) {
        let Some(fr) = self.frames.last() else {
            return;
        };
        let outside = root == "self" || self.local_idx(root).is_some_and(|i| i < fr.base);
        if !outside || fr.changed.iter().any(|r| r == root) {
            return;
        }
        if let Some(fr) = self.frames.last_mut() {
            fr.changed.push(root.to_string());
        }
        let msg = format!("the change to `{root}` is lost: `{root}` is a copy");
        let hint = "a function literal sees a copy; return the value or use a for loop";
        self.err("R6.lost_copy", pos, msg, Some(hint.to_string()));
    }

    /// `return` inside a literal: the value is the literal's, not the function's.
    pub(super) fn lit_ret(&mut self, want: Ty, value: Option<&'a Expr>, p: Pos) {
        self.note_first_return(value);
        let open = (self.frames.last_mut()).is_some_and(|fr| std::mem::take(&mut fr.ret_open));
        if let (true, Some(e)) = (open, value) {
            let (t, _) = self.rvalue(e);
            if let Some(fr) = self.frames.last_mut() {
                fr.ret = t;
            }
            return;
        }
        match value {
            None if !self.no_value(want) && want != Ty::Err => {
                let msg = format!(
                    "the literal returns {}; give `return` a value",
                    self.tn(want)
                );
                let hint = format!("return {}", self.zero(want));
                self.err("R8.return_needs_value", p, msg, Some(hint));
            }
            Some(e) if want == Ty::Void && !self.no_result(e) => {
                self.rvalue(e);
                self.err(
                    "R8.return_void_value",
                    e.pos,
                    "the literal returns nothing; remove the value",
                    None,
                );
            }
            Some(e) if want != Ty::Void => {
                self.at_site(want, e, Site::Return);
            }
            _ => {}
        }
    }

    fn note_first_return(&mut self, value: Option<&'a Expr>) {
        if let Some(fr) = self.frames.last_mut() {
            fr.first_return = fr.first_return.or(value);
        }
    }

    /// `bool(Item a) { … }` is `Item a { … }`; `value` is the first one it returns. The driver
    /// reports it, and keeps the fix where the program without the type means the same.
    fn note_long_literal(
        &mut self,
        e: &Expr,
        l: &FuncLit,
        (place, ret): (Ty, Ty),
        value: Option<&'a Expr>,
    ) {
        let at = e.pos.offset;
        let told = matches!(place, Ty::Func(i) if self.ftys[i as usize].0 == ret);
        self.own_values.extend(value.map(|v| (at, told, v)));
        let known = |h: &Diag| h.id == LONG_LITERAL && h.pos.offset == at;
        if l.ret.is_none() || self.hints.iter().any(known) {
            return;
        }
        let head = match (l.params.first(), l.params.last()) {
            (Some(first), Some(last)) => self.span(start_of(first), end_of(last)),
            _ => "()",
        };
        let before = l.params.first().map_or(l.body.pos.offset, start_of);
        let before = self.span(at, before);
        let written = before.rfind('(').map_or(before, |end| &before[..end]);
        let msg = format!(
            "this function literal names its return type `{written}`, but a literal never does"
        );
        let d = Diag::new(LONG_LITERAL, e.pos, msg)
            .hint(format!("write {}", self.short_literal(&flat(head), e, l)))
            .fix(at, l.body.pos.offset, format!("{head} "));
        self.hints.push(d);
    }

    /// The literal without its return type as `dif fmt` writes it; a long or nested body is `…`.
    fn short_literal(&self, head: &str, e: &Expr, l: &FuncLit) -> String {
        let gives = match l.body.stmts.as_slice() {
            [Stmt::Return(Some(e), _) | Stmt::Gives(e) | Stmt::Call(e)] => Some(e),
            _ => None,
        };
        let is_long = |h: &Diag, e: &Expr| {
            h.id == LONG_LITERAL && (e.pos.offset..e.end).contains(&h.pos.offset)
        };
        // the value behind a `:` goes on to the end of the line, a comma or a bracket
        let behind = self.src[self.off(e.end)..].trim_start_matches([' ', '\t', '\r']);
        let ends = ["//", ",", ")", "]", "}", "\n"];
        let is_last = behind.is_empty() || ends.iter().any(|e| behind.starts_with(e));
        let whole = gives
            .filter(|_| is_last)
            .filter(|e| !self.hints.iter().any(|h| is_long(h, e)))
            .map(|e| format!("{head}: {}", self.text(e)));
        whole
            .filter(|s| !s.contains('\n') && s.chars().count() <= MOST_SHOWN)
            .unwrap_or_else(|| format!("{head} {{ … }}"))
    }

    /// Without the return type of a literal only its value tells it: `some(x)` and `E.V` stay
    /// there, so that `dif fix` finds the type after `dif fmt` too.
    pub(super) fn keep_own_values(&mut self) {
        // an outer literal stands behind those inside it and may keep them
        for (at, told, value) in std::mem::take(&mut self.own_values).into_iter().rev() {
            if !told || self.untold_literals.contains(&at) {
                self.keep_some(value, true);
                self.keep_full_names(value);
            }
        }
    }

    /// Does the call just checked have an effect (R13)?
    pub(super) fn call_effect(&self, e: &Expr) -> bool {
        if self.call_lit.contains(&(e.pos.offset, e.end)) {
            return true;
        }
        match (&self.derived, self.last_callee) {
            (Some(d), Some(id)) => d[id].effect,
            (Some(_), None) => self.last_effect.unwrap_or(true),
            _ => false,
        }
    }

    /// Does the statement `e` pass a literal or a function with an effect?
    pub(super) fn lit_effect_in(&self, e: &Expr) -> bool {
        let inner = match &e.kind {
            ExprKind::Try(x, _) => x,
            _ => e,
        };
        self.call_lit.contains(&(inner.pos.offset, inner.end))
    }

    pub(super) fn convert_pure(&mut self, e: &'a Expr, name: &str, args: &'a [Expr]) -> (Ty, Val) {
        let r = self.convert(e, name, args);
        self.last_callee = None;
        self.last_effect = Some(false);
        r
    }

    /// `f(x)` for a function value `f`: a parameter, a variable, a field or an element (R26).
    pub(super) fn call_param(
        &mut self,
        e: &'a Expr,
        f: &'a Expr,
        name: &str,
        fi: u32,
        args: &'a [Expr],
    ) -> (Ty, Val) {
        // a parameter: its caller decides what it does; any other stored value has an effect
        let stored = !matches!(&f.kind, ExprKind::Ident(n)
            if self.local(n).is_some_and(|l| l.slot.is_some()));
        if matches!(f.kind, ExprKind::Ident(_)) {
            self.capture(name, Ty::Func(fi));
        }
        self.exprs.insert((f.pos.offset, f.end), Ty::Func(fi));
        let (ret, ps) = self.ftys[fi as usize].clone();
        let params = (ps.iter().enumerate())
            .map(|(j, &(t, m))| (t, m, format!("argument {}", j + 1)))
            .collect();
        let ok = self.args_to(e, name, params, None, args, Vec::new());
        self.answers_with(e, ret);
        self.last_callee = None;
        self.last_effect = Some(ret == Ty::Void);
        if stored {
            if let Some(id) = self.cur {
                self.facts[id].prints = true;
            }
        }
        if ok {
            (ret, Val::Runtime)
        } else {
            (Ty::Err, Val::Runtime)
        }
    }

    /// The function value that the name of a function stands for (R26).
    pub(super) fn named_fn_value(&mut self, name: &str) -> Option<Ty> {
        let &id = self.funcs.get(name)?;
        Some(self.fn_value_of(id))
    }

    /// The type of the function `id` as a value.
    pub(super) fn fn_value_of(&mut self, id: usize) -> Ty {
        // a function that is the default of an option may be called like one in the body
        if let Some(cur) = self.cur.or(self.option.map(|o| o.0)) {
            self.facts[cur].calls.push(id);
        }
        // the options take their defaults (R25)
        let arguments = self.fns[id].params.iter().zip(&self.fns[id].decl.params);
        let ps = (arguments.filter(|(_, p)| p.default.is_none()))
            .map(|(p, _)| p)
            .map(|p| (p.ty, p.is_mut))
            .collect();
        let r = self.fns[id].ret;
        self.func_ty(r, ps)
    }

    /// A variant constructor `E.V(…)` as a function value (R26).
    pub(super) fn ctor_value(&mut self, base: &Expr, m: &str) -> Option<Ty> {
        let eid = self.enum_of(base)?;
        self.ctor_of(eid, m)
    }

    /// The constructor of variant `m` of enum `eid` as a function value.
    pub(super) fn ctor_of(&mut self, eid: u32, m: &str) -> Option<Ty> {
        let fields = match &self.types[eid as usize].kind {
            Kind::Enum(vs) => vs.iter().find(|v| v.name == m).map(|v| v.fields.clone()),
            Kind::Struct(_) => None,
        };
        let ps = fields.filter(|f| !f.is_empty())?;
        let ps = ps.iter().map(|f| (f.0, false)).collect();
        Some(self.func_ty(Ty::Named(eid), ps))
    }

    fn is_type_name(&self, n: &str) -> bool {
        self.type_ids.contains_key(n)
            || self.typedef_tys.contains_key(n)
            || self.gen_types.contains_key(generics::base_of(n))
            || matches!(n, "int" | "bool" | "str" | "rune")
            || Num::from_name(n).is_some()
    }

    /// `Name() { … }` of a function, not a type, is the call `Name()` with a block after it,
    /// which is no argument (R26); any other expression is itself.
    pub(super) fn call_of(&self, e: &'a Expr) -> &'a Expr {
        match &e.kind {
            ExprKind::FuncLit(l) => match &l.alt {
                Some(alt) if !(l.ret.iter()).any(|r| self.is_type_name(&r.name)) => alt,
                _ => e,
            },
            _ => e,
        }
    }

    /// A literal that is not an argument: a value of its function type; or the call it is
    /// (`call_of`), at `place`.
    pub(super) fn func_lit_value(&mut self, e: &'a Expr, l: &'a FuncLit, place: Ty) -> (Ty, Val) {
        let call = self.call_of(e);
        if !std::ptr::eq(call, e) {
            self.place_ty = place;
            return self.expr(call);
        }
        if self.names_generic_fn(l) {
            self.block_argument(l.body.pos, e.end, None);
            return (Ty::Err, Val::Runtime);
        }
        let t = self.lit_body(e, l, place);
        (t, Val::Runtime)
    }

    /// `Name[T]() { … }` where `Name` is a generic function: a call with a block, not a literal
    /// of a type.
    fn names_generic_fn(&self, l: &FuncLit) -> bool {
        let base = (l.ret.as_ref()).and_then(|r| Some(r.name.split_once('[')?.0));
        base.is_some_and(|b| self.gen_funcs.contains_key(b))
    }

    /// Whether `e` is a function literal and not a call with a block after it.
    pub(super) fn is_literal(&self, e: &'a Expr) -> bool {
        matches!(self.call_of(e).kind, ExprKind::FuncLit(_))
    }

    /// `Name() { … }` as a statement, where `Name` is a type: the parser reports every literal
    /// that cannot be a call.
    pub(super) fn literal_statement(&mut self, e: &Expr) {
        let msg = format!("`{}` does nothing as a statement", self.text(e));
        let hint = "use the value: assign it, pass it to a function, or return it";
        self.err("S4.no_effect", e.pos, msg, Some(hint.into()));
    }

    /// A block after a call is not an argument (R26). With the call it follows, the call's
    /// arguments and the type of the parameter it stands for (`block_fills`), the fix is the
    /// function literal that does the same, when that type has no parameters and the literal
    /// can go last: not after a named argument.
    pub(super) fn block_argument(&mut self, at: Pos, end: u32, call: Option<(&Expr, &[Expr], Ty)>) {
        let msg = match call.map(|(call, ..)| &call.kind) {
            Some(ExprKind::Call(f, _)) => format!(
                "the block after the call of `{}` is not an argument",
                flat(self.text(f))
            ),
            _ => "this block after a call is not an argument".to_string(),
        };
        let mut d = Diag::new("R26.block_argument", at, msg);
        let mut hint = "pass a function literal: T x { … }".to_string();
        if let Some((call, args, pt)) = call {
            let parameterless = matches!(pt, Ty::Func(i) if self.ftys[i as usize].1.is_empty());
            let named = args
                .last()
                .is_some_and(|a| matches!(a.kind, ExprKind::Named(..)));
            if let (true, false, ExprKind::Call(f, _)) = (parameterless, named, &call.kind) {
                let close = call.end - 1;
                let before = self.span(call.pos.offset, close);
                // after a trailing comma the literal follows the white space that is there
                let sep = match (!args.is_empty(), before.trim_end().ends_with(',')) {
                    (false, _) => "",
                    (true, true) if before.ends_with([' ', '\t']) => "",
                    (true, true) => " ",
                    (true, false) => ", ",
                };
                // a type parameter may take its type from the literal
                let is_generic = self.calls_generic(call, f);
                let ty = match self.code_ty(pt) {
                    ty if is_generic && ty != "void()" => ty,
                    _ => "()".to_string(),
                };
                let (head, shown) = if before.contains('\n') {
                    let comma = if args.is_empty() { "" } else { ", " };
                    (format!("{}(…", self.text(f)), comma)
                } else {
                    (before.to_string(), sep)
                };
                hint = format!("pass a function literal: {head}{shown}{ty} {{ … }})");
                let text = format!("{sep}{ty} {})", self.span(at.offset, end));
                d = d.fix(close, end, text);
            }
        }
        self.block_diags.push(d.hint(hint));
    }

    /// Whether `call`, which calls `f`, chose type arguments: of a function or a variant.
    fn calls_generic(&self, call: &Expr, f: &Expr) -> bool {
        let of_variant = match &f.kind {
            ExprKind::Field(of, _) => self.enum_bases.contains_key(&(of.pos.offset, of.end)),
            _ => false,
        };
        of_variant || self.callees.contains_key(&(call.pos.offset, call.end))
    }

    /// An argument for a parameter of type `pt`: a literal, a block, the name of a function,
    /// a variant constructor or a function parameter when `pt` is a function type; anything
    /// else is an ordinary argument.
    pub(super) fn arg_value(&mut self, call: &'a Expr, pt: Ty, a: &'a Expr) {
        self.last_lit_effect = false;
        let mut effect = false;
        match &a.kind {
            ExprKind::FuncLit(l) => {
                let call = self.call_of(a);
                if !std::ptr::eq(call, a) {
                    self.at_place(pt, call, None);
                    return;
                }
                if self.names_generic_fn(l) {
                    self.block_argument(l.body.pos, a.end, None);
                    return;
                }
                let t = self.lit_body(a, l, pt);
                self.expect(pt, t, a);
                effect = self.last_lit_effect;
            }
            ExprKind::Ident(n) if matches!(pt, Ty::Func(_)) => {
                let ty = if let Some(t) = self.local(n).map(|l| l.ty) {
                    self.capture(n, t);
                    effect = true; // the caller of this function decides
                    matches!(t, Ty::Func(_)).then_some(t)
                } else if let Some(&id) = self.funcs.get(n.as_str()) {
                    effect = self.derived.as_ref().is_some_and(|d| d[id].effect);
                    self.named_fn_value(n)
                } else {
                    None
                };
                match ty {
                    Some(t) => {
                        self.exprs.insert((a.pos.offset, a.end), t);
                        self.expect(pt, t, a);
                    }
                    None => {
                        self.at_place(pt, a, None);
                    }
                }
            }
            ExprKind::Field(base, m) if matches!(pt, Ty::Func(_)) => {
                match self.ctor_value(base, m) {
                    Some(t) => {
                        self.exprs.insert((a.pos.offset, a.end), t);
                        self.expect(pt, t, a);
                    }
                    None => {
                        self.at_place(pt, a, None);
                        effect = true; // a stored value: the caller decides
                    }
                }
            }
            _ => {
                effect = matches!(pt, Ty::Func(_)); // a stored value: the caller decides
                self.at_place(pt, a, None);
            }
        }
        if effect {
            self.call_lit.insert((call.pos.offset, call.end));
        }
    }

    /// The place of the literal `lit`, whose type there is `place`.
    fn spot_of(&self, lit: &Expr, place: Ty) -> Spot<'a> {
        let is_lit = |x: &Expr| std::ptr::eq(x.without_parens(), lit);
        let declared = self.declaring.map(|v| (v, v.value.without_parens()));
        match declared {
            Some((v, value)) if std::ptr::eq(value, lit) => return Spot::Variable(&v.name, place),
            Some((v, value)) => {
                if let ExprKind::Call(f, args) = &value.kind {
                    let is_map = matches!(&f.kind, ExprKind::Field(_, m) if m == "map");
                    if is_map && matches!(&args[..], [a] if is_lit(a)) {
                        return Spot::MapInto(&v.name);
                    }
                }
            }
            None => {}
        }
        // only `map` checks a literal where no place tells a function type
        match place {
            Ty::Func(_) => Spot::Fixed,
            _ => Spot::Map,
        }
    }

    /// The body of a literal: its function type. A return type that is not written is that of
    /// the function type at `place`; without one the first value the body gives tells it.
    fn lit_body(&mut self, e: &'a Expr, l: &'a FuncLit, place: Ty) -> Ty {
        let told = match (self.preset_ret.take(), &l.ret, place) {
            (Some(r), ..) => Some(r),
            (None, Some(written), _) => Some(self.ty(written, true)),
            (None, None, Ty::Func(i)) => Some(self.ftys[i as usize].0),
            (None, None, _) => None,
        };
        let mut ps = Vec::new();
        for p in &l.params {
            ps.push((self.ty(&p.ty, false), p.mut_pos.is_some()));
        }
        let spot = self.spot_of(e, place);
        self.frames.push(LitFrame {
            spot,
            ret: told.unwrap_or(Ty::Void),
            ret_open: told.is_none(),
            first_return: None,
            base: self.scopes.len(),
            captured: Vec::new(),
            declared: Vec::new(),
            changed: Vec::new(),
            effect: false,
        });
        let ctx = std::mem::take(&mut self.ctx);
        let errors_before = self.diags.len();
        self.scopes.push(Vec::new());
        for (p, (t, _)) in l.params.iter().zip(&ps) {
            self.declare(&p.name, p.pos, *t, false, Val::Runtime, None);
        }
        let outer = std::mem::take(&mut self.returns);
        self.block(&l.body);
        self.write_hints(Site::Return);
        self.returns = outer;
        self.scopes.pop();
        self.ctx = ctx;
        let ret = self.frames.last().map_or(Ty::Err, |fr| fr.ret);
        let fty = self.func_ty(ret, ps);
        if !self.no_value(ret) && ret != Ty::Err && !terminates(&l.body, &self.complete) {
            let msg = "the literal does not return a value on every path";
            let hint = format!("end it with return, e.g. return {}", self.zero(ret));
            self.err("R8.missing_return", e.pos, msg, Some(hint));
        }
        let Some(fr) = self.frames.pop() else {
            return fty;
        };
        if self.derived.is_some() && self.diags.len() == errors_before {
            let escape: Vec<String> = (l.params.iter())
                .filter(|p| p.mut_pos.is_some())
                .map(|p| p.name.clone())
                .collect();
            for (place, pos) in self.lost_in(&l.body, &escape) {
                let root = place.split('.').next().unwrap_or("").to_string();
                if !fr.declared.contains(&root) {
                    continue; // a captured name: reported as a lost change already
                }
                let is_copy = |p: &Param| p.name == root && p.mut_pos.is_none();
                if l.params.iter().any(is_copy) {
                    let msg = format!("the change to `{place}` is lost: `{root}` is a copy");
                    self.err("R6.lost_copy", pos, msg, None);
                } else {
                    let msg = format!("`{place}` is changed but never read afterwards");
                    let hint = (self.lost_hints.get(&pos.offset).cloned())
                        .unwrap_or_else(|| "use the value, or remove the change".to_string());
                    self.err("R6.dead_change", pos, msg, Some(hint));
                }
            }
        }
        if self.derived.is_some() && self.diags.len() == errors_before && !self.in_copy(e) {
            self.note_long_literal(e, l, (place, ret), fr.first_return);
        }
        self.last_lit_effect = fr.effect;
        if fr.effect {
            if let Some(outer) = self.frames.last_mut() {
                outer.effect = true;
            }
        }
        let captures = fr.captured;
        self.lits
            .insert((e.pos.offset, e.end), LitInfo { ty: fty, captures });
        self.exprs.insert((e.pos.offset, e.end), fty);
        fty
    }
}

impl<'a> Checker<'a> {
    /// The one difference between a call with a block after it and the same call without the
    /// block (R26): the call lacks just its last parameter, `given` of `n` arguments, and that
    /// parameter has a function type (`func`). A function literal stands there, so the count
    /// is right, and neither the count nor a type the literal would tell is reported.
    pub(super) fn block_stands_for(&self, given: usize, n: usize, func: bool) -> bool {
        self.block_slot.is_some() && func && given + 1 == n
    }

    /// `block_stands_for` a last parameter of type `last`, which the fix of the block writes;
    /// an unknown type is no function type.
    pub(super) fn block_fills(&mut self, given: usize, n: usize, last: Option<Ty>) -> bool {
        let fills = self.block_stands_for(given, n, matches!(last, Some(Ty::Func(_))));
        if fills {
            self.block_slot = Some(last);
        }
        fills
    }
}

impl<'a> Checker<'a> {
    /// The argument of `map` that is neither a literal nor the name of a function: any
    /// value of a function type, whose result type gives that of the call.
    pub(super) fn map_value(&mut self, call: &'a Expr, el: Ty, a: &'a Expr) -> Ty {
        let found = match &a.kind {
            ExprKind::NoneVal => Err("none".to_string()),
            ExprKind::ErrVal(x) => {
                self.rvalue(x);
                Err("err(…)".to_string())
            }
            ExprKind::ListLit(v) if v.is_empty() => Err("[]".to_string()),
            ExprKind::SomeVal(x) => Ok((self.rvalue(x).0, Some(&**x))),
            _ => Ok((self.rvalue(a).0, None)),
        };
        // a stored value: the caller decides about the effect
        self.call_lit.insert((call.pos.offset, call.end));
        let (t, wrapped) = match found {
            Ok((Ty::Err, _)) => return Ty::Err,
            Ok(found) => found,
            Err(found) => return self.no_map_function(el, &found, a),
        };
        let shape = match t {
            Ty::Func(i) => Some(self.ftys[i as usize].clone()),
            _ => None,
        };
        let Some((ret, params)) = shape else {
            let found = match wrapped {
                Some(_) => {
                    let opt = self.opt(t);
                    self.tn(opt)
                }
                None => self.tn(t),
            };
            return self.no_map_function(el, &found, a);
        };
        let want = self.func_ty(ret, vec![(el, false)]);
        if let Some(x) = wrapped {
            let hint = (params == [(el, false)]).then(|| self.unwrap_hint(x));
            let got = self.opt(t);
            self.expect_or(hint, want, got, a);
            return Ty::Err;
        }
        if t != want {
            self.expect(want, t, a);
            return Ty::Err;
        }
        if ret == Ty::Void {
            self.map_needs_value(want, a);
            return Ty::Err;
        }
        self.list(ret)
    }

    /// The hint for `some(x)` where a function is expected and `x` is that function.
    pub(super) fn unwrap_hint(&self, x: &Expr) -> String {
        match x.kind {
            ExprKind::Ident(_) | ExprKind::Field(..) => format!("use {} directly", self.text(x)),
            _ => "remove `some(…)` around the function".to_string(),
        }
    }

    pub(super) fn map_needs_value(&mut self, found: Ty, a: &Expr) {
        let msg = format!(
            "`map` needs a literal that returns a value, found {}",
            self.tn(found)
        );
        let hint = "use a for loop to do something for each element".to_string();
        self.err("R8.map_needs_value", a.pos, msg, Some(hint));
    }

    fn no_map_function(&mut self, el: Ty, found: &str, a: &Expr) -> Ty {
        let msg = format!(
            "`map` needs a function that takes {}, found {found}",
            self.tn(el)
        );
        self.err("R8.type_mismatch", a.pos, msg, None);
        Ty::Err
    }
}
