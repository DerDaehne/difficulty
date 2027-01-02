//! The canonical forms that need types (spec §0.3b): where `x` may stand for `some(x)`, and
//! struct literals whose fields may change places, and variants that need no enum. Only `dif fmt` reads them.

use super::*;

/// Byte offsets, start and end.
pub(crate) type Span = (u32, u32);

/// A struct literal whose fields stand in another order than in the declaration.
pub(crate) struct Unordered {
    /// `x: 1` as written, in source order.
    pub fields: Vec<Span>,
    /// The indices into `fields` in the order of the declaration.
    pub order: Vec<usize>,
}

#[derive(Default)]
pub struct Forms {
    /// The spans of `some(x)` at a target of type `?T`, each with that of its `x`.
    pub(crate) wrapped: BTreeMap<Span, Span>,
    /// By the span of the literal.
    pub(crate) unordered: BTreeMap<Span, Unordered>,
    /// Where `E.V` starts that may be `V`.
    pub(crate) full_names: BTreeSet<u32>,
    /// By the offset of a call behind the `:` of a body: does it give the value?
    pub(crate) gives: HashMap<u32, bool>,
    /// `some(x)` and `E.V` that have to stay, whatever their place.
    kept: HashSet<Span>,
    /// Struct literals that leave a field to its default, which may abort.
    defaulted: HashSet<Span>,
}

impl Forms {
    pub(super) fn without_kept(mut self) -> Self {
        let kept = std::mem::take(&mut self.kept);
        self.wrapped.retain(|at, _| !kept.contains(at));
        let names: HashSet<u32> = kept.iter().map(|at| at.0).collect();
        self.full_names.retain(|at| !names.contains(at));
        self
    }
}

fn span(e: &Expr) -> Span {
    (e.pos.offset, e.end)
}

/// `E` and `V` of `E.V` or `E.V(…)`.
fn full_name(e: &Expr) -> Option<(&Expr, &str)> {
    let name = match &e.kind {
        ExprKind::Call(f, _) => f,
        _ => e,
    };
    match &name.kind {
        ExprKind::Field(base, v) => Some((base, v)),
        _ => None,
    }
}

impl<'a> Checker<'a> {
    /// Notes the variant `E.V` at the place `want`, if `V` alone means the same there.
    pub(super) fn note_full_name(&mut self, want: Ty, e: &Expr) {
        let Some((base, name)) = full_name(e) else {
            return;
        };
        let known = self.enum_bases.get(&span(base)).copied();
        let written = known.or_else(|| self.enum_of(base));
        if written.is_some() && written == self.enum_at(want) && self.needs_no_enum(name) {
            self.forms.full_names.insert(base.pos.offset);
        }
    }

    /// The right side of `==`, whose place is the left one: see `names_a_variant`.
    pub(super) fn note_compared(&mut self, want: Ty, e: &Expr) {
        match &e.kind {
            ExprKind::Paren(x) | ExprKind::SomeVal(x) => self.note_compared(want, x),
            ExprKind::ListLit(items) => {
                if let Ty::List(i) = self.peeled(want) {
                    let element = self.lists[i as usize];
                    items.iter().for_each(|x| self.note_compared(element, x));
                }
            }
            _ => self.note_full_name(want, e),
        }
    }

    pub(super) fn note_full_pattern(&mut self, id: u32, over: Ty, name: &str, pos: Pos) {
        if self.enum_at(over) == Some(id) && self.needs_no_enum(name) {
            self.forms.full_names.insert(pos.offset);
        }
    }

    fn needs_no_enum(&self, variant: &str) -> bool {
        crate::ast::could_be_variant(variant)
            && self.other_meaning(variant).is_none()
            && !self.names_type_param(variant)
    }

    /// Is `name` a type parameter of the function being checked? The copy that stands for a
    /// generic declaration has lost their names, its source has them.
    fn names_type_param(&self, name: &str) -> bool {
        let Some(f) = self.cur.map(|id| self.fns[id].decl) else {
            return false;
        };
        let from = f.recv.as_ref().map_or(f.pos, |r| r.pos).offset;
        let head = self.span(from, f.body.pos.offset);
        let list = head.split_once('[').and_then(|(_, l)| l.split_once(']'));
        list.is_some_and(|(l, _)| {
            l.split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|w| w == name)
        })
    }

    pub(super) fn note_gives(&mut self, e: &Expr, value: bool) {
        self.forms.gives.insert(e.pos.offset, value);
    }

    /// Notes `some(x)`, which fits its place `want`, if `x` alone is the same value there.
    pub(super) fn note_some(&mut self, want: Ty, e: &Expr, x: &Expr) {
        let optional = match want {
            Ty::Res(i) => self.ress[i as usize].0,
            t => t,
        };
        let Ty::Opt(i) = optional else { return };
        let inner = self.opts[i as usize];
        // in `??T` and `?(T!E)` a plain `x` may mean another level
        let nested = matches!(inner, Ty::Opt(_) | Ty::Res(_));
        let other_number = self.has_float(inner) && computes_ints(x);
        if !nested && !other_number {
            self.forms.wrapped.insert(span(e), span(x));
        }
    }

    /// The type of `e` is read from `e` itself: `some(x)` in it stays. With `elements` that
    /// holds for the elements of a literal too.
    pub(super) fn keep_some(&mut self, e: &Expr, elements: bool) {
        match &e.kind {
            ExprKind::SomeVal(x) => {
                self.forms.kept.insert(span(e));
                self.keep_some(x, elements);
            }
            ExprKind::Paren(x) | ExprKind::Named(_, x) => self.keep_some(x, elements),
            ExprKind::IfExpr(branches, last) => {
                let blocks = branches.iter().map(|b| &b.1).chain([&**last]);
                for value in blocks.filter_map(|b| b.value.as_ref()) {
                    self.keep_some(value, elements);
                }
            }
            ExprKind::SwitchExpr(s) => {
                for value in s.blocks().filter_map(|b| b.value.as_ref()) {
                    self.keep_some(value, elements);
                }
            }
            ExprKind::ListLit(items) if elements => {
                items.iter().for_each(|x| self.keep_some(x, true));
            }
            ExprKind::MapLit(entries) if elements => {
                for (k, v) in entries {
                    self.keep_some(k, true);
                    self.keep_some(v, true);
                }
            }
            // `repeat(x, n)` hands its place on to `x`
            ExprKind::Call(f, args) if elements && is_name(f, "repeat") => {
                args.iter().take(1).for_each(|x| self.keep_some(x, true));
            }
            _ => {}
        }
    }

    /// `a` tells a type parameter: the variants in it need their enum for that, and a function
    /// literal its return type.
    pub(super) fn keep_full_names(&mut self, a: &Expr) {
        match &a.kind {
            ExprKind::Paren(x) | ExprKind::Named(_, x) => self.keep_full_names(x),
            ExprKind::SomeVal(x) | ExprKind::ErrVal(x) => self.keep_full_names(x),
            ExprKind::ListLit(items) => items.iter().for_each(|x| self.keep_full_names(x)),
            ExprKind::MapLit(entries) => {
                for (k, v) in entries {
                    self.keep_full_names(k);
                    self.keep_full_names(v);
                }
            }
            ExprKind::IfExpr(branches, last) => {
                let blocks = branches.iter().map(|b| &b.1).chain([&**last]);
                for value in blocks.filter_map(|b| b.value.as_ref()) {
                    self.keep_full_names(value);
                }
            }
            ExprKind::SwitchExpr(s) => {
                for value in s.blocks().filter_map(|b| b.value.as_ref()) {
                    self.keep_full_names(value);
                }
            }
            ExprKind::Call(f, args) if is_name(f, "repeat") => {
                args.iter().take(1).for_each(|x| self.keep_full_names(x));
            }
            ExprKind::FuncLit(_) => {
                self.untold_literals.insert(a.pos.offset);
            }
            _ => {
                if let Some((base, _)) = full_name(a) {
                    self.forms.kept.insert(span(base));
                }
            }
        }
    }

    fn has_float(&self, t: Ty) -> bool {
        match t {
            Ty::List(i) => self.has_float(self.lists[i as usize]),
            Ty::Map(i) => {
                let (k, v) = self.maps[i as usize];
                self.has_float(k) || self.has_float(v)
            }
            Ty::Opt(_) | Ty::Res(_) => self.inner(t).is_some_and(|t| self.has_float(t)),
            t => t.is_float(),
        }
    }

    /// Notes a literal without errors of a struct with these fields, if they stand in another
    /// order and it cannot matter.
    pub(super) fn note_order(&mut self, e: &Expr, declared: &[&str], inits: &[FieldInit]) {
        if inits.len() < declared.len() {
            self.forms.defaulted.insert(span(e));
        }
        let rank = |k: &usize| declared.iter().position(|f| *f == inits[*k].name);
        let mut order: Vec<usize> = (0..inits.len()).collect();
        if order.is_sorted_by_key(rank) {
            return;
        }
        order.sort_by_key(rank);
        if inits.iter().all(|i| self.has_no_effect(&i.value)) {
            let fields = inits.iter().map(|i| (i.pos.offset, i.value.end)).collect();
            self.forms
                .unordered
                .insert(span(e), Unordered { fields, order });
        }
    }

    /// Literals, names, fields and literals of them: they neither do anything nor abort.
    pub(super) fn has_no_effect(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Int(..)
            | ExprKind::Float(_)
            | ExprKind::Rune(_)
            | ExprKind::Bool(_)
            | ExprKind::Ident(_)
            | ExprKind::SelfRef
            | ExprKind::NoneVal
            | ExprKind::FuncLit(_) => true,
            ExprKind::Unary("-", x) => matches!(x.kind, ExprKind::Int(..) | ExprKind::Float(_)),
            ExprKind::Str(segs) => segs.iter().all(|s| match s {
                StrSeg::Lit(_) => true,
                StrSeg::Expr(x) | StrSeg::Fmt(x, _) => self.has_no_effect(x),
            }),
            ExprKind::Paren(x)
            | ExprKind::Field(x, _)
            | ExprKind::SomeVal(x)
            | ExprKind::ErrVal(x) => self.has_no_effect(x),
            ExprKind::ListLit(items) => items.iter().all(|x| self.has_no_effect(x)),
            ExprKind::MapLit(entries) => {
                (entries.iter()).all(|(k, v)| self.has_no_effect(k) && self.has_no_effect(v))
            }
            ExprKind::StructLit(_, inits) => {
                !self.forms.defaulted.contains(&span(e))
                    && inits.iter().all(|i| self.has_no_effect(&i.value))
            }
            _ => false,
        }
    }
}

fn is_name(e: &Expr, name: &str) -> bool {
    matches!(&e.kind, ExprKind::Ident(n) if n == name)
}

/// Does `x` hold a calculation of integer literals? In `some(1 / 2)` it is one of `int`, at a
/// place `?f64` one of `f64`.
pub(super) fn computes_ints(x: &Expr) -> bool {
    match &x.kind {
        ExprKind::Paren(x) => computes_ints(x),
        ExprKind::Unary("-", n) if matches!(n.kind, ExprKind::Int(1.., _)) => false,
        ExprKind::Unary(_, l) => lit_only(x) && holds_int(l),
        ExprKind::Binary(_, l, r, _) => lit_only(x) && (holds_int(l) || holds_int(r)),
        ExprKind::ListLit(items) => items.iter().any(computes_ints),
        ExprKind::MapLit(entries) => {
            (entries.iter()).any(|(k, v)| computes_ints(k) || computes_ints(v))
        }
        ExprKind::IfExpr(branches, last) => {
            let blocks = branches.iter().map(|b| &b.1).chain([&**last]);
            blocks.filter_map(|b| b.value.as_ref()).any(computes_ints)
        }
        ExprKind::SwitchExpr(s) => (s.blocks())
            .filter_map(|b| b.value.as_ref())
            .any(computes_ints),
        _ => false,
    }
}

fn holds_int(x: &Expr) -> bool {
    match &x.kind {
        ExprKind::Int(..) => true,
        ExprKind::Paren(x) | ExprKind::Unary(_, x) => holds_int(x),
        ExprKind::Binary(_, l, r, _) => holds_int(l) || holds_int(r),
        _ => false,
    }
}
