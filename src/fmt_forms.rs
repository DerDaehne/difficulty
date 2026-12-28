//! The canonical forms of `dif fmt` (spec §0) that need no types. Each is a pass of its own over
//! the tokens and comments: it leaves some out, adds a comma or sets where a line must break.
//! What the forms are about was marked by the parser.

use std::collections::{BTreeMap, HashMap};

use crate::lexer::{self, Tok, Token};
use crate::parser::Mark;

/// A token or a comment of the source.
pub(crate) struct Item<'a> {
    /// `None` for a comment.
    pub tok: Option<&'a Tok>,
    pub text: &'a str,
    /// The line breaks before it.
    pub breaks: usize,
    /// The bytes before it on its line in the source.
    pub column: usize,
    /// A statement or a similar line ends before it (§1.3).
    pub after_nl: bool,
    /// Set for the first `{` of an `else` chain, or of a single block, that may stand on one
    /// line: the index of its last `}`.
    pub short_until: Option<usize>,
    mark: Option<Mark>,
    gone: bool,
    comma_behind: bool,
}

impl Item<'_> {
    const COMMA: Item<'static> = Item {
        tok: Some(&Tok::Op(",")),
        text: ",",
        breaks: 0,
        column: 0,
        after_nl: false,
        short_until: None,
        mark: None,
        gone: false,
        comma_behind: false,
    };

    pub fn is_comment(&self) -> bool {
        self.tok.is_none()
    }

    fn is(&self, op: &str) -> bool {
        matches!(self.tok, Some(Tok::Op(o)) if *o == op)
    }

    fn is_raw_string(&self) -> bool {
        self.text.starts_with('`')
    }

    /// The `{` of a block, but not of a branch of `if` as a value.
    fn is_statement_block(&self) -> bool {
        matches!(self.mark, Some(Mark::Block | Mark::ShortBlock(_)))
    }

    /// Starts a line with it, except with a comment behind code: that one ends its line anyway.
    fn break_before(&mut self) {
        if !self.is_comment() {
            self.breaks = self.breaks.max(1);
        }
    }
}

/// The tokens and comments of `src` in their canonical forms.
pub(crate) fn canonical<'a>(
    src: &'a str,
    toks: &'a [Token],
    marks: &HashMap<u32, Mark>,
) -> Vec<Item<'a>> {
    let mut items = read(src, toks, marks);
    for form in [parentheses, pattern_types, trailing_commas, variants] {
        form(&mut items);
        items = settled(items);
    }
    blocks(&mut items);
    items
}

fn read<'a>(src: &'a str, toks: &'a [Token], marks: &HashMap<u32, Mark>) -> Vec<Item<'a>> {
    let mut reader = Reader {
        src,
        end: 0,
        line_start: 0,
        after_nl: false,
        items: Vec::with_capacity(toks.len()),
    };
    let mut comments = lexer::comments(src).into_iter().peekable();
    for token in toks {
        let (from, to) = (token.pos.offset, token.end as usize);
        while let Some((a, b)) = comments.next_if(|c| c.0 < from as usize) {
            reader.item(None, a, b, None);
        }
        match token.tok {
            Tok::Nl => reader.after_nl = true,
            Tok::Eof => {}
            _ => {
                let mark = marks.get(&from).copied();
                reader.item(Some(&token.tok), from as usize, to, mark);
            }
        }
    }
    reader.items
}

struct Reader<'a> {
    src: &'a str,
    /// Offset behind the last item.
    end: usize,
    line_start: usize,
    after_nl: bool,
    items: Vec<Item<'a>>,
}

impl<'a> Reader<'a> {
    fn item(&mut self, tok: Option<&'a Tok>, from: usize, to: usize, mark: Option<Mark>) {
        let breaks = self.src[self.end..from].matches('\n').count();
        self.pass_lines(from);
        self.items.push(Item {
            tok,
            text: &self.src[from..to],
            breaks,
            column: from - self.line_start,
            after_nl: std::mem::take(&mut self.after_nl),
            mark,
            ..Item::COMMA
        });
        self.pass_lines(to); // a raw string holds line breaks
    }

    fn pass_lines(&mut self, to: usize) {
        if let Some(k) = self.src[self.end..to].rfind('\n') {
            self.line_start = self.end + k + 1;
        }
        self.end = to;
    }
}

/// The items after a pass: without those it left out, with the commas it asked for.
fn settled(items: Vec<Item>) -> Vec<Item> {
    let mut out = Vec::with_capacity(items.len());
    for mut item in items {
        let comma = std::mem::take(&mut item.comma_behind);
        if !item.gone {
            out.push(item);
        }
        if comma {
            out.push(Item::COMMA);
        }
    }
    out
}

/// The brackets whose mark is `wanted`, as the indices of both ends.
fn marked(items: &[Item], wanted: fn(&Mark) -> bool) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut open = Vec::new();
    for (k, item) in items.iter().enumerate() {
        match item.tok {
            Some(Tok::Op("(" | "[" | "{")) => open.push(k),
            Some(Tok::Op(")" | "]" | "}")) => {
                let from = open.pop().expect("brackets pair up in a text that parses");
                if items[from].mark.as_ref().is_some_and(wanted) {
                    found.push((from, k));
                }
            }
            _ => {}
        }
    }
    found.sort_unstable(); // outer brackets first
    found
}

/// The items between two brackets that stand in no further bracket, opening brackets included.
fn direct(items: &[Item], open: usize, close: usize) -> Vec<usize> {
    let mut depth = 0;
    let mut found = Vec::new();
    for (k, item) in items.iter().enumerate().take(close).skip(open + 1) {
        let closes = matches!(item.tok, Some(Tok::Op(")" | "]" | "}")));
        if depth == 0 {
            found.push(k);
        }
        depth += usize::from(matches!(item.tok, Some(Tok::Op("(" | "[" | "{"))));
        depth -= usize::from(closes);
    }
    found
}

/// `if (x > 0) {` to `if x > 0 {`, `[](?int)` to `[]?int`.
fn parentheses(items: &mut [Item]) {
    for (open, close) in marked(items, |m| *m == Mark::Parens) {
        if needs_parentheses(items, open, close) {
            continue;
        }
        items[open].gone = true;
        items[close].gone = true;
        items[open + 1].breaks = items[open].breaks;
    }
}

/// A `{` would end the header, a line break the statement. `for T x in try xs` takes each element
/// apart, `(try xs)` the list (R11). `while run {}` would read as the literal `run{}`, and only
/// some brackets may follow the end of a raw string.
fn needs_parentheses(items: &[Item], open: usize, close: usize) -> bool {
    let direct = direct(items, open, close);
    let last = &items[close - 1];
    let head = items[..open].iter().rev().find(|i| !i.gone);
    let follows_in = head.is_some_and(|i| matches!(i.tok, Some(Tok::Kw("in"))));
    let mut behind = items[close + 1..].iter().filter(|i| !i.gone);
    let empty_block = behind.next().is_some_and(|i| i.is("{"))
        && behind.next().is_some_and(|i| i.is("}") && i.breaks == 0);
    items[close].breaks > 0
        || direct
            .iter()
            .any(|&k| items[k].breaks > 0 || items[k].is("{"))
        || matches!(items[open + 1].tok, Some(Tok::Kw("try"))) && follows_in
        || last.is_raw_string()
        || empty_block && matches!(last.tok, Some(Tok::Ident(_)))
}

/// `case Shape.Rect(int w, h):` to `case Shape.Rect(w, h):`.
fn pattern_types(items: &mut [Item]) {
    for k in 0..items.len() {
        let Some(Mark::BindType(len)) = items[k].mark else {
            continue;
        };
        if items[k..k + len].iter().any(Item::is_comment) || items[k + len].is_comment() {
            continue;
        }
        items[k + len].breaks = items[k].breaks;
        items[k..k + len].iter_mut().for_each(|i| i.gone = true);
    }
}

/// A comma behind the last value if the closing bracket starts a line, else none.
fn trailing_commas(items: &mut [Item]) {
    for (open, close) in marked(items, |m| *m == Mark::List) {
        let token_before = |k: usize| (open..k).rev().find(|&k| !items[k].is_comment());
        let Some(last) = token_before(close).filter(|&k| k > open) else {
            continue;
        };
        let comma = items[last].is(",");
        let value = if comma {
            token_before(last).unwrap_or(last)
        } else {
            last
        };
        let on_own_line = items[value + 1..=close].iter().any(|i| i.breaks > 0);
        // behind the end of a raw string only `.`, `)` and `,` may follow
        let needed = items[value].is_raw_string() && !items[close].is(")");
        if comma && (on_own_line || !needed) {
            items[last].gone = true;
            items[last + 1].breaks = items[last + 1].breaks.max(items[last].breaks);
        }
        items[value].comma_behind = on_own_line;
    }
}

/// `A, B` in an `enum` on one line, one variant per line and no commas on several.
fn variants(items: &mut [Item]) {
    for (open, close) in marked(items, |m| *m == Mark::Variants) {
        let direct = direct(items, open, close);
        let lines = items[close].breaks > 0 || direct.iter().any(|&k| items[k].breaks > 0);
        for k in direct
            .into_iter()
            .filter(|&k| items[k].is(","))
            .collect::<Vec<_>>()
        {
            if lines {
                items[k].gone = true;
                items[k + 1].break_before();
                items[k + 1].after_nl = true;
            } else if k + 1 == close {
                items[k].gone = true;
            }
        }
        if lines {
            items[open + 1].break_before();
            items[close].break_before();
        }
    }
}

/// Every block spans lines; the chains that may stand on one line are noted for the layout, which
/// knows the lengths. An empty block stays as it is.
fn blocks(items: &mut [Item]) {
    let mut chains: BTreeMap<u32, Vec<(usize, usize)>> = BTreeMap::new();
    let is_block = |m: &Mark| matches!(m, Mark::Block | Mark::ShortBlock(_) | Mark::ValueBranch(_));
    for (open, close) in marked(items, is_block) {
        if let Some(Mark::ShortBlock(first) | Mark::ValueBranch(first)) = items[open].mark {
            chains.entry(first).or_default().push((open, close));
        }
        if open + 1 < close {
            items[open + 1].break_before();
            items[close].break_before();
        }
    }
    // inner chains first
    for chain in chains.values().rev() {
        let (open, close) = (chain[0].0, chain[chain.len() - 1].1);
        let empty = chain.iter().all(|&(open, close)| open + 1 == close);
        if !empty && may_be_short(items, chain) {
            items[open].short_until = Some(close);
        }
    }
}

/// May every branch stand on one line, and does no header behind the first break?
fn may_be_short(items: &[Item], chain: &[(usize, usize)]) -> bool {
    let simple = |&(open, close): &(usize, usize)| {
        if open + 1 == close {
            return items[close].breaks == 0;
        }
        on_one_line(items, open + 1, close, |i| i.is_statement_block())
    };
    let header = |w: &[(usize, usize)]| on_one_line(items, w[0].1 + 1, w[1].0, |_| false);
    chain.iter().all(simple) && chain.windows(2).all(header)
}

/// No line break behind the first item, no comment, no raw string and no `refused` item. Chains
/// that may be short count as joined.
fn on_one_line(items: &[Item], from: usize, to: usize, refused: fn(&Item) -> bool) -> bool {
    let mut k = from;
    while k < to {
        let item = &items[k];
        let breaks = k > from && item.breaks > 0;
        if breaks || item.is_comment() || item.is_raw_string() || refused(item) {
            return false;
        }
        k = item.short_until.unwrap_or(k) + 1;
    }
    true
}
