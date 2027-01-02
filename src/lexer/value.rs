//! The value in the `{…}` of a string (spec §1.4): its tokens, and the messages where the braces
//! or the quotes are wrong.

use super::inner::{self, End};
use super::{Fmt, Lexer, Tok, Token};
use crate::diag::Pos;
use crate::parser::MAX_DEPTH;

impl Lexer<'_> {
    /// Lexes `{expr}` into its own token list (§1.4).
    pub(super) fn interpolation(&mut self) -> Option<(Vec<Token>, Option<Fmt>)> {
        let open = self.pos();
        self.adv();
        let (start, from) = (self.pos(), self.i);
        let end = match inner::end_of_value(&self.chars, from, self.depth) {
            End::Closed(end) => end,
            broken => {
                self.broken_value(open, broken);
                return None;
            }
        };
        let mut text = &self.src[self.chars[from].0..self.chars[end].0];
        self.adv_to(end + 1);
        if self.no_value(open, start, text) {
            return None;
        }
        let code = inner::code(text);
        let colon = format_colon(&code);
        // the earliest of `//`, `/*` and `:` wins: a comment start before any colon makes the
        // whole text an expression with a comment, not an expression with a format
        let comment = code
            .windows(2)
            .find(|w| matches!(w, [(a, '/'), (b, '/' | '*')] if a + 1 == *b));
        if comment.is_some_and(|c| colon.is_none_or(|k| c[0].0 < k)) {
            self.value_tokens(text, start);
            return None;
        }
        let fmt = colon.map(|k| removed_format(text, start, k));
        text = &text[..colon.unwrap_or(text.len())];
        if text.trim().is_empty() {
            self.err(
                "S1.empty_interp",
                open,
                "the `{}` in this string holds no value",
                Some("write \\{\\} for literal braces"),
            );
            return None;
        }
        let toks = self.value_tokens(text, start);
        if matches!(&toks[..], [only, end] if matches!(only.tok, Tok::Str(_)) && end.tok == Tok::Eof)
        {
            self.only_a_string(open, text.trim());
            return None;
        }
        Some((toks, fmt))
    }

    /// The tokens of the value `text` of a `{…}`, which starts at `start`.
    fn value_tokens(&mut self, text: &str, start: Pos) -> Vec<Token> {
        let mut sub = Lexer::new(text, start, true);
        sub.depth = self.depth + 1;
        sub.run();
        self.diags.extend(sub.diags);
        self.comments.extend(sub.comments);
        sub.toks
    }

    /// `{"…"}` is never needed, and `print("{", x, "}")` means the characters.
    fn only_a_string(&mut self, open: Pos, text: &str) {
        let msg = format!("this `{{…}}` holds only the string `{text}`, which needs no `{{…}}`");
        let hint = "write \\{ if you mean the character `{`";
        self.err("S1.interp_string", open, msg, Some(hint));
    }

    /// Reports `{{x}}` and `\"` in the value `text`.
    fn no_value(&mut self, open: Pos, start: Pos, text: &str) -> bool {
        let brace = text.trim_start();
        if is_escaped_string(brace) {
            self.only_a_string(open, brace);
            return true;
        }
        if brace.starts_with('{') {
            self.err(
                "S1.interp_forbidden",
                open,
                "`{{` opens a `{…}` in a string, whose value cannot begin with `{`",
                Some("write \\{ for the character `{`, or put the value into a variable first"),
            );
            return true;
        }
        let code = inner::code(text);
        let mut escaped = code
            .windows(2)
            .filter(|w| matches!(w, [(_, '\\'), (_, '"')]))
            .map(|w| w[0].0);
        let Some(first) = escaped.next() else {
            return false;
        };
        let at = Pos {
            col: start.col + text[..first].chars().count() as u32,
            offset: start.offset + first as u32,
            ..start
        };
        let last = escaped.next_back().unwrap_or(first) + 2;
        self.err(
            "S1.interp_escape",
            at,
            "a string inside the `{…}` of a string begins and ends with `\"`, not with `\\\"`",
            Some("remove the \\ in front of each \" between { and }"),
        );
        let fixed = text[first..last].replace("\\\"", "\"");
        self.fix_last(at.offset, start.offset + last as u32, fixed);
        true
    }

    /// Reports a `{…}` without an end and goes on where the string does.
    fn broken_value(&mut self, open: Pos, end: End) {
        match end {
            End::Closed(_) | End::Line => self.leave_the_line(),
            End::TooDeep => {
                let msg = format!("nesting is deeper than {MAX_DEPTH} levels");
                let hint = "move inner parts into functions or variables";
                self.err("S1.too_deep", open, msg, Some(hint));
                self.leave_the_line();
            }
            End::Raw(at) => self.in_value(
                at,
                "S1.interp_forbidden",
                "a raw string cannot stand inside the `{…}` of a string",
                "write it with \"…\", or put it into a variable first",
            ),
            End::Outer(at) | End::Inner(at) if self.string_ends_at(at) => self.open_brace(open, at),
            End::Outer(at) => self.in_value(
                at,
                "L5.string_in_value",
                "this `\"` ends the string, but its `{…}` is still open",
                "a string inside `{…}` needs a `\"` in front of it and one behind it",
            ),
            End::Inner(at) => self.in_value(
                at,
                "L5.string_in_value",
                "the string that starts here, inside `{…}`, is not closed",
                "add `\"` at its end, before the `}`",
            ),
        }
    }

    /// The caller reports the string, which is not closed on its line (L5).
    fn leave_the_line(&mut self) {
        let rest = inner::line_from(&self.chars, self.i).count();
        self.adv_to(self.i + rest);
    }

    fn string_ends_at(&self, at: usize) -> bool {
        let closed_later = inner::line_from(&self.chars, at).any(|c| c == '}');
        !closed_later || inner::string_ends_at(&self.chars, at)
    }

    /// An error at `at` in the value; the string goes on behind the next `}`.
    fn in_value(&mut self, at: usize, id: &'static str, msg: &str, hint: &str) {
        self.adv_to(at);
        self.err(id, self.pos(), msg, Some(hint));
        self.adv_to(inner::skip_to_brace(&self.chars, at + 1));
    }

    /// The string ends at the `"` at `at`; its `{` was meant as a character or never closed.
    fn open_brace(&mut self, open: Pos, at: usize) {
        self.adv_to(at);
        let brace = match self.in_a_block_of_this_line() {
            true => None,
            false => inner::unmatched_brace(&self.chars, at + 1),
        };
        if brace == Some(at + 1) {
            self.err(
                "L6.quote_before_brace",
                self.pos(),
                "this `\"` ends the string in front of the `}` of its `{…}`",
                Some("write the `\"` behind the `}`"),
            );
            let p = self.pos();
            self.fix_last(p.offset, p.offset + 2, "}\"");
        } else {
            self.err(
                "L6.brace_unclosed",
                open,
                "`{` in a string is not closed",
                Some("close it with `}`, or write \\{ for a literal brace"),
            );
        }
        if let Some(brace) = brace {
            // it belongs to the `{` in the string and would close a block around it
            self.adv_to(brace + 1);
            self.string_over = true;
        }
    }

    /// Is a `{` of the code open that stands on this line?
    fn in_a_block_of_this_line(&self) -> bool {
        let line = self
            .toks
            .iter()
            .rev()
            .take_while(|t| t.pos.line == self.line);
        let mut closed = 0;
        for t in line {
            match t.tok {
                Tok::Op("}") => closed += 1,
                Tok::Op("{") if closed == 0 => return true,
                Tok::Op("{") => closed -= 1,
                _ => {}
            }
        }
        false
    }
}

/// The format after the `:` at `colon`, which no longer exists, for the checker's message.
fn removed_format(text: &str, start: Pos, colon: usize) -> Fmt {
    Fmt {
        pos: Pos {
            col: start.col + text[..colon].chars().count() as u32,
            offset: start.offset + colon as u32,
            ..start
        },
        expr: text[..colon].trim().to_string(),
        spec: text[colon + 1..].to_string(),
        from: start.offset,
        to: start.offset + text.len() as u32,
    }
}

/// Is the value one string written `\"…\"`, or does it go on like a JSON text, `\"name\": 1`?
fn is_escaped_string(text: &str) -> bool {
    let inside = text.strip_prefix("\\\"");
    let behind = inside.and_then(|t| t.split_once("\\\"")).map(|(_, b)| b);
    behind.is_some_and(|b| b.trim().is_empty() || b.trim_start().starts_with([':', ',']))
}

/// The `:` that starts the removed format of an interpolation (§1.4): the first one outside
/// brackets, strings and rune literals, so `{f(':')}` and `{xs[i]}` are plain expressions.
fn format_colon(code: &[(usize, char)]) -> Option<usize> {
    let mut depth = 0i32;
    for &(i, c) in code {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ':' if depth == 0 => return Some(i),
            _ => {}
        }
    }
    None
}
