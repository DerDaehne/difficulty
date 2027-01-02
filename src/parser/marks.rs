//! What the parser tells `dif fmt` about bodies: which of them may stand behind a `:`, and where
//! those behind a `:` end. The layout itself is in `fmt_forms` and `fmt`.

use super::*;

/// A body in `{ }` or behind a `:`; the mark is at the `{` or `:`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Body {
    pub kind: BodyKind,
    /// The offset of the first body of its `else` chain: its own if there is none.
    pub chain: u32,
    /// The offset where the header of the chain, function or literal starts.
    pub head: u32,
    /// Behind a `:`: the offset where the body ends.
    pub end: Option<u32>,
    pub fits: Fits,
    pub gives: Gives,
    /// On a line of its own the value would be read as a declaration: it never stands in braces.
    pub inline: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum BodyKind {
    /// Of `if`, `for` or `while`.
    Statement,
    /// A branch of `if` as a value.
    Branch,
    Function,
    /// A function literal without its return type.
    Literal,
    /// A function literal with its return type, or a block behind a call.
    OldLiteral,
}

/// What may stand behind a `:` instead of the braces.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Fits {
    No,
    Colon,
    /// A loop around a single `if`.
    ColonAroundIf,
}

/// Does the word `return` stand in front of the body when it is in braces?
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Gives {
    Statement,
    Value,
    /// Only the types tell whether this call gives the value.
    Unknown,
}

fn is_simple(s: &Stmt) -> bool {
    matches!(
        s,
        Stmt::Assign { .. }
            | Stmt::Call(_)
            | Stmt::Discard(..)
            | Stmt::Return(..)
            | Stmt::Break(_)
            | Stmt::Continue(_)
    )
}

fn single(b: &Block) -> Option<&Stmt> {
    match &b.stmts[..] {
        [s] => Some(s),
        _ => None,
    }
}

/// `int(int a) { … }`, which would be a declaration behind a `:`
fn is_old_literal(e: &Expr) -> bool {
    matches!(&e.kind, ExprKind::FuncLit(l) if l.ret.is_some())
}

/// `int a: a + 1`
fn is_short_literal(e: &Expr) -> bool {
    matches!(&e.kind, ExprKind::FuncLit(l) if l.ret.is_none())
}

/// The place of the `return` in a body that only returns a value, which may stand there alone.
fn returned_alone(b: &Block) -> Option<Pos> {
    match single(b)? {
        Stmt::Return(Some(v), at) if !is_old_literal(v) && !is_short_literal(v) => Some(*at),
        _ => None,
    }
}

/// Does `e` end with the last branch of an `if`, so that an `else` behind it is hard to read?
fn ends_with_branch(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::IfExpr(..) => true,
        ExprKind::Binary(_, _, x, _) | ExprKind::Unary(_, x) => ends_with_branch(x),
        ExprKind::SomeVal(x) | ExprKind::ErrVal(x) | ExprKind::Try(x, None) => ends_with_branch(x),
        ExprKind::Try(_, Some(or)) => ends_with_branch(&or.alt),
        ExprKind::FuncLit(l) => {
            matches!(single(&l.body), Some(Stmt::Gives(x)) if ends_with_branch(x))
        }
        _ => false,
    }
}

impl<'a> Parser<'a> {
    /// The end of the last token so far that is no line break.
    fn code_end(&self) -> u32 {
        let code = self.t[..self.i].iter().rev().find(|t| t.tok != Tok::Nl);
        code.map_or(0, |t| t.end)
    }

    fn behind_colon(&self, at: Pos) -> bool {
        self.text(at.offset, at.offset + 1) == ":"
    }

    fn mark_body(&mut self, at: Pos, head: u32, kind: BodyKind, fits: Fits, gives: Gives) {
        let end = self.behind_colon(at).then(|| self.code_end());
        let chain = at.offset;
        let body = Body {
            kind,
            chain,
            head,
            end,
            fits,
            gives,
            inline: false,
        };
        self.mark(at, Mark::Body(body));
    }

    /// The body of a loop, or of an `if` that has no `else`.
    pub(super) fn mark_statement(&mut self, body: &Block, head: u32, is_loop: bool) {
        let fits = match single(body) {
            Some(s) if is_simple(s) => Fits::Colon,
            Some(Stmt::If {
                branches,
                otherwise: None,
                ..
            }) if is_loop => match &branches[..] {
                [(_, b)] if single(b).is_some_and(is_simple) => Fits::ColonAroundIf,
                _ => Fits::No,
            },
            _ => Fits::No,
        };
        let kind = BodyKind::Statement;
        self.mark_body(body.pos, head, kind, fits, Gives::Statement);
    }

    /// The bodies of `if … else …`: they never stand behind a `:`.
    pub(super) fn mark_else_chain<'b>(
        &mut self,
        bodies: impl Iterator<Item = &'b Block>,
        head: u32,
    ) {
        let mut chain = None;
        for body in bodies {
            let kind = BodyKind::Statement;
            self.mark_body(body.pos, head, kind, Fits::No, Gives::Statement);
            let chain = *chain.get_or_insert(body.pos.offset);
            if let Some((_, Mark::Body(b))) = self.marks.last_mut() {
                b.chain = chain;
            }
        }
    }

    pub(super) fn mark_branches(
        &mut self,
        branches: &[(Expr, ValueBlock)],
        last: &ValueBlock,
        head: u32,
    ) {
        let chain = branches[0].1.pos.offset;
        for (k, b) in branches.iter().map(|b| &b.1).chain([last]).enumerate() {
            let end = self.branch_end(b);
            let is_last = k == branches.len();
            let open = |e: &Expr| !is_last && ends_with_branch(e);
            let fits = match (&b.stmts[..], &b.value) {
                ([], Some(v)) => !open(v) && !is_old_literal(v),
                ([Stmt::Return(Some(v), _)], None) => !open(v),
                ([Stmt::Break(_) | Stmt::Continue(_)], None) => true,
                _ => false,
            };
            let body = Body {
                kind: BodyKind::Branch,
                chain,
                head,
                end: end.filter(|_| self.behind_colon(b.pos)),
                fits: if fits { Fits::Colon } else { Fits::No },
                gives: Gives::Statement,
                inline: b.value.as_ref().is_some_and(is_short_literal),
            };
            self.mark(b.pos, Mark::Body(body));
        }
    }

    /// The end of a branch that is a single value or statement.
    fn branch_end(&self, b: &ValueBlock) -> Option<u32> {
        if let Some(v) = &b.value {
            return Some(v.end);
        }
        match b.stmts.last()? {
            Stmt::Return(Some(v), _) => Some(v.end),
            Stmt::Return(None, p) | Stmt::Break(p) | Stmt::Continue(p) => {
                let word = self.t.binary_search_by_key(&p.offset, |t| t.pos.offset);
                Some(self.t[word.ok()?].end)
            }
            _ => None,
        }
    }

    pub(super) fn mark_function(&mut self, body: &Block, ret: &TypeRef, head: u32) {
        let mixed = ret.name.starts_with("void|");
        let found = match single(body) {
            Some(s) if ret.name == "void" => {
                (is_simple(s) || matches!(s, Stmt::Switch { .. })).then_some(Gives::Statement)
            }
            Some(s @ (Stmt::Return(Some(_), _) | Stmt::Gives(_))) => self.given(s),
            Some(s) if mixed => self.given(s),
            Some(s) => self.mark_returned_switch(s).then_some(Gives::Value),
            _ => None,
        };
        self.mark_found(body.pos, head, BodyKind::Function, found);
    }

    /// `switch x { case A: return 1 … }`, where every case is one `return` with a value: the
    /// `switch` can give the value itself.
    fn mark_returned_switch(&mut self, s: &Stmt) -> bool {
        let Stmt::Switch {
            cases,
            default,
            pos,
            ..
        } = s
        else {
            return false;
        };
        let bodies = cases.iter().map(|c| &c.body);
        let bodies = bodies.chain(default.iter().map(|(body, _)| body));
        let Some(returns) = bodies.map(returned_alone).collect::<Option<Vec<Pos>>>() else {
            return false;
        };
        if returns.is_empty() {
            return false;
        }
        self.mark(*pos, Mark::Returned);
        for at in returns {
            self.mark(at, Mark::NeedlessReturn);
        }
        true
    }

    pub(super) fn mark_literal(&mut self, body: &Block, head: u32) {
        let found = single(body).and_then(|s| self.given(s));
        self.mark_found(body.pos, head, BodyKind::Literal, found);
    }

    pub(super) fn mark_old_literal(&mut self, at: Pos) {
        self.mark_body(
            at,
            at.offset,
            BodyKind::OldLiteral,
            Fits::No,
            Gives::Statement,
        );
    }

    fn mark_found(&mut self, at: Pos, head: u32, kind: BodyKind, found: Option<Gives>) {
        let fits = if found.is_some() {
            Fits::Colon
        } else {
            Fits::No
        };
        self.mark_body(at, head, kind, fits, found.unwrap_or(Gives::Statement));
    }

    /// What `s` is behind a `:` where a value or a statement may stand; `None` if it may not.
    fn given(&self, s: &Stmt) -> Option<Gives> {
        match s {
            Stmt::Gives(e) if matches!(e.kind, ExprKind::Call(..) | ExprKind::Try(..)) => {
                Some(Gives::Unknown)
            }
            Stmt::Gives(_) => Some(Gives::Value),
            Stmt::Return(Some(_), _) => Some(Gives::Value),
            Stmt::Assign { .. } | Stmt::Call(_) | Stmt::Discard(..) => Some(Gives::Statement),
            _ => None,
        }
    }

    /// The body of a case; `at` is its `:`. `single` tells that one line has room for it.
    fn mark_case(&mut self, at: Pos, single: bool, inline: bool) {
        let end = self.code_end();
        self.mark(
            at,
            Mark::Case {
                end,
                single,
                inline,
            },
        );
    }

    pub(super) fn mark_case_body(&mut self, at: Pos, body: &Block) {
        self.mark_case(at, single(body).is_some_and(is_simple), false);
    }

    pub(super) fn mark_case_value(&mut self, at: Pos, body: &ValueBlock) {
        let single = match (&body.stmts[..], &body.value) {
            ([], Some(v)) => !is_old_literal(v),
            ([s], None) => is_simple(s),
            _ => false,
        };
        let inline = body.value.as_ref().is_some_and(is_short_literal);
        self.mark_case(at, single, inline);
    }

    /// The parentheses of `some(x)` and `err(x)`, if `x` is all the word would take without them.
    pub(super) fn mark_word(&mut self, open: Pos, x: &Expr) {
        let whole = match &x.kind {
            ExprKind::Try(_, or) => or.is_none(),
            ExprKind::Int(..)
            | ExprKind::Float(_)
            | ExprKind::Rune(_)
            | ExprKind::Bool(_)
            | ExprKind::Str(_)
            | ExprKind::Ident(_)
            | ExprKind::Unary(..)
            | ExprKind::Call(..)
            | ExprKind::Index(..)
            | ExprKind::Field(..)
            | ExprKind::SelfRef
            | ExprKind::StructLit(..)
            | ExprKind::NoneVal
            | ExprKind::SomeVal(_)
            | ExprKind::ErrVal(_)
            | ExprKind::ListLit(_)
            | ExprKind::MapLit(_) => true,
            _ => false,
        };
        if whole {
            let header = self.header;
            self.mark(open, Mark::Word { header });
        }
    }
}
