//! Lost changes (spec R6): a change to a place (`p`, `p.x`, `p.inner.y`: a root and
//! fields; an index stays with the indexed container) that no path reads before the
//! place is assigned anew or the function ends. A read of the place, a part of it or a
//! whole containing it counts. A backward liveness analysis over the structured syntax
//! tree; loops iterate to a fixpoint. A deferred call (R23) uses the places it changes on every
//! way out of its block, after the value that leaves there.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::ast::*;
use crate::diag::Pos;

type Set = BTreeSet<String>;

/// Roots a call changes, by the span of the call: `mut` arguments whose parameter the
/// callee changes, and the receiver of a method that changes `self`.
pub type CallChanges = HashMap<(u32, u32), Vec<(String, Pos)>>;

/// Expressions by start and end.
pub type Spans = HashSet<(u32, u32)>;

/// The first lost change of each place (a dotted path), in source order. `escape` holds the roots
/// that count as read when the function ends (`mut` parameters, `self`). A change
/// in `answers` (by offset) is made by a call and is lost only if nothing uses what the call did:
/// another place it changed, or its value if it gives one (`true`).
pub fn lost(
    body: &Block,
    changes: &CallChanges,
    once: &Spans,
    escape: &[String],
    answers: &HashMap<u32, bool>,
) -> Vec<(String, Pos)> {
    let mut l = Live::new(changes, once, escape);
    l.answers = Some(answers);
    let end = l.escape.clone();
    l.block(body, end);
    let mut first: Vec<(String, Pos)> = Vec::new();
    let unread = l.at_end.into_values().filter(|(_, _, read)| !read);
    l.lost.extend(unread.map(|(root, pos, _)| (root, pos)));
    for (root, pos) in l.lost {
        match first.iter_mut().find(|(r, _)| *r == root) {
            Some(f) if pos.offset < f.1.offset => f.1 = pos,
            Some(_) => {}
            None => first.push((root, pos)),
        }
    }
    first.sort_by_key(|(_, p)| p.offset);
    first
}

/// Last-use moves: the spans of the reads of a variable after which no path reads its root
/// before it is assigned anew or the function ends. The backend moves such a read instead of
/// copying it. A name that occurs twice in one expression is never moved (C leaves the order
/// of operands open), nor is anything in an expression with a literal or an `if`. The span of a
/// name in a pattern (`bind_span`) says that its `case` takes the parts out of the variable.
pub fn moves(body: &Block, changes: &CallChanges, once: &Spans, escape: &[String]) -> Spans {
    let mut l = Live::new(changes, once, escape);
    let end = l.escape.clone();
    l.block(body, end);
    l.last
        .into_iter()
        .filter_map(|(k, v)| v.then_some(k))
        .collect()
}

struct Live<'c> {
    /// Reads of a variable by span: true while every visit found it the last use.
    last: HashMap<(u32, u32), bool>,
    /// Names that occur once in the expression being visited.
    allowed: HashSet<String>,
    /// Nesting depth of expressions where nothing is moved.
    off: usize,
    changes: &'c CallChanges,
    /// The `try` in front of a loop that runs once, not for every element.
    once: &'c Spans,
    answers: Option<&'c HashMap<u32, bool>>,
    /// The call whose value `_ = …` drops.
    dropped: Option<(u32, u32)>,
    escape: Set,
    report: bool,
    lost: Vec<(String, Pos)>,
    /// Live sets after the innermost loops (for `break`) and at their heads (`continue`).
    exit: Vec<Set>,
    head: Vec<Set>,
    /// How many blocks were open around each of these loops.
    around: Vec<usize>,
    /// The deferred calls of the open blocks that are pending at this point, in source order.
    pending: Vec<Vec<Deferred>>,
    /// The changes of deferred calls by offset: place, position, and whether any way out of the
    /// block reads them.
    at_end: HashMap<u32, (String, Pos, bool)>,
}

/// What a deferred call does to variables when it runs.
#[derive(Clone)]
struct Deferred {
    changes: Vec<(String, Pos)>,
    /// The paths of the places it changes: it reads them too.
    reads: Vec<String>,
}

/// Stands for the name `b` of a pattern in the result of `moves`; no expression is empty.
pub fn bind_span(b: &Bind) -> (u32, u32) {
    (b.pos.offset, b.pos.offset)
}

/// The path of a place and whether an index cut it (`p.xs[i].f` is `p.xs`).
fn path(e: &Expr) -> Option<(String, bool)> {
    match &e.kind {
        ExprKind::Ident(n) => Some((n.clone(), false)),
        ExprKind::SelfRef => Some(("self".into(), false)),
        ExprKind::Field(b, f) => path(b).map(|(s, cut)| {
            if cut {
                (s, true)
            } else {
                (format!("{s}.{f}"), false)
            }
        }),
        ExprKind::Index(b, _, _) => path(b).map(|(s, _)| (s, true)),
        _ => None,
    }
}

/// Drop `p` and everything below it (`p.x`) from the set.
fn kill(live: &mut Set, p: &str) {
    let below = format!("{p}.");
    live.retain(|l| l != p && !l.starts_with(&below));
}

/// Is `c` read by a live path: the same, a part of it, or a whole containing it?
fn read(live: &Set, c: &str) -> bool {
    live.iter().any(|l| {
        l == c
            || l.strip_prefix(c).is_some_and(|r| r.starts_with('.'))
            || c.strip_prefix(l.as_str())
                .is_some_and(|r| r.starts_with('.'))
    })
}

impl<'c> Live<'c> {
    fn new(changes: &'c CallChanges, once: &'c Spans, escape: &[String]) -> Self {
        Live {
            changes,
            once,
            answers: None,
            dropped: None,
            escape: escape.iter().cloned().collect(),
            report: true,
            lost: Vec::new(),
            exit: Vec::new(),
            head: Vec::new(),
            around: Vec::new(),
            pending: Vec::new(),
            at_end: HashMap::new(),
            last: HashMap::new(),
            allowed: HashSet::new(),
            off: 0,
        }
    }

    /// An expression of its own (a statement, a condition): the names that occur once in it
    /// may be moved, unless it holds a literal or an `if`.
    fn top(&mut self, e: &Expr, extra: &[&Expr], live: Set) -> Set {
        self.top_with(e, extra, live, Self::expr)
    }

    fn top_with(
        &mut self,
        e: &Expr,
        extra: &[&Expr],
        live: Set,
        visit: fn(&mut Self, &Expr, Set) -> Set,
    ) -> Set {
        let mut counts = HashMap::new();
        // a `switch` that is the whole value runs in order, like the statement
        let whole = matches!(e.without_parens().kind, ExprKind::SwitchExpr(_));
        let mut off = has_complex(e) && !(whole && extra.is_empty());
        count(e, &mut counts);
        for x in extra {
            off |= has_complex(x);
            count(x, &mut counts);
        }
        let once = counts
            .into_iter()
            .filter_map(|(n, k)| (k == 1).then_some(n))
            .collect();
        let saved = std::mem::replace(&mut self.allowed, once);
        self.off += off as usize;
        let live = visit(self, e, live);
        self.off -= off as usize;
        self.allowed = saved;
        live
    }

    fn change(&mut self, place: &str, pos: Pos, live: &Set) {
        if self.report && !read(live, place) {
            self.lost.push((place.to_string(), pos));
        }
    }

    /// The changes of the call `e`, with `live` read after it.
    fn call_changes(&mut self, e: &Expr, live: &Set) {
        let span = (e.pos.offset, e.end);
        let Some(changes) = self.changes.get(&span) else {
            return;
        };
        let kept = self.dropped != Some(span);
        let another = changes.iter().any(|(place, _)| read(live, place));
        for (place, pos) in changes {
            let gives = self.answers.and_then(|a| a.get(&pos.offset));
            if !gives.is_some_and(|value| another || *value && kept) {
                self.change(place, *pos, live);
            }
        }
    }

    fn block(&mut self, b: &Block, live: Set) -> Set {
        self.stmts(&b.stmts, None, live)
    }

    /// A block: its statements, then its value if it has one, then its deferred calls.
    fn stmts(&mut self, stmts: &[Stmt], value: Option<&Expr>, mut live: Set) -> Set {
        let deferred = stmts.iter().filter_map(|s| match s {
            Stmt::Defer(call, _) => call.called().map(|e| self.deferred(e)),
            _ => None,
        });
        let deferred = deferred.collect();
        self.pending.push(deferred);
        let ends = matches!(
            stmts.last(),
            Some(Stmt::Return(..) | Stmt::Break(_) | Stmt::Continue(_))
        );
        if !ends {
            live = self.leave(self.pending.len() - 1, live);
        }
        if let Some(v) = value {
            live = self.top(v, &[], live);
        }
        for s in stmts.iter().rev() {
            live = self.stmt(s, live);
        }
        self.pending.pop();
        live
    }

    /// The places the call `e` changes: its receiver and its `mut` arguments.
    fn changed_places<'e>(&self, e: &'e Expr) -> Vec<&'e Expr> {
        let ExprKind::Call(f, args) = &e.kind else {
            return Vec::new();
        };
        let receiver = match &f.kind {
            ExprKind::Field(b, _) if self.changes_receiver(e) => Some(&**b),
            _ => None,
        };
        let arguments = args.iter().filter_map(|a| match &a.kind {
            ExprKind::Mut(x) => Some(&**x),
            _ => None,
        });
        receiver.into_iter().chain(arguments).collect()
    }

    /// The change of a receiver stands at the call itself, that of an argument at its `mut`.
    fn changes_receiver(&self, e: &Expr) -> bool {
        let changes = self.changes.get(&(e.pos.offset, e.end));
        changes.is_some_and(|c| c.iter().any(|(_, p)| p.offset == e.pos.offset))
    }

    fn deferred(&self, e: &Expr) -> Deferred {
        let changes = self.changes.get(&(e.pos.offset, e.end));
        let places = self.changed_places(e).into_iter();
        Deferred {
            changes: changes.cloned().unwrap_or_default(),
            reads: places.filter_map(|p| path(p).map(|(r, _)| r)).collect(),
        }
    }

    /// The live set before the pending calls of the open blocks from `depth` on run, if `live`
    /// is the one after them. The first call in the source runs last.
    fn leave(&mut self, depth: usize, mut live: Set) -> Set {
        for call in self.pending[depth..].concat() {
            for (place, pos) in call.changes.into_iter().filter(|_| self.report) {
                let read = read(&live, &place);
                self.at_end
                    .entry(pos.offset)
                    .or_insert((place, pos, false))
                    .2 |= read;
            }
            live.extend(call.reads);
        }
        live
    }

    /// The live set where the function is left with its value or error at hand.
    fn leave_function(&mut self) -> Set {
        self.leave(0, self.escape.clone())
    }

    /// A `defer` at its line: it reads the operands that are values and the indices of the
    /// places; the places themselves are used when the call runs (`leave`).
    fn defer(&mut self, e: &Expr, mut live: Set) -> Set {
        let ExprKind::Call(f, args) = &e.kind else {
            return live;
        };
        for a in args.iter().rev() {
            live = match &a.kind {
                ExprKind::Mut(x) => self.indices(x, live),
                _ => self.expr(a, live),
            };
        }
        match &f.kind {
            ExprKind::Field(b, _) if self.changes_receiver(e) => self.indices(b, live),
            ExprKind::Field(b, _) => self.expr(b, live),
            _ => self.expr(f, live),
        }
    }

    fn indices(&mut self, place: &Expr, mut live: Set) -> Set {
        for i in place_indices(place).into_iter().rev() {
            live = self.expr(i, live);
        }
        live
    }

    fn stmt(&mut self, s: &Stmt, mut live: Set) -> Set {
        match s {
            Stmt::Var(v) => {
                kill(&mut live, &v.name);
                self.top(&v.value, &[], live)
            }
            Stmt::Assign {
                place, op, value, ..
            } => {
                if let Some((r, cut)) = path(place) {
                    self.change(&r, place.pos, &live);
                    if !cut && *op == "=" {
                        kill(&mut live, &r);
                    }
                    if *op != "=" {
                        live.insert(r);
                    }
                }
                // the place is evaluated first, then the value; index expressions in the
                // place are read too (`xs[i][j] = v`)
                // (the root of a place that is not a plain name is used by the write, so the
                // value does not move it)
                let mut parts: Vec<&Expr> = Vec::new();
                if !matches!(place.kind, ExprKind::Ident(_)) {
                    parts.push(place);
                }
                live = self.top(value, &parts, live);
                self.indices(place, live)
            }
            Stmt::If {
                branches,
                otherwise,
                ..
            } => {
                let mut acc = match otherwise {
                    Some(o) => self.block(o, live.clone()),
                    None => live.clone(),
                };
                for (c, b) in branches.iter().rev() {
                    let inner = self.block(b, live.clone());
                    acc.extend(inner);
                    acc = self.top(c, &[], acc);
                }
                acc
            }
            Stmt::While { cond, body, .. } => {
                let exit = live;
                self.fixpoint(&exit, |l, head| {
                    let body_in = l.block(body, head.clone());
                    let mut h = exit.clone();
                    h.extend(body_in);
                    l.top(cond, &[], h)
                })
            }
            Stmt::For {
                vars, iter, body, ..
            } => {
                let exit = live;
                let each = !self.once.contains(&(iter.pos.offset, iter.end));
                let head = self.fixpoint(&exit, |l, head| {
                    let mut body_in = l.block(body, head.clone());
                    for v in vars {
                        kill(&mut body_in, &v.name);
                    }
                    let mut h = exit.clone();
                    h.extend(body_in);
                    if let (true, ExprKind::Try(_, or)) = (each, &iter.kind) {
                        // each step can leave the function with the error of its element
                        let end = l.leave_function();
                        if let Some(o) = or {
                            h.extend(l.top(&o.alt, &[], end.clone()));
                        }
                        h.extend(end);
                    }
                    h
                });
                self.top(iter, &[], head)
            }
            Stmt::Switch {
                subject,
                cases,
                default,
                ..
            } => {
                let other = match default {
                    Some((b, _)) => self.block(b, live.clone()),
                    None => live.clone(),
                };
                self.cases(subject, cases, other, &live, Self::block)
            }
            Stmt::Break(_) => self.leave_step(self.exit.last().cloned()),
            Stmt::Continue(_) => self.leave_step(self.head.last().cloned()),
            Stmt::Return(v, _) => {
                let end = self.leave_function();
                match v {
                    Some(e) => self.top(e, &[], end),
                    None => end,
                }
            }
            Stmt::Gives(e) => {
                let end = self.leave_function();
                self.top(e, &[], end)
            }
            Stmt::Call(e) => self.top(e, &[], live),
            Stmt::Discard(e, _) => {
                let call = e.without_parens();
                self.dropped = Some((call.pos.offset, call.end));
                self.top(e, &[], live)
            }
            Stmt::Defer(call, _) => {
                // on the ways out before this line the call is not pending yet
                self.pending.last_mut().map(Vec::pop);
                match call.called() {
                    Some(e) => self.top_with(e, &[], live, Self::defer),
                    None => live,
                }
            }
        }
    }

    /// The cases of a `switch`, then its head; `other` is live at the start of its `default`.
    fn cases<B>(
        &mut self,
        subject: &Expr,
        cases: &[Case<B>],
        other: Set,
        live: &Set,
        body: fn(&mut Self, &B, Set) -> Set,
    ) -> Set {
        let mut acc = other;
        for c in cases {
            let mut inner = body(self, &c.body, live.clone());
            let binds: Vec<&Bind> = c.pats.iter().flat_map(Pattern::binds).collect();
            self.hand_over(subject, &binds, &inner);
            for b in binds {
                kill(&mut inner, &b.name);
            }
            acc.extend(inner);
        }
        self.top(subject, &[], acc)
    }

    /// The names `binds` take their parts out of the variable `subject` if the case, where `live`
    /// is read, never reads it again.
    fn hand_over(&mut self, subject: &Expr, binds: &[&Bind], live: &Set) {
        let ExprKind::Ident(n) = &subject.without_parens().kind else {
            return;
        };
        if !self.report {
            return;
        }
        let last = self.off == 0 && !read(live, n);
        for b in binds {
            *self.last.entry(bind_span(b)).or_insert(true) &= last;
        }
    }

    /// `break` or `continue` to a place where `target` is live.
    fn leave_step(&mut self, target: Option<Set>) -> Set {
        let depth = self.around.last().copied().unwrap_or(0);
        self.leave(depth, target.unwrap_or_default())
    }

    /// Live set at the head of a loop: iterate silently until stable, then once more
    /// with reporting, so a change is judged with the final sets.
    fn fixpoint(&mut self, exit: &Set, step: impl Fn(&mut Self, &Set) -> Set) -> Set {
        let report = self.report;
        self.report = false;
        self.around.push(self.pending.len());
        let mut head = exit.clone();
        loop {
            self.exit.push(exit.clone());
            self.head.push(head.clone());
            let next = step(self, &head);
            self.exit.pop();
            self.head.pop();
            if next == head {
                break;
            }
            head = next;
        }
        self.report = report;
        self.exit.push(exit.clone());
        self.head.push(head.clone());
        let head = step(self, &head);
        self.exit.pop();
        self.head.pop();
        self.around.pop();
        head
    }

    fn expr(&mut self, e: &Expr, mut live: Set) -> Set {
        match &e.kind {
            ExprKind::Ident(_) | ExprKind::SelfRef | ExprKind::Field(..) | ExprKind::Index(..) => {
                self.place(e, live)
            }
            ExprKind::Call(f, args) => {
                self.call_changes(e, &live);
                for a in args.iter().rev() {
                    live = self.expr(a, live);
                }
                // a method call reads its whole receiver
                match &f.kind {
                    ExprKind::Field(b, _) => self.expr(b, live),
                    _ => self.expr(f, live),
                }
            }
            ExprKind::IfExpr(branches, last) => {
                let mut acc = self.value_block(last, live.clone());
                for (c, vb) in branches.iter().rev() {
                    let inner = self.value_block(vb, live.clone());
                    acc.extend(inner);
                    acc = self.expr(c, acc);
                }
                acc
            }
            ExprKind::SwitchExpr(s) => {
                let other = match &s.default {
                    Some((b, _)) => self.value_block(b, live.clone()),
                    None => Set::default(),
                };
                self.cases(&s.subject, &s.cases, other, &live, Self::value_block)
            }
            ExprKind::Str(segs) => {
                for s in segs.iter().rev() {
                    if let StrSeg::Expr(x) | StrSeg::Fmt(x, _) = s {
                        live = self.expr(x, live);
                    }
                }
                live
            }
            ExprKind::StructLit(_, inits) => {
                for i in inits.iter().rev() {
                    live = self.expr(&i.value, live);
                }
                live
            }
            ExprKind::ListLit(items) | ExprKind::Chain(items, _) => {
                for x in items.iter().rev() {
                    live = self.expr(x, live);
                }
                live
            }
            ExprKind::MapLit(entries) => {
                for (k, v) in entries.iter().rev() {
                    live = self.expr(v, live);
                    live = self.expr(k, live);
                }
                live
            }
            // what a literal reads is read at the call, where it takes its copy (R26)
            ExprKind::FuncLit(l) => {
                let report = std::mem::replace(&mut self.report, false);
                let escape = std::mem::take(&mut self.escape);
                let (exit, head) = (
                    std::mem::take(&mut self.exit),
                    std::mem::take(&mut self.head),
                );
                let around = std::mem::take(&mut self.around);
                let pending = std::mem::take(&mut self.pending);
                self.off += 1;
                let mut inner = self.block(&l.body, Set::new());
                self.off -= 1;
                (self.around, self.pending) = (around, pending);
                (self.report, self.escape, self.exit, self.head) = (report, escape, exit, head);
                for p in &l.params {
                    kill(&mut inner, &p.name);
                }
                live.extend(inner);
                live
            }
            ExprKind::Unary(_, x)
            | ExprKind::Paren(x)
            | ExprKind::Mut(x)
            | ExprKind::Named(_, x)
            | ExprKind::SomeVal(x)
            | ExprKind::ErrVal(x)
            | ExprKind::OkVal(Some(x)) => self.expr(x, live),
            // `try` may leave the function right after `x`: the escaping roots are read
            // there (like `return`); the `or` value is computed only on that path.
            ExprKind::Try(x, or) => {
                let mut after = live;
                let end = self.leave_function();
                after.extend(end.iter().cloned());
                if let Some(o) = or {
                    after.extend(self.expr(&o.alt, end));
                }
                self.expr(x, after)
            }
            ExprKind::Binary(_, l, r, _) => {
                let live = self.expr(r, live);
                self.expr(l, live)
            }
            _ => live,
        }
    }

    /// Reads a place: its indices left to right, then the variable it starts from; any other
    /// value it starts from comes before the indices (R29).
    fn place(&mut self, e: &Expr, live: Set) -> Set {
        let start = place_start(e);
        if matches!(start.kind, ExprKind::Ident(_) | ExprKind::SelfRef) {
            let live = self.access(e, "", live);
            return self.indices(e, live);
        }
        let live = self.indices(e, live);
        self.expr(start, live)
    }

    /// A field chain `p.a.b` reads the path `p.a.b`; an index reads the container (the suffix
    /// after it is dropped).
    fn access(&mut self, e: &Expr, suffix: &str, mut live: Set) -> Set {
        match &e.kind {
            ExprKind::Ident(n) => {
                if suffix.is_empty() && self.report {
                    let last = self.off == 0 && self.allowed.contains(n) && !read(&live, n);
                    *self.last.entry((e.pos.offset, e.end)).or_insert(true) &= last;
                }
                live.insert(format!("{n}{suffix}"));
            }
            ExprKind::SelfRef => {
                live.insert(format!("self{suffix}"));
            }
            ExprKind::Field(b, f) => return self.access(b, &format!(".{f}{suffix}"), live),
            ExprKind::Index(b, ..) | ExprKind::Paren(b) => return self.access(b, "", live),
            _ => unreachable!("a place starts from a variable"),
        }
        live
    }

    fn value_block(&mut self, vb: &ValueBlock, live: Set) -> Set {
        self.stmts(&vb.stmts, vb.value.as_ref(), live)
    }
}

/// Does `e` hold a function literal, or an `if` or `switch` as a value?
fn has_complex(e: &Expr) -> bool {
    let mut found = false;
    walk(e, &mut |x| {
        found |= matches!(
            x.kind,
            ExprKind::FuncLit(_) | ExprKind::IfExpr(..) | ExprKind::SwitchExpr(_)
        );
    });
    found
}

/// How often each name occurs in `e`.
fn count(e: &Expr, into: &mut HashMap<String, u32>) {
    walk(e, &mut |x| {
        if let ExprKind::Ident(n) = &x.kind {
            *into.entry(n.clone()).or_insert(0) += 1;
        }
    });
}

/// Does `e` name the variable `root`?
pub fn reads(e: &Expr, root: &str) -> bool {
    let mut found = false;
    walk(e, &mut |x| {
        found |= match &x.kind {
            ExprKind::Ident(n) => n == root,
            ExprKind::SelfRef => root == "self",
            _ => false,
        }
    });
    found
}

/// Every sub-expression of `e`; a literal or an `if` is visited itself, not inside.
pub fn walk(e: &Expr, f: &mut dyn FnMut(&Expr)) {
    f(e);
    match &e.kind {
        ExprKind::Unary(_, x)
        | ExprKind::Paren(x)
        | ExprKind::Mut(x)
        | ExprKind::Named(_, x)
        | ExprKind::SomeVal(x)
        | ExprKind::ErrVal(x)
        | ExprKind::OkVal(Some(x))
        | ExprKind::Field(x, _) => walk(x, f),
        ExprKind::Binary(_, l, r, _) | ExprKind::Index(l, r, _) => {
            walk(l, f);
            walk(r, f);
        }
        ExprKind::Call(g, args) => {
            walk(g, f);
            args.iter().for_each(|a| walk(a, f));
        }
        ExprKind::Try(x, or) => {
            walk(x, f);
            if let Some(o) = or {
                walk(&o.alt, f);
            }
        }
        ExprKind::Str(segs) => {
            for s in segs {
                if let StrSeg::Expr(x) | StrSeg::Fmt(x, _) = s {
                    walk(x, f);
                }
            }
        }
        ExprKind::StructLit(_, inits) => inits.iter().for_each(|i| walk(&i.value, f)),
        ExprKind::ListLit(items) | ExprKind::Chain(items, _) => {
            items.iter().for_each(|x| walk(x, f));
        }
        ExprKind::MapLit(entries) => {
            for (k, v) in entries {
                walk(k, f);
                walk(v, f);
            }
        }
        _ => {}
    }
}
