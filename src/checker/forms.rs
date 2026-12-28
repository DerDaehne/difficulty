//! The canonical forms that need types (spec §0.3b): where `x` may stand for `some(x)`, and
//! struct literals whose fields may change places. Only `dif fmt` reads them.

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
    /// `some(x)` that has to stay, whatever its place.
    kept: HashSet<Span>,
    /// Struct literals that leave a field to its default, which may abort.
    defaulted: HashSet<Span>,
}

impl Forms {
    pub(super) fn without_kept(mut self) -> Self {
        let kept = std::mem::take(&mut self.kept);
        self.wrapped.retain(|at, _| !kept.contains(at));
        self
    }
}

fn span(e: &Expr) -> Span {
    (e.pos.offset, e.end)
}

impl<'a> Checker<'a> {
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
    fn has_no_effect(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Rune(_)
            | ExprKind::Bool(_)
            | ExprKind::Ident(_)
            | ExprKind::SelfRef
            | ExprKind::NoneVal
            | ExprKind::FuncLit(_) => true,
            ExprKind::Unary("-", x) => matches!(x.kind, ExprKind::Int(_) | ExprKind::Float(_)),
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
fn computes_ints(x: &Expr) -> bool {
    match &x.kind {
        ExprKind::Paren(x) => computes_ints(x),
        ExprKind::Unary("-", n) if matches!(n.kind, ExprKind::Int(1..)) => false,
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
        ExprKind::Int(_) => true,
        ExprKind::Paren(x) | ExprKind::Unary(_, x) => holds_int(x),
        ExprKind::Binary(_, l, r, _) => holds_int(l) || holds_int(r),
        _ => false,
    }
}
