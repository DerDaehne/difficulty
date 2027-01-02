//! Compares the syntax trees before and after `dif fmt`. What differs must be another way to
//! write the same: this module knows the ways from the spec, not from the formatter.

use std::cell::RefCell;

use dif::ast::*;
use dif::diag::Pos;
use dif::lexer;

/// The tree of `src` as text without positions, parentheses and the forms that have two
/// spellings. With `types` also without `some(…)`, the enum of a variant and the order of fields,
/// which `dif fmt` changes only in a program without errors.
pub fn tree(src: &str, types: bool) -> String {
    let (toks, lexical) = lexer::lex(src);
    let (mut module, _) = dif::parser::parse(src, &toks, &lexical);
    let same = Same {
        types,
        bodies: RefCell::default(),
    };
    module.decls.iter_mut().for_each(|d| same.decl(d));
    without_positions(&format!("{:?}", module.decls))
}

fn without_positions(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    let place = |rest: &str| {
        let words = ["line: ", "end: ", "from: "];
        words.iter().filter_map(|w| rest.find(w)).min()
    };
    while let Some(at) = place(rest) {
        out.push_str(&rest[..at]);
        let end = rest[at..].find(" }").map_or(rest.len(), |k| at + k);
        rest = &rest[end..];
    }
    (out + rest).replace(", ", ",\n")
}

/// A body that may stand behind a `:` and in braces.
pub struct Body {
    /// The offset of its `:` or `{`.
    pub at: usize,
    /// `None`: at the end of the statement.
    pub end: Option<usize>,
    /// What stands in front of it in braces.
    pub word: &'static str,
}

/// The bodies of `src` in the order of their start. A call behind a `:` whose type decides
/// between a value and a statement is not among them.
pub fn bodies(src: &str) -> Vec<Body> {
    let (toks, lexical) = lexer::lex(src);
    let (mut module, _) = dif::parser::parse(src, &toks, &lexical);
    let same = Same {
        types: false,
        bodies: RefCell::default(),
    };
    module.decls.iter_mut().for_each(|d| same.decl(d));
    let mut found = same.bodies.into_inner();
    found.sort_by_key(|b| b.at);
    found
}

struct Same {
    types: bool,
    bodies: RefCell<Vec<Body>>,
}

fn without_type(bind: &mut Option<Bind>) {
    *bind = bind.take().filter(|b| b.name != "_");
    bind.iter_mut().for_each(|b| b.ty = None);
}

/// `{ switch x { case A: return 1 } }` of a function with a result is `: switch x { case A: 1 }`.
fn give_the_switch(body: &mut Block) {
    let [Stmt::Switch {
        subject,
        cases,
        default,
        pos,
    }] = &body.stmts[..]
    else {
        return;
    };
    let value = |b: &Block| match &b.stmts[..] {
        [Stmt::Return(Some(e), _)] => Some(ValueBlock {
            stmts: Vec::new(),
            value: Some(e.clone()),
            pos: b.pos,
        }),
        _ => None,
    };
    let case = |c: &Case| {
        value(&c.body).map(|body| Case {
            pats: c.pats.clone(),
            body,
            pos: c.pos,
        })
    };
    let given: Option<Vec<_>> = cases.iter().map(case).collect();
    let rest = default.as_ref().map(|(b, at)| value(b).map(|b| (b, *at)));
    let (Some(cases), false) = (given, matches!(rest, Some(None))) else {
        return;
    };
    let switch = ValueSwitch {
        subject: subject.clone(),
        cases,
        default: rest.flatten(),
    };
    let kind = ExprKind::SwitchExpr(Box::new(switch));
    body.stmts = vec![Stmt::Gives(Expr {
        kind,
        pos: *pos,
        end: 0,
    })];
}

impl Same {
    fn note(&self, pos: Pos, end: Option<u32>, word: &'static str) {
        self.bodies.borrow_mut().push(Body {
            at: pos.offset as usize,
            end: end.map(|e| e as usize),
            word,
        });
    }

    fn note_given(&self, b: &Block, is_literal: bool) {
        match &b.stmts[..] {
            [Stmt::Gives(e)] if matches!(e.kind, ExprKind::Call(..) | ExprKind::Try(..)) => {}
            [Stmt::Gives(e)] => self.note(b.pos, is_literal.then_some(e.end), "return "),
            [Stmt::Assign { value: e, .. } | Stmt::Discard(e, _)] => {
                self.note(b.pos, is_literal.then_some(e.end), "");
            }
            [Stmt::Return(Some(_), _)] if !is_literal => self.note(b.pos, None, "return "),
            _ => {}
        }
    }

    fn decl(&self, d: &mut Decl) {
        match d {
            Decl::Const(v) => self.expr(&mut v.value),
            Decl::Func(f) => {
                if f.ret.name == "void" {
                    self.note(f.body.pos, None, "");
                } else {
                    self.note_given(&f.body, false);
                }
                self.params(&mut f.params);
                self.body(&mut f.body);
                if !f.ret.name.starts_with("void") {
                    give_the_switch(&mut f.body);
                }
            }
            Decl::Struct(s) => {
                let defaults = s.fields.iter_mut().filter_map(|f| f.default.as_mut());
                defaults.for_each(|e| self.expr(e));
            }
            Decl::Test(t) => self.block(&mut t.body),
            Decl::Enum(_) | Decl::Use(_) => {}
        }
    }

    fn params(&self, params: &mut [Param]) {
        let defaults = params.iter_mut().filter_map(|p| p.default.as_mut());
        defaults.for_each(|e| self.expr(e));
    }

    /// `{ return x }` and `{ f() }` of a function or literal may stand behind a `:`.
    fn body(&self, b: &mut Block) {
        self.block(b);
        if let [s] = &mut b.stmts[..] {
            *s = match std::mem::replace(s, Stmt::Break(b.pos)) {
                Stmt::Return(Some(e), _) | Stmt::Call(e) => Stmt::Gives(e),
                s => s,
            };
        }
    }

    fn block(&self, b: &mut Block) {
        b.stmts.iter_mut().for_each(|s| self.stmt(s));
    }

    fn value_block(&self, b: &mut ValueBlock) {
        // `int a: a + 1` on a line of its own would be a declaration
        let value = b.value.as_ref();
        if let Some(e) = value.filter(|e| !matches!(e.kind, ExprKind::FuncLit(_))) {
            self.note(b.pos, Some(e.end), "");
        }
        b.stmts.iter_mut().for_each(|s| self.stmt(s));
        b.value.iter_mut().for_each(|e| self.expr(e));
    }

    fn case_value(&self, b: &mut ValueBlock) {
        b.stmts.iter_mut().for_each(|s| self.stmt(s));
        b.value.iter_mut().for_each(|e| self.expr(e));
    }

    fn stmt(&self, s: &mut Stmt) {
        match s {
            Stmt::Var(v) => self.expr(&mut v.value),
            Stmt::Assign { place, value, .. } => {
                self.expr(place);
                self.expr(value);
            }
            Stmt::If {
                branches,
                otherwise,
                ..
            } => {
                for (c, b) in branches {
                    self.note(b.pos, None, "");
                    self.expr(c);
                    self.block(b);
                }
                otherwise.iter_mut().for_each(|b| self.block(b));
            }
            Stmt::While { cond: e, body, .. } | Stmt::For { iter: e, body, .. } => {
                self.note(body.pos, None, "");
                self.expr(e);
                self.block(body);
            }
            Stmt::Switch {
                subject,
                cases,
                default,
                ..
            } => {
                self.expr(subject);
                for c in cases {
                    c.pats.iter_mut().for_each(|p| self.pattern(p));
                    self.block(&mut c.body);
                }
                default.iter_mut().for_each(|(b, _)| self.block(b));
            }
            Stmt::Return(Some(e), _) | Stmt::Gives(e) | Stmt::Call(e) | Stmt::Discard(e, _) => {
                self.expr(e);
            }
            Stmt::Defer(s, _) => self.stmt(s),
            Stmt::Return(None, _) | Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }

    fn pattern(&self, p: &mut Pattern) {
        match p {
            Pattern::Variant {
                ty,
                name,
                binds,
                pos,
            } => {
                binds.iter_mut().flatten().for_each(without_type);
                if self.types && could_be_variant(name) {
                    ty.clear();
                    if binds.is_none() {
                        *p = Pattern::Name(std::mem::take(name), *pos);
                    }
                }
            }
            Pattern::Result { bind, .. } => {
                bind.iter_mut().for_each(without_type);
            }
            Pattern::Inside { inner, .. } => self.pattern(inner),
            _ => {}
        }
    }

    fn expr(&self, e: &mut Expr) {
        self.inside(&mut e.kind);
        let kind = std::mem::replace(&mut e.kind, ExprKind::Missing);
        e.kind = match kind {
            ExprKind::Paren(x) => x.kind,
            ExprKind::SomeVal(x) if self.types => x.kind,
            ExprKind::Field(_, name) if self.types && could_be_variant(&name) => {
                ExprKind::Ident(name)
            }
            kind => kind,
        };
    }

    fn inside(&self, kind: &mut ExprKind) {
        match kind {
            ExprKind::Str(segs) => segs.iter_mut().for_each(|s| match s {
                StrSeg::Expr(e) | StrSeg::Fmt(e, _) => self.expr(e),
                StrSeg::Lit(_) => {}
            }),
            ExprKind::Unary(_, x)
            | ExprKind::Field(x, _)
            | ExprKind::Paren(x)
            | ExprKind::Named(_, x)
            | ExprKind::Mut(x)
            | ExprKind::SomeVal(x)
            | ExprKind::ErrVal(x)
            | ExprKind::OkVal(Some(x))
            | ExprKind::TypeApp(x, _) => self.expr(x),
            ExprKind::Binary(_, a, b, _) | ExprKind::Index(a, b, _) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Call(f, args) => {
                self.expr(f);
                args.iter_mut().for_each(|e| self.expr(e));
            }
            ExprKind::Chain(xs, _) | ExprKind::ListLit(xs) => {
                xs.iter_mut().for_each(|e| self.expr(e));
            }
            ExprKind::StructLit(_, fields) => {
                fields.iter_mut().for_each(|f| self.expr(&mut f.value));
                if self.types {
                    fields.sort_by(|a, b| a.name.cmp(&b.name));
                }
            }
            ExprKind::MapLit(entries) => entries.iter_mut().for_each(|(k, v)| {
                self.expr(k);
                self.expr(v);
            }),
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
                    self.case_value(&mut c.body);
                }
                s.default.iter_mut().for_each(|(b, _)| self.case_value(b));
            }
            ExprKind::Try(x, or) => {
                self.expr(x);
                or.iter_mut().for_each(|o| self.expr(&mut o.alt));
            }
            ExprKind::FuncLit(l) => {
                self.note_given(&l.body, true);
                self.params(&mut l.params);
                self.body(&mut l.body);
                l.alt = None;
            }
            _ => {}
        }
    }
}
