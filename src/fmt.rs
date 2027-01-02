//! `dif fmt` (spec §0): the one layout of a source file. It works on the tokens and comments
//! and copies the text of each from the source. `fmt_forms` settles first which of them the
//! canonical forms leave out or add and where lines must break; other line breaks stay where the
//! author put them. Only the length of a short `else` chain or block on one line is judged here.

use std::collections::HashMap;

use crate::fmt_forms::{self, Item};
use crate::lexer::{Tok, Token};
use crate::parser::Mark;

/// The longest line, in characters, that a block may stand on with its head; a tab counts as one.
const SHORT_LINE: usize = 100;

/// The text of `src` in its layout. `toks` are the tokens of `src`, which must parse, and
/// `marks` what the parser found in them.
pub(crate) fn format(src: &str, toks: &[Token], marks: &HashMap<u32, Mark>) -> String {
    let items = fmt_forms::canonical(src, toks, marks);
    let mut layout = Layout::new();
    layout.items(&items);
    render(&layout.lines)
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Statements, or the fields of a `struct` declaration.
    Block,
    Switch,
    /// The variants of an `enum` declaration.
    Variants,
    /// What commas separate: `(…)`, `[…]`, a struct or map literal.
    Values,
}

/// An open bracket; the outermost one is the file. Levels count tabs.
#[derive(Clone)]
struct Frame {
    kind: Kind,
    /// Level of a line that starts with the closing bracket.
    close: usize,
    /// Level of a line that starts a statement or value.
    inner: usize,
    /// Level of the line on which the current statement or value starts.
    element: usize,
    /// The block that a word like `if` announces.
    head: Option<Head>,
    /// `[]` or `map[K]`: the element type follows.
    of_type: bool,
}

#[derive(Clone, Copy)]
struct Head {
    kind: Kind,
    /// Level of the line of the word.
    level: usize,
    /// The number of lines and the bytes of the last one behind the word.
    word_end: (usize, usize),
}

/// What the previous token means for the next one.
#[derive(Clone, Copy, PartialEq)]
enum Before {
    /// A statement ended, or nothing was written yet.
    Start,
    /// The end of a value or of a type.
    Value,
    /// `[]` or `map[K]`.
    ListOf,
    /// A sign, `?` or the `|` of `T|E`: the next token follows without a space.
    Sign,
    Other,
}

#[derive(Default)]
struct Line<'a> {
    level: usize,
    blank_above: bool,
    code: String,
    comment: &'a str,
}

struct Layout<'a> {
    lines: Vec<Line<'a>>,
    frames: Vec<Frame>,
    last: Option<&'a str>,
    before: Before,
    /// The last line opened a bracket at its end.
    opened: bool,
    /// Level of the line with the `(` that was closed last.
    closed: usize,
    /// The items that a `:` instead of braces leaves out.
    left_out: Vec<usize>,
}

/// What a bracket opens and the level of its closing line, see `Layout::opening`.
type Opening = Option<(Kind, Option<usize>)>;

const OPENERS: [&str; 3] = ["(", "[", "{"];
const CLOSERS: [&str; 3] = [")", "]", "}"];

/// Words with a value behind them.
const WORDS: [&str; 3] = ["ok", "err", "some"];

/// Words that end a value or a type; behind the others stands a space.
const VALUE_WORDS: [&str; 8] = ["true", "false", "none", "self", "void", "ok", "err", "some"];

impl<'a> Layout<'a> {
    fn new() -> Self {
        let file = Frame {
            kind: Kind::Block,
            close: 0,
            inner: 0,
            element: 0,
            head: None,
            of_type: false,
        };
        Layout {
            lines: Vec::new(),
            frames: vec![file],
            last: None,
            before: Before::Start,
            opened: false,
            closed: 0,
            left_out: Vec::new(),
        }
    }

    fn frame(&mut self) -> &mut Frame {
        self.frames.last_mut().expect("the file is never closed")
    }

    fn level(&self) -> usize {
        self.lines.last().map_or(0, |l| l.level)
    }

    fn last_is(&self, ops: &[&str]) -> bool {
        self.last.is_some_and(|l| ops.contains(&l))
    }

    fn items(&mut self, items: &[Item<'a>]) {
        // the token behind the item, for comments
        let mut next = 0;
        let mut k = 0;
        while k < items.len() {
            next = next.max(k + 1);
            while items[k].is_comment() && items.get(next).is_some_and(Item::is_comment) {
                next += 1;
            }
            let short = items[k].short_until;
            match short.and_then(|until| self.short_chain(items, k, until)) {
                Some(last) => k = last,
                None if items[k].colon.is_some_and(|c| c.always) => self.colon(items, k),
                None if self.left_out.contains(&k) => {}
                // every branch spans lines, the chains inside are judged there
                None => self.item(&items[k], items[k].breaks, items.get(next)),
            }
            k += 1;
        }
    }

    /// Writes the `{` at `k` as `:`.
    fn colon(&mut self, items: &[Item<'a>], k: usize) {
        let Some(colon) = items[k].colon else {
            return;
        };
        self.left_out.push(colon.close);
        if colon.returns {
            self.left_out.push(k + 1);
        }
        if let Some(head) = self.frame().head.take() {
            self.closed = head.level;
        }
        self.code().push(':');
        self.before = Before::Other;
        self.last = Some(":");
    }

    fn item(&mut self, item: &Item<'a>, breaks: usize, next: Option<&Item>) {
        if item.after_nl {
            self.before = Before::Start;
        }
        match item.tok {
            Some(tok) => self.token(tok, item, breaks),
            None => self.comment(item, next),
        }
    }

    /// Lays out the chain or case from its `{` or `:` at `open` to `until` on one line if its
    /// header stands on one line and the whole is short enough then, and returns the last item
    /// it laid out. The line is counted up to where it breaks next; a second chain on it is
    /// judged after this one.
    fn short_chain(&mut self, items: &[Item<'a>], open: usize, until: usize) -> Option<usize> {
        if self
            .frame()
            .head
            .is_some_and(|h| self.spans_lines_since(h.word_end))
        {
            return None;
        }
        let start = self.code().len();
        let saved = (self.frames.clone(), self.last, self.before);
        let levels = (self.opened, self.closed, self.left_out.len());
        let joins = |k: usize| (items.get(k)).is_some_and(|i| i.breaks == 0 && !i.is_comment());
        let mut next = open;
        // a line with more bytes is too long in any case: a character has at most four
        while self.code().len() - start <= 4 * SHORT_LINE
            && (next <= until || joins(next) && !items[next].is_judged())
        {
            match items[next].colon {
                _ if self.left_out.contains(&next) => {}
                Some(_) => self.colon(items, next),
                None => self.item(&items[next], 0, None),
            }
            next += 1;
        }
        // the next chain begins with ` {` if it does not fit
        let more = if joins(next) { 2 } else { 0 };
        let always = items[open].colon.is_some_and(|c| c.always);
        if always || self.width_around(start) + more <= SHORT_LINE {
            return Some(next - 1);
        }
        (self.frames, self.last, self.before) = saved;
        (self.opened, self.closed) = (levels.0, levels.1);
        self.left_out.truncate(levels.2);
        self.code().truncate(start);
        None
    }

    /// The characters of the last line of code, of a raw string only the part on the line that
    /// holds byte `at`.
    fn width_around(&self, at: usize) -> usize {
        let Some(line) = self.lines.last() else {
            return 0;
        };
        let (before, behind) = line.code.split_at(at);
        let (level, before) = match before.rsplit_once('\n') {
            Some((_, end)) => (0, end),
            None => (line.level, before),
        };
        let behind = behind.split('\n').next().unwrap_or("");
        level + before.chars().count() + behind.chars().count()
    }

    fn token(&mut self, tok: &Tok, item: &Item<'a>, breaks: usize) {
        let opening = self.opening(tok, item.opens_body());
        let error_sign = item.is_error_sign();
        let starts_element = self.starts_element();
        if breaks > 0 || self.lines.is_empty() {
            let level = self.level_of(tok);
            self.start_line(level, breaks > 1 && !is_op(tok, &CLOSERS));
        } else if !error_sign && !self.glued(tok, opening) {
            self.code().push(' ');
        }
        self.code().push_str(item.text);
        if starts_element {
            self.frame().element = self.level();
        }
        self.before = match error_sign {
            true => Before::Sign,
            false => self.meaning(tok),
        };
        self.track_brackets(tok, opening);
        self.last = Some(item.text);
    }

    /// `next` is the token behind the comment, if there is one.
    fn comment(&mut self, comment: &Item<'a>, next: Option<&Item>) {
        if comment.breaks > 0 || self.lines.is_empty() {
            let level = self.comment_level(comment.column, next);
            self.start_line(level, comment.breaks > 1);
        }
        if let Some(line) = self.lines.last_mut() {
            line.comment = comment.text.trim_end_matches([' ', '\t', '\r']);
        }
    }

    fn start_line(&mut self, level: usize, blank_above: bool) {
        self.lines.push(Line {
            level,
            blank_above: blank_above && !self.opened && !self.lines.is_empty(),
            ..Line::default()
        });
        self.opened = false;
    }

    fn code(&mut self) -> &mut String {
        let line = self.lines.last_mut().expect("a token starts a line first");
        &mut line.code
    }

    /// Does a new statement or value start here? If not, the line continues one (§1.3).
    fn starts_element(&self) -> bool {
        let commas = self.frames.last().is_some_and(|f| f.kind.has_commas());
        self.before == Before::Start || self.last_is(&OPENERS) || commas && self.last_is(&[","])
    }

    /// The level of a line that starts with `next`.
    fn level_of(&self, next: &Tok) -> usize {
        let Some(frame) = self.frames.last() else {
            return 0;
        };
        if is_op(next, &CLOSERS) || frame.kind == Kind::Switch && is_case(next) {
            frame.close
        } else if self.starts_element() {
            frame.inner
        } else {
            frame.element + 1
        }
    }

    /// A comment on its own line stands like the code below it, but above a closing bracket
    /// like the code before it. Above a `case` both happen: it keeps the level of `case` if the
    /// author gave both the same column.
    fn comment_level(&mut self, column: usize, next: Option<&Item>) -> usize {
        let Some((tok, next)) = next.and_then(|n| Some((n.tok?, n))) else {
            return self.level_of(&Tok::Eof);
        };
        let first = self.last_is(&["{"]);
        let frame = self.frame();
        let below_case =
            frame.kind == Kind::Switch && is_case(tok) && !first && column != next.column;
        if is_op(tok, &CLOSERS) || below_case {
            return frame.inner;
        }
        self.level_of(tok)
    }

    /// What the bracket `tok` opens. A block closes on the level of the line where its
    /// statement or function starts, the rest on the level of the line with the bracket (`None`).
    fn opening(&mut self, tok: &Tok, opens_body: bool) -> Opening {
        if !is_op(tok, &OPENERS) {
            return None;
        }
        let mut head = None;
        if is_op(tok, &["{"]) {
            head = self.frame().head.take();
        }
        Some(match head {
            Some(head) => (head.kind, Some(head.level)),
            None if is_op(tok, &["{"]) && self.last_is(&[")"]) => (Kind::Block, Some(self.closed)),
            // behind `T x`, the parameters of a function literal
            None if opens_body => (Kind::Block, None),
            None => (Kind::Values, None),
        })
    }

    /// Did a line break, one of a raw string included, come behind `end`?
    fn spans_lines_since(&self, (lines, bytes): (usize, usize)) -> bool {
        let code = self.lines.last().map_or("", |l| l.code.as_str());
        self.lines.len() > lines || code[bytes..].contains('\n')
    }

    fn track_brackets(&mut self, tok: &Tok, opening: Opening) {
        let level = self.level();
        self.opened = opening.is_some();
        if let Some((kind, close)) = opening {
            let close = close.unwrap_or(level);
            let of_type = is_op(tok, &["["]) && self.last == Some("map");
            self.frames.push(Frame {
                kind,
                close,
                inner: close + 1,
                element: level,
                head: None,
                of_type,
            });
        } else if is_op(tok, &CLOSERS) && self.frames.len() > 1 {
            self.closed = self.frames.pop().map_or(0, |f| f.close);
        } else if let Some(kind) = announced(tok) {
            // the branches of one `if` close on the same level, also behind a branch on one line
            let level = match self.last {
                _ if *tok == Tok::Kw("else") => self.closed,
                Some("else") => self.frame().head.map_or(level, |h| h.level),
                _ => level,
            };
            let word_end = (self.lines.len(), self.code().len());
            self.frame().head = Some(Head {
                kind,
                level,
                word_end,
            });
        }
    }

    /// Is `next` written directly behind the last token? `opening` is what it opens.
    fn glued(&self, next: &Tok, opening: Opening) -> bool {
        let (Some(last), Some(frame)) = (self.last, self.frames.last()) else {
            return true;
        };
        let after_value = matches!(self.before, Before::Value | Before::ListOf);
        match (last, next) {
            // `5.abs()` would be another token, `--` as well
            (_, Tok::Op(".")) => !last.starts_with(|c: char| c.is_ascii_digit()),
            ("-", Tok::Op("-")) => false,
            ("ok" | "err" | "some", Tok::Op("[" | "{" | "!")) => false,
            (_, Tok::Op("," | ":" | ")" | "]")) | ("(" | "[" | ".", _) => true,
            ("{", Tok::Op("}")) => true,
            ("{", _) | (_, Tok::Op("}")) => frame.kind == Kind::Values,
            (_, Tok::Op("(" | "[" | "!")) if after_value => true,
            (_, Tok::Op("{")) => {
                self.before == Before::Value && opening.is_some_and(|o| o.0 == Kind::Values)
            }
            (_, Tok::Ident(_) | Tok::Kw("void") | Tok::Op("?")) => {
                matches!(self.before, Before::Sign | Before::ListOf)
            }
            _ => self.before == Before::Sign,
        }
    }

    /// What `tok` means for the token behind it.
    fn meaning(&self, tok: &Tok) -> Before {
        let after_value = matches!(self.before, Before::Value | Before::ListOf);
        let of_type = self.frames.last().is_some_and(|f| f.of_type);
        match tok {
            Tok::Op("]") if of_type || self.last_is(&["["]) => Before::ListOf,
            Tok::Op(")" | "]" | "}") => Before::Value,
            Tok::Op("!" | "?" | "~") => Before::Sign,
            Tok::Op("-") if !after_value || self.last_is(&WORDS) => Before::Sign,
            Tok::Op(_) => Before::Other,
            Tok::Kw(word) if !VALUE_WORDS.contains(word) => Before::Other,
            _ => Before::Value,
        }
    }
}

impl Kind {
    fn has_commas(self) -> bool {
        matches!(self, Kind::Variants | Kind::Values)
    }
}

fn is_op(tok: &Tok, ops: &[&str]) -> bool {
    matches!(tok, Tok::Op(o) if ops.contains(o))
}

fn is_case(tok: &Tok) -> bool {
    matches!(tok, Tok::Kw("case" | "default"))
}

/// The kind of the next `{` that this word announces.
fn announced(tok: &Tok) -> Option<Kind> {
    match tok {
        Tok::Kw("if" | "else" | "while" | "for" | "test" | "struct" | "extern") => {
            Some(Kind::Block)
        }
        Tok::Kw("switch") => Some(Kind::Switch),
        Tok::Kw("enum") => Some(Kind::Variants),
        _ => None,
    }
}

/// The lines as text, comments behind code aligned.
fn render(lines: &[Line]) -> String {
    let mut out = String::new();
    let mut rest = lines;
    while !rest.is_empty() {
        let more = rest.windows(2).take_while(|w| aligned(&w[0], &w[1]));
        let (group, below) = rest.split_at(1 + more.count());
        let widths = group.iter().map(|l| l.code.chars().count());
        let width = if group.len() > 1 { widths.max() } else { None };
        for line in group {
            line.write(&mut out, width.unwrap_or(0));
        }
        rest = below;
    }
    out
}

/// Do the comments of two neighbouring lines start in the same column?
fn aligned(a: &Line, b: &Line) -> bool {
    a.aligns() && b.aligns() && a.level == b.level && !b.blank_above
}

impl Line<'_> {
    /// Code and a comment, and not the end of something that began on a line above.
    fn aligns(&self) -> bool {
        let ends_above = self.code.starts_with([')', ']', '}']);
        !self.code.is_empty()
            && !self.comment.is_empty()
            && !ends_above
            && !self.code.contains('\n')
    }

    /// Appends the line; its comment stands behind `width` characters of code and a space.
    fn write(&self, out: &mut String, width: usize) {
        if self.blank_above {
            out.push('\n');
        }
        out.extend(std::iter::repeat_n('\t', self.level));
        out.push_str(&self.code);
        if !self.code.is_empty() && !self.comment.is_empty() {
            let used = self.code.chars().count();
            out.extend(std::iter::repeat_n(' ', width.saturating_sub(used) + 1));
        }
        out.push_str(self.comment);
        out.push('\n');
    }
}
