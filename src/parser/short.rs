//! The short forms: one idea behind most of them is that `:` means "gives". What is short
//! stands behind the `:`, what needs several lines in `{ }`.

use super::*;

/// The comparisons that may follow each other in one chain.
const RISING: [&str; 2] = ["<", "<="];
const FALLING: [&str; 2] = [">", ">="];

/// The message of `dif fmt` for a file with a short form at `at`.
pub(super) fn no_layout(at: Pos) -> Diag {
    let msg = "dif fmt has no layout for the short form here yet, so it leaves the file as it is";
    Diag::new("S1.fmt_short_form", at, msg)
}

/// Values.
impl<'a> Parser<'a> {
    /// Notes a form that `dif fmt` cannot lay out yet.
    pub(super) fn not_printed(&mut self, at: Pos) {
        self.unprinted.get_or_insert(at);
    }

    /// The value behind the name of a field: `name: value`, or the variable of the same name.
    pub(super) fn field_value(&mut self, name: &str, at: Pos) -> Option<Expr> {
        let alone = matches!(self.peek(), Tok::Op("," | "}") | Tok::Nl);
        if !alone {
            return self.expect_op(":").then(|| self.expr());
        }
        self.not_printed(at);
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
            self.not_printed(lhs.pos);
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
            Tok::Ident(_) | Tok::Int(_) | Tok::Float(_) | Tok::Str(_) | Tok::Rune(_) => true,
            Tok::Kw(k) => matches!(
                *k,
                "true" | "false" | "none" | "some" | "err" | "ok" | "self" | "try" | "if"
            ),
            Tok::Op("{") => !self.header,
            Tok::Op(o) => matches!(*o, "[" | "-" | "!" | "~"),
            _ => false,
        }
    }
}
