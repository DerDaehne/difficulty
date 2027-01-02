//! The short forms: one idea behind most of them is that `:` means "gives". What is short
//! stands behind the `:`, what needs several lines in `{ }`.

use super::*;

/// The comparisons that may follow each other in one chain.
const RISING: [&str; 2] = ["<", "<="];
const FALLING: [&str; 2] = [">", ">="];

/// Values.
impl<'a> Parser<'a> {
    /// The value behind the name of a field: `name: value`, or the variable of the same name.
    pub(super) fn field_value(&mut self, name: &str, at: Pos) -> Option<Expr> {
        let alone = matches!(self.peek(), Tok::Op("," | "}") | Tok::Nl);
        if !alone {
            let value = self.expect_op(":").then(|| self.expr())?;
            if matches!(&value.kind, ExprKind::Ident(n) if n == name) {
                self.mark(at, Mark::Field);
            }
            return Some(value);
        }
        Some(Expr {
            kind: ExprKind::Ident(name.to_string()),
            pos: at,
            end: self.last_end,
        })
    }

    /// `a <= b < c`: all comparisons go in one direction; anything else is one `S2` for the whole
    /// chain, with every pair joined by `&&`.
    pub(super) fn chain(&mut self, lhs: Expr, op: &'static str, rhs: Expr, opos: Pos) -> Expr {
        let ExprKind::Binary(first, a, b, first_pos) = lhs.kind else {
            return lhs;
        };
        let mut terms = vec![*a, *b, rhs];
        let mut ops = vec![(first, first_pos), (op, opos)];
        while let Tok::Op(o) = self.peek() {
            if !COMPARISONS.contains(o) {
                break;
            }
            ops.push((*o, self.pos()));
            self.bump();
            terms.push(self.binary(5));
        }
        let end = terms.last().map_or(lhs.end, |t| t.end);
        let one_way = |way: [&str; 2]| ops.iter().all(|(o, _)| way.contains(o));
        if one_way(RISING) || one_way(FALLING) {
            return Expr {
                kind: ExprKind::Chain(terms, ops),
                pos: lhs.pos,
                end,
            };
        }
        let whole = flat(self.text(lhs.pos.offset, end));
        let msg = if ops.iter().any(|(o, _)| matches!(*o, "==" | "!=")) {
            format!("`{whole}` chains `==` or `!=`, but these compare only two values")
        } else {
            format!("`{whole}` changes the direction: a chain only rises or only falls")
        };
        let pairs: Vec<String> = ops
            .iter()
            .zip(terms.windows(2))
            .map(|((o, _), t)| format!("{} {o} {}", self.expr_text(&t[0]), self.expr_text(&t[1])))
            .collect();
        let hint = format!("write {}", pairs.join(" && "));
        self.err("S2.chained_cmp", opos, msg, Some(hint));
        Expr {
            kind: ExprKind::Missing,
            pos: lhs.pos,
            end,
        }
    }

    /// The value behind `some` or `err`. Like `try` they take only the next one: an operator behind
    /// it never fits, so the parentheses are missing there.
    pub(super) fn word_operand(&mut self, word: &str, at: Pos) -> Expr {
        let first = self.unary();
        let min = match self.peek() {
            Tok::Op("<" | "<=" | ">" | ">=") => 4,
            Tok::Op(o) if level(o).is_some_and(|l| l > 4) => 5,
            _ => return first,
        };
        let taken = flat(self.expr_text(&first));
        let whole = self.operators(first, min);
        let text = self.expr_text(&whole);
        let fixed = format!("{word} ({text})");
        let msg = format!("`{word}` takes only `{taken}` here, not `{}`", flat(text));
        let d = Diag::new("S2.word_operand", at, msg)
            .hint(format!("write {}", flat(&fixed)))
            .fix(at.offset, whole.end, fixed);
        self.report(d);
        whole
    }

    /// Does a value stand behind `some`, `err` or `ok` here?
    pub(super) fn operand_follows(&self) -> bool {
        match self.peek() {
            Tok::Ident(_) | Tok::Int(..) | Tok::Float(_) | Tok::Str(_) | Tok::Rune(_) => true,
            Tok::Kw(k) => matches!(
                *k,
                "true"
                    | "false"
                    | "none"
                    | "some"
                    | "err"
                    | "ok"
                    | "self"
                    | "try"
                    | "if"
                    | "switch"
            ),
            Tok::Op("{") => !self.header,
            Tok::Op(o) => matches!(*o, "[" | "-" | "!" | "~"),
            _ => false,
        }
    }
}

/// Bodies behind a `:`.
impl<'a> Parser<'a> {
    /// `: statement` as the body of `if`, `for` or `while`, on the line of the header.
    pub(super) fn short_body(&mut self, what: &str, header_start: u32) -> Option<Block> {
        let at = self.pos();
        let head = self.text(header_start, self.last_end);
        self.second_colon(&named_head(what));
        if self.block_behind_colon(head) {
            return Some(self.block());
        }
        if what.starts_with("else") {
            let msg =
                format!("this `{what}` has a one-line body, but only a single `if` takes one");
            let hint = "with else, every body stands in braces: if … { … } else { … }";
            self.err("R3.else_one_line", at, msg, Some(hint.into()));
            return None;
        }
        self.bump(); // :
        let stmt = if matches!(what, "for" | "while") && self.is_kw("if") {
            self.if_behind_loop(what, head)?
        } else {
            let braces = format!("put the body in braces: {head} {{ … }}");
            self.short_statement(at, &named_head(what), braces)?
        };
        Some(Block {
            stmts: vec![stmt],
            pos: at,
        })
    }

    /// `if c: statement` behind the `:` of the loop `head`: the one statement with a body of its
    /// own that may stand there. It takes no second one.
    fn if_behind_loop(&mut self, what: &str, head: &str) -> Option<Stmt> {
        let pos = self.pos();
        self.bump(); // if
        let cond = self.head_expr();
        let inner = self.text(pos.offset, self.last_end);
        let braces = format!("put the body of the loop in braces: {head} {{ {inner} {{ … }}");
        let at = self.pos();
        let block = self.is_op(":") && *self.peek_n(1) == Tok::Op("{") && !self.map_at(1);
        if block || !self.is_op(":") {
            let found = describe(self.peek_n(usize::from(block)));
            let msg = format!(
                "expected `:` and one statement for this `if` behind the `:` of `{what}`, found {found}"
            );
            self.err("R3.if_behind_loop", at, msg, Some(format!("{braces} }}")));
            return None;
        }
        self.bump(); // :
        let stmt = self.short_statement(at, "`if`", format!("{braces} }}"))?;
        self.no_else_behind(format!("{braces} else {{ … }} }}"), None)?;
        let body = Block {
            stmts: vec![stmt],
            pos: at,
        };
        self.mark_statement(&body, pos.offset, false);
        Some(Stmt::If {
            branches: vec![(cond, body)],
            otherwise: None,
            pos,
        })
    }

    /// The one simple statement behind the `:` of `owner`; `hint` tells the way for more.
    fn short_statement(&mut self, colon: Pos, owner: &str, hint: String) -> Option<Stmt> {
        if matches!(self.peek(), Tok::Nl | Tok::Eof | Tok::Op("}")) {
            let msg = format!("nothing stands behind the `:` of {owner}");
            self.err("R3.colon_no_body", colon, msg, Some(hint));
            return None;
        }
        let compound = matches!(
            self.peek(),
            Tok::Kw("if" | "for" | "while" | "switch" | "else" | "const" | "defer" | "test")
        );
        if compound || self.decl_start() {
            let found = if compound {
                describe(self.peek())
            } else {
                "a declaration".to_string()
            };
            let what = match owner {
                "`for`" | "`while`" => "return, break, continue or a one-line if",
                "`case`" | "`default`" => "return or continue",
                "the function" => "return or a switch",
                _ => "return, break or continue",
            };
            let msg = format!(
                "{found} stands behind the `:` of {owner}, which takes only a call, an assignment, {what}"
            );
            self.err("R3.colon_statement", self.pos(), msg, Some(hint));
            return None;
        }
        self.stmt()
    }

    /// At the `:` of `owner`: a second one behind it is reported and left out.
    pub(super) fn second_colon(&mut self, owner: &str) {
        if !self.is_op(":") || *self.peek_n(1) != Tok::Op(":") {
            return;
        }
        let (at, end) = (self.tok(1).pos, self.tok(1).end);
        let msg = format!("a second `:` stands behind the `:` of {owner}");
        let d = Diag::new("R3.second_colon", at, msg)
            .hint("remove it")
            .fix(at.offset, end, "");
        self.report(d);
        self.bump();
    }

    /// At a `:` with a block behind it: reports the `:` and goes to the `{`. A `{` behind a `:`
    /// is a map, so only one that cannot be a map counts.
    pub(super) fn block_behind_colon(&mut self, head: &str) -> bool {
        if *self.peek_n(1) != Tok::Op("{") || self.map_at(1) {
            return false;
        }
        let at = self.pos();
        let brace = self.tok(1).pos.offset;
        let msg = "a `:` stands in front of this block, but a block follows its header directly";
        let d = Diag::new("R3.colon_before_block", at, msg)
            .hint(format!("{} {{ … }}", flat(head)))
            .fix(self.last_end, brace, " ");
        self.report(d);
        self.bump();
        true
    }

    /// Is the `{` at token `open` a map: `{}`, or a `:` behind its first key?
    fn map_at(&self, open: usize) -> bool {
        let mut k = open + 1;
        while *self.peek_n(k) == Tok::Nl {
            k += 1;
        }
        if *self.peek_n(k) == Tok::Op("}") {
            return true;
        }
        let key_word = matches!(
            self.peek_n(k),
            Tok::Kw("if" | "for" | "while" | "switch" | "return")
        );
        !key_word && self.key_ahead(k)
    }

    /// Does a `:` follow the value at token `k` on its line?
    fn key_ahead(&self, mut k: usize) -> bool {
        let mut depth = 0usize;
        loop {
            match self.peek_n(k) {
                Tok::Op(":") if depth == 0 => return true,
                Tok::Op("(" | "[" | "{") => depth += 1,
                Tok::Op(")" | "]" | "}") if depth == 0 => return false,
                Tok::Op(")" | "]" | "}") => depth -= 1,
                Tok::Nl | Tok::Eof => return false,
                _ => {}
            }
            k += 1;
        }
    }

    /// After `if c: statement`: an `else` behind it is an error; `hint` tells the way, and `colon`
    /// is where the `:` of an `if` stands that a fix may give braces.
    pub(super) fn no_else_behind(&mut self, hint: String, colon: Option<u32>) -> Option<()> {
        let next = usize::from(*self.peek() == Tok::Nl);
        if *self.peek_n(next) != Tok::Kw("else") {
            return Some(());
        }
        let at = self.tok(next).pos;
        let msg = "this `else` follows an `if` with a one-line body, which takes no else";
        let mut d = Diag::new("R3.else_one_line", at, msg).hint(hint);
        if let Some((from, to, text)) = colon.and_then(|colon| self.both_in_braces(colon, next)) {
            d = d.fix(from, to, text);
        }
        self.report(d);
        self.skip_nl();
        None
    }

    /// `: a() else: b()` as ` { a() } else { b() }`, where a simple statement stands behind the
    /// `else:` at token `k`.
    fn both_in_braces(&self, colon: u32, k: usize) -> Option<(u32, u32, String)> {
        if *self.peek_n(k + 1) != Tok::Op(":") {
            return None;
        }
        let first = k + 2;
        let last = self.simple_statement_end(first)?;
        let body = self.text(colon + 1, self.last_end).trim();
        let other = self.text(self.tok(first).pos.offset, self.tok(last).end);
        let text = format!(" {{ {body} }} else {{ {other} }}");
        Some((colon, self.tok(last).end, text))
    }

    /// The last token of the statement that starts at token `k` and ends with its line or block.
    fn simple_statement_end(&self, k: usize) -> Option<usize> {
        let mut depth = 0usize;
        for j in k.. {
            match self.peek_n(j) {
                Tok::Nl | Tok::Eof => return (j > k && depth == 0).then(|| j - 1),
                Tok::Op("}") if depth == 0 => return (j > k).then(|| j - 1),
                Tok::Op("(" | "[" | "{") => depth += 1,
                Tok::Op(")" | "]" | "}") => depth = depth.checked_sub(1)?,
                Tok::Kw("if" | "for" | "while" | "switch" | "else") if depth == 0 => return None,
                _ => {}
            }
        }
        None
    }

    /// `T f(…): value`, or `void f(…): statement`, where the statement may be a `switch`.
    pub(super) fn short_function(&mut self, ret: &TypeRef, header: u32) -> Option<Block> {
        let at = self.pos();
        let head = self.text(header, self.last_end);
        self.second_colon(&named_head("function"));
        if self.block_behind_colon(head) {
            return Some(self.block());
        }
        self.bump(); // :
        let owner = named_head("function");
        let stmt = if ret.name == "void" && self.is_kw("switch") {
            self.stmt()?
        } else if ret.name == "void" {
            self.short_statement(
                at,
                &owner,
                format!("put the body in braces: {head} {{ … }}"),
            )?
        } else if matches!(self.peek(), Tok::Nl | Tok::Eof | Tok::Op("}")) {
            let msg = format!("nothing stands behind the `:` of {owner}");
            let hint = format!(
                "write the value on the same line, or put the body in braces: {head} {{ … }}"
            );
            self.err("R3.colon_no_body", at, msg, Some(hint));
            return None;
        } else if self.is_kw("return") {
            return self.return_behind_colon(at);
        } else if ret.name.starts_with("void!") {
            self.gives()?
        } else {
            let value = self.expr();
            let pos = value.pos;
            Stmt::Return(Some(value), pos)
        };
        Some(Block {
            stmts: vec![stmt],
            pos: at,
        })
    }

    /// `: return x` where only the value belongs.
    pub(super) fn return_behind_colon(&mut self, colon: Pos) -> Option<Block> {
        let at = self.pos();
        self.bump();
        let from = self.pos().offset;
        let value = self.expr();
        let msg =
            "`return` stands behind this `:`, but the `:` already means that the value is returned";
        let d = Diag::new("R3.colon_return", at, msg)
            .hint(format!("write the value alone: {}", self.expr_text(&value)))
            .fix(at.offset, from, "");
        self.report(d);
        Some(Block {
            stmts: vec![Stmt::Return(Some(value), at)],
            pos: colon,
        })
    }

    /// What stands behind a `:` whose place decides between a value and a statement: an
    /// expression, an assignment or a discarded result.
    pub(super) fn gives(&mut self) -> Option<Stmt> {
        if matches!(self.peek(), Tok::Ident(w) if w == "_") && *self.peek_n(1) == Tok::Op("=") {
            return self.stmt();
        }
        let e = self.expr();
        match self.peek() {
            Tok::Op(o) if ASSIGN_OPS.contains(o) => {
                let (op, pos) = (*o, self.pos());
                self.bump();
                let value = self.expr();
                self.assignment(e, op, value, pos)
            }
            _ => Some(Stmt::Gives(e)),
        }
    }
}

/// Function literals without a return type (R26).
impl<'a> Parser<'a> {
    /// Is `T a, mut U b` or `()` here, with a `:` or a `{` behind it? A type and a name side by
    /// side are never a value, so nothing else can be meant.
    pub(super) fn short_lit_ahead(&self) -> bool {
        self.short_params_ahead(false)
    }

    /// `short_lit_ahead` where no declaration can stand: there `int x = 5: …` is a literal too,
    /// whose parameter has a default.
    pub(super) fn short_lit_in_value(&self) -> bool {
        self.short_params_ahead(true)
    }

    fn short_params_ahead(&self, defaults: bool) -> bool {
        if self.header {
            return false;
        }
        let body = |k: usize| match self.peek_n(k) {
            Tok::Op(":") => true,
            // `short_lit` reports a `{` on the next line
            Tok::Nl => *self.peek_n(k + 1) == Tok::Op("{"),
            Tok::Op("{") => true,
            _ => false,
        };
        if self.is_op("(") {
            return *self.peek_n(1) == Tok::Op(")") && body(2);
        }
        let mut k = 0;
        loop {
            let first = k == 0;
            k += usize::from(*self.peek_n(k) == Tok::Kw("mut"));
            // `T a, b: …`: the type of `b` is forgotten, `short_params` reports it
            let untyped = !first && matches!(self.peek_n(k), Tok::Ident(_));
            if untyped && body(k + 1) {
                return true;
            }
            if !matches!(self.peek_n(k), Tok::Ident(_) | Tok::Op("[" | "?" | "(")) {
                return false;
            }
            let Some(name) = self.type_end(k) else {
                return false;
            };
            if !matches!(self.peek_n(name), Tok::Ident(_)) {
                return false;
            }
            let has_default = defaults && *self.peek_n(name + 1) == Tok::Op("=");
            let end = match has_default {
                true => self.default_end(name + 2),
                false => name + 1,
            };
            match self.peek_n(end) {
                Tok::Op(",") => k = end + 1,
                Tok::Op(":") => return true,
                _ => return !has_default && body(end),
            }
        }
    }

    /// The token that ends the default from token `k` on, as far as it stands on one line: a `:`
    /// further on belongs to something else.
    fn default_end(&self, mut k: usize) -> usize {
        let line = self.tok(k).pos.line;
        let mut depth = 0;
        while self.tok(k).pos.line == line {
            match self.peek_n(k) {
                Tok::Op("(" | "[") => depth += 1,
                Tok::Op(")" | "]") if depth > 0 => depth -= 1,
                Tok::Op("," | ":") if depth == 0 => return k,
                Tok::Op("{" | ")" | "]") | Tok::Kw("if" | "switch") => return k,
                Tok::Nl | Tok::Semi | Tok::Eof => return k,
                _ => {}
            }
            k += 1;
        }
        k
    }

    /// At the `=` behind a parameter of `owner`, which has no options (R25): reported and read.
    pub(super) fn no_default(&mut self, owner: &str, hint: &str) {
        if !self.is_op("=") {
            return;
        }
        let at = self.pos();
        let parameter = flat(self.text(self.t[self.i - 1].pos.offset, self.last_end));
        let msg = format!("`{parameter}` has a default, but {owner} has no options");
        self.err("R25.no_options", at, msg, Some(hint.to_string()));
        self.bump();
        let header = std::mem::replace(&mut self.header, true);
        self.expr();
        self.header = header;
    }

    /// `no_default` for a function literal.
    pub(super) fn no_default_in_literal(&mut self) {
        let hint = "remove the default, or declare a function with a name";
        self.no_default("a function literal", hint);
    }

    pub(super) fn short_lit(&mut self) -> Expr {
        let p = self.pos();
        let params = self.short_params();
        let head = self.text(p.offset, self.last_end);
        let colon = self.is_op(":") && !self.block_behind_colon(head);
        let head_end = self.last_end;
        if !colon {
            self.skip_nl();
        }
        let at = self.pos();
        if !colon && self.text(head_end, at.offset).contains('\n') {
            let msg = "the `{` of this function literal is on the next line, but belongs behind its parameters";
            let d = Diag::new("R3.body_next_line", at, msg)
                .hint(format!("{head} {{"))
                .fix(head_end, at.offset, " ");
            self.report(d);
        }
        let body = if colon {
            self.short_lit_body(head)
        } else {
            self.block()
        };
        self.mark_literal(&body, p.offset);
        Expr {
            kind: ExprKind::FuncLit(Box::new(FuncLit {
                ret: None,
                params,
                body,
                alt: None,
            })),
            pos: p,
            end: self.last_end,
        }
    }

    /// `()` or `T a, mut U b`.
    fn short_params(&mut self) -> Vec<Param> {
        let mut params = Vec::new();
        if self.is_op("(") {
            self.bump();
            self.bump(); // )
            return params;
        }
        loop {
            let mut_pos = self.is_kw("mut").then(|| self.pos());
            if mut_pos.is_some() {
                self.bump();
            }
            let ty = match params.last() {
                Some(before) if matches!(self.peek_n(1), Tok::Op(":" | "{")) => {
                    self.param_without_type(before)
                }
                _ => self.type_ref(),
            };
            let Some((name, pos)) = self.name() else {
                return params;
            };
            self.no_default_in_literal();
            params.push(Param {
                ty,
                name,
                pos,
                mut_pos,
                default: None,
            });
            if !self.is_op(",") {
                return params;
            }
            self.bump();
        }
    }

    /// At the `b` of `T a, b: …`: reported, and read as if it had the type of `before`.
    fn param_without_type(&mut self, before: &Param) -> TypeRef {
        let at = self.pos();
        let name = self.text(at.offset, self.tok(0).end);
        let ty = self.written(&before.ty.name);
        let msg = format!("the parameter `{name}` of this function literal has no type");
        let hint = format!(
            "every parameter has its own: {ty} {}, {ty} {name}",
            before.name
        );
        self.err("R2.literal_param_type", at, msg, Some(hint));
        before.ty.clone()
    }

    /// The value, call or assignment behind the `:` of the literal `head`.
    fn short_lit_body(&mut self, head: &str) -> Block {
        self.second_colon(&format!("the function literal `{head}`"));
        let at = self.pos();
        self.bump(); // :
        if self.is_kw("return") {
            if let Some(block) = self.return_behind_colon(at) {
                return block;
            }
        }
        if matches!(
            self.peek(),
            Tok::Nl | Tok::Eof | Tok::Op("}" | ")" | "]" | ",")
        ) {
            let msg = format!("nothing stands behind the `:` of the function literal `{head}`");
            let hint =
                format!("write its value there, or its statements in braces: {head} {{ … }}");
            self.err("R3.colon_no_body", at, msg, Some(hint));
        }
        Block {
            stmts: self.gives().into_iter().collect(),
            pos: at,
        }
    }
}

impl<'a> Parser<'a> {
    /// `"{if c: a else: b}"`: in a string the first `:` starts a format, so the `if` has no
    /// value. Reported, and everything in the braces is skipped.
    pub(super) fn short_if_as_format(&mut self) -> bool {
        if !self.is_kw("if") {
            return false;
        }
        let msg =
            "the `:` of this `if` starts a format, because it stands in the `{…}` of a string";
        let hint = "put the `if` in parentheses: {(if …: … else: …)}";
        self.err("S1.interp_if", self.pos(), msg, Some(hint.into()));
        while *self.peek() != Tok::Eof {
            self.bump();
        }
        true
    }
}

/// `case X: value`, `switch` as a value, and `if c: a else: b` (R10, R15).
impl<'a> Parser<'a> {
    pub(super) fn switch_value(&mut self) -> Expr {
        let p = self.pos();
        let Some((subject, (cases, default))) = self.switch_parts(Self::case_value) else {
            return self.missing(p);
        };
        let switch = ValueSwitch {
            subject,
            cases,
            default,
        };
        Expr {
            kind: ExprKind::SwitchExpr(Box::new(switch)),
            pos: p,
            end: self.last_end,
        }
    }

    /// The statement on the line of `case …:`.
    pub(super) fn case_line(&mut self, word: &str, colon: Pos) -> Option<Block> {
        self.no_case_block(word)?;
        let hint = "break the line after the `:`".to_string();
        let stmt = self.short_statement(colon, &named_head(word), hint)?;
        self.case_line_ends(word)?;
        Some(Block {
            stmts: vec![stmt],
            pos: colon,
        })
    }

    /// What a case gives: the value on its line, or lines that end with it.
    fn case_value(&mut self, word: &str) -> Option<ValueBlock> {
        self.second_colon(&named_head(word));
        let pos = self.pos();
        let header = std::mem::replace(&mut self.header, false);
        let block = if *self.peek_n(1) == Tok::Nl {
            self.bump(); // :
            self.value_lines("case of switch", pos)
                .map(|(stmts, value)| ValueBlock { stmts, value, pos })
        } else {
            self.value_behind_colon(&named_head(word))
                .filter(|_| self.case_line_ends(word).is_some())
        };
        self.header = header;
        if let Some(body) = &block {
            self.mark_case_value(pos, body);
        }
        block
    }

    /// Reports a `{` behind `case …:` that is no map.
    fn no_case_block(&mut self, word: &str) -> Option<()> {
        if !self.is_op("{") || self.map_at(0) {
            return Some(());
        }
        let msg = format!("`{{` stands behind the `:` of `{word}`, but a case has no braces");
        let hint = "write its statements on the lines below, up to the next case";
        self.err("R3.case_next_line", self.pos(), msg, Some(hint.into()));
        None
    }

    /// After a case on one line comes the next case, not more of this one.
    fn case_line_ends(&mut self, word: &str) -> Option<()> {
        let on_line = *self.peek() != Tok::Nl;
        self.skip_nl();
        let next = matches!(
            self.peek(),
            Tok::Kw("case" | "default") | Tok::Op("}") | Tok::Eof
        );
        if next && (!on_line || self.is_op("}")) {
            return Some(());
        }
        let msg = format!(
            "{} follows a `{word}` that is complete on its line",
            describe(self.peek())
        );
        let hint = match next || on_line {
            true => "every case starts on a line of its own",
            false => "break the line after the `:` if the case has several lines",
        };
        self.err("R3.case_next_line", self.pos(), msg, Some(hint.into()));
        None
    }

    /// `: value` as a branch of `if`.
    pub(super) fn short_branch(&mut self) -> Option<ValueBlock> {
        self.second_colon("`if`");
        if self.block_behind_colon("if …") {
            return self.value_block();
        }
        self.value_behind_colon("`if`")
    }

    /// Does the last branch so far stand behind a `:`?
    pub(super) fn is_short(&self, branches: &[(Expr, ValueBlock)]) -> bool {
        let at = branches.last().map_or(0, |(_, b)| b.pos.offset);
        self.text(at, at + 1) == ":"
    }

    /// `if c: a else b`.
    pub(super) fn else_without_colon(&mut self) {
        let (at, found) = (self.pos(), describe(self.peek()));
        let value = self.expr();
        let msg = format!("expected `:` behind `else`, found {found}");
        let hint = format!("else: {}", self.expr_text(&value));
        self.err("R3.branch_expected_brace", at, msg, Some(hint));
    }

    /// `Name elif …` behind the `:` of an `if` looks like a declaration, but is a value and the
    /// `elif` behind it. `Type elif = …` declares a variable of that name.
    fn elif_behind_value(&self, owner: &str) -> bool {
        let name = self.type_len();
        owner == "`if`" && self.elif_at(name) && *self.peek_n(name + 1) != Tok::Op("=")
    }

    /// `: value`, or `: return x` and the like, which gives none.
    fn value_behind_colon(&mut self, owner: &str) -> Option<ValueBlock> {
        let pos = self.pos();
        self.bump(); // :
        if matches!(
            self.peek(),
            Tok::Nl | Tok::Eof | Tok::Kw("else") | Tok::Op("}" | ")" | "]" | ",")
        ) {
            let msg = "no value stands behind this `:`";
            let hint = "write the value on the same line";
            self.err("R3.colon_no_body", pos, msg, Some(hint.into()));
            return None;
        }
        if self.decl_start() && !self.short_lit_ahead() && !self.elif_behind_value(owner) {
            let msg =
                format!("a declaration stands behind the `:` of {owner}, which takes only a value");
            let hint = match owner {
                "`if`" => "put the lines in braces, with the value as the last: { … }",
                _ => "break the line after the `:` and end with the value",
            };
            self.err("R3.colon_declaration", self.pos(), msg, Some(hint.into()));
            return None;
        }
        let leaves = matches!(self.peek(), Tok::Kw("return" | "break" | "continue"));
        let (stmts, value) = match leaves {
            true => (vec![self.stmt()?], None),
            false => (Vec::new(), Some(self.expr())),
        };
        Some(ValueBlock { stmts, value, pos })
    }
}
