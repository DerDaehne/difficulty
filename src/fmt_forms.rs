//! The canonical forms of `dif fmt` (spec §0) that need no types. Each is a pass of its own over
//! the tokens and comments: it leaves some out, adds some or sets where a line must break. A body
//! behind a `:` is read as if it stood in braces, so that both ways to write it end the same.
//! What the forms are about was marked by the parser.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::lexer::{self, Tok, Token};
use crate::parser::{Body, BodyKind, Fits, Gives, Mark};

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
    /// Set for the first `{` of an `else` chain, or of a single block, and for the `:` of a
    /// case, if what follows may stand on one line: the index of its last token there.
    pub short_until: Option<usize>,
    /// Set for a `{` that is written as `:` on one line.
    pub colon: Option<Colon>,
    /// The bytes it covers in the source.
    from: u32,
    end: u32,
    mark: Option<Mark>,
    gone: bool,
    behind: Option<&'static str>,
    before: Option<&'static str>,
}

/// How a `{` becomes a `:`.
#[derive(Clone, Copy)]
pub(crate) struct Colon {
    /// The index of its `}`, which is left out then.
    pub close: usize,
    /// The word `return` behind it as well.
    pub returns: bool,
    /// The braces would need types that are not known: it is a `:` whatever its length.
    pub always: bool,
}

impl<'a> Item<'a> {
    /// A token that is not in the source.
    fn new(text: &'static str) -> Item<'a> {
        let tok = match text {
            "," => &Tok::Op(","),
            "(" => &Tok::Op("("),
            ")" => &Tok::Op(")"),
            "{" => &Tok::Op("{"),
            "}" => &Tok::Op("}"),
            _ => &Tok::Kw("return"),
        };
        Item {
            tok: Some(tok),
            text,
            breaks: 0,
            column: 0,
            after_nl: false,
            short_until: None,
            colon: None,
            from: 0,
            end: 0,
            mark: None,
            gone: false,
            behind: None,
            before: None,
        }
    }

    pub fn is_comment(&self) -> bool {
        self.tok.is_none()
    }

    fn is(&self, op: &str) -> bool {
        matches!(self.tok, Some(Tok::Op(o)) if *o == op)
    }

    fn is_raw_string(&self) -> bool {
        self.text.starts_with('`')
    }

    /// The `{` of a body in braces.
    pub fn opens_body(&self) -> bool {
        matches!(self.mark, Some(Mark::Block | Mark::Body(_)))
    }

    /// The `|` of a type `T|E`.
    pub fn is_error_sign(&self) -> bool {
        self.mark == Some(Mark::ErrorSign)
    }

    /// Does the layout decide here between one line and several?
    pub fn is_judged(&self) -> bool {
        self.short_until.is_some() || self.colon.is_some()
    }

    fn body(&self) -> Option<Body> {
        match self.mark {
            Some(Mark::Body(body)) => Some(body),
            _ => None,
        }
    }

    /// The `{` of a body that makes the statement around it stand on several lines.
    fn keeps_lines(&self) -> bool {
        let own = |b: Body| matches!(b.kind, BodyKind::Statement | BodyKind::OldLiteral);
        self.mark == Some(Mark::Block) || self.body().is_some_and(own)
    }

    fn is_old_literal(&self) -> bool {
        (self.body()).is_some_and(|b| b.kind == BodyKind::OldLiteral)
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
    for form in [
        parentheses,
        returned_switches,
        pattern_types,
        words,
        fields,
        trailing_commas,
        variants,
        far_branches,
    ] {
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
        closers: Vec::new(),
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
                match mark {
                    Some(Mark::Body(Body { end: Some(end), .. })) => reader.colon(token, mark, end),
                    _ => reader.item(Some(&token.tok), from as usize, to, mark),
                }
                reader.close_bodies(token.end);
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
    /// Where the bodies behind a `:` end that are open, the inner ones last.
    closers: Vec<u32>,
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
            from: from as u32,
            end: to as u32,
            ..Item::new("")
        });
        self.pass_lines(to); // a raw string holds line breaks
    }

    /// The `:` in front of a body, read as `{`.
    fn colon(&mut self, token: &'a Token, mark: Option<Mark>, end: u32) {
        let from = token.pos.offset;
        self.item(Some(&token.tok), from as usize, token.end as usize, mark);
        let open = self.items.last_mut().expect("it was just read");
        (open.tok, open.text) = (Some(&Tok::Op("{")), "{");
        if matches!(mark, Some(Mark::Body(b)) if b.gives == Gives::Value) {
            self.items.push(Item::new("return"));
        }
        self.closers.push(end);
    }

    fn close_bodies(&mut self, at: u32) {
        while self.closers.pop_if(|end| *end <= at).is_some() {
            self.items.push(Item {
                from: at,
                end: at,
                ..Item::new("}")
            });
        }
    }

    fn pass_lines(&mut self, to: usize) {
        if let Some(k) = self.src[self.end..to].rfind('\n') {
            self.line_start = self.end + k + 1;
        }
        self.end = to;
    }
}

/// The items after a pass: without those it left out, with the tokens it asked for.
fn settled(items: Vec<Item>) -> Vec<Item> {
    let mut out = Vec::with_capacity(items.len());
    for mut item in items {
        let behind = item.behind.take();
        let end = item.end;
        if let Some(text) = item.before.take() {
            out.push(Item {
                breaks: std::mem::take(&mut item.breaks),
                after_nl: std::mem::take(&mut item.after_nl),
                from: item.from,
                end: item.from,
                ..Item::new(text)
            });
        }
        if !item.gone {
            out.push(item);
        }
        if let Some(text) = behind {
            out.push(Item {
                from: end,
                end,
                ..Item::new(text)
            });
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

/// `switch x { case A: return 1 }` to `return switch x { case A: 1 }`.
fn returned_switches(items: &mut [Item]) {
    for k in 0..items.len() {
        match items[k].mark {
            Some(Mark::Returned) => items[k].before = Some("return"),
            Some(Mark::NeedlessReturn) => {
                items[k].gone = true;
                items[k + 1].breaks = items[k].breaks;
                items[k + 1].after_nl = items[k].after_nl;
            }
            _ => {}
        }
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
            .any(|&k| items[k].breaks > 0 || items[k].is("{") && ends_header(&items[open]))
        || matches!(items[open + 1].tok, Some(Tok::Kw("try"))) && follows_in
        || last.is_raw_string()
        || empty_block && matches!(last.tok, Some(Tok::Ident(_)))
}

/// Would a `{` without the parentheses start the body?
fn ends_header(open: &Item) -> bool {
    open.mark != Some(Mark::Word { header: false })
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

/// `err(x)` to `err x`, `case ok(n):` to `case ok n:`.
fn words(items: &mut [Item]) {
    for (open, close) in marked(items, |m| matches!(m, Mark::Word { .. })) {
        if needs_parentheses(items, open, close) || !word_takes_all(items, open, close) {
            continue;
        }
        items[open].gone = true;
        items[close].gone = true;
        items[open + 1].breaks = 0;
    }
}

/// Would the word take exactly what the parentheses hold? `(` behind it opens these
/// parentheses, `{` in a header the body, and an operator behind them must not follow the value.
fn word_takes_all(items: &[Item], open: usize, close: usize) -> bool {
    let first = &items[open + 1];
    if first.is("(") || first.is_comment() || first.is(")") {
        return false;
    }
    match items[close + 1..]
        .iter()
        .find(|i| !i.gone)
        .and_then(|i| i.tok)
    {
        Some(Tok::Op(o)) => matches!(
            *o,
            ")" | "]" | "}" | "," | ":" | "{" | "==" | "!=" | "&&" | "||" | "??"
        ),
        Some(Tok::Kw("or")) => false,
        _ => true,
    }
}

/// `Item{name: name}` to `Item{name}`.
fn fields(items: &mut [Item]) {
    for k in 0..items.len().saturating_sub(2) {
        if items[k].mark == Some(Mark::Field) {
            items[k + 1].gone = true;
            items[k + 2].gone = true;
        }
    }
}

/// `if a { 1 } else { 2 } * 3` to `(if a { 1 } else { 2 }) * 3`: behind a `:` the last value
/// would take the operator as well.
fn far_branches(items: &mut [Item]) {
    let mut last: BTreeMap<u32, (Body, usize)> = BTreeMap::new();
    let mut refused = HashSet::new();
    for (open, close) in marked(
        items,
        |m| matches!(m, Mark::Body(b) if b.kind == BodyKind::Branch),
    ) {
        let body = items[open].body().expect("it is marked");
        last.insert(body.chain, (body, close));
        if body.fits == Fits::No {
            refused.insert(body.chain);
        }
    }
    for (body, close) in last.into_values() {
        if refused.contains(&body.chain) || value_ends(items, close) {
            continue;
        }
        let starts = |i: &Item| i.from == body.head && i.end > i.from;
        if let Some(start) = items.iter().position(starts) {
            items[start].before = Some("(");
            items[close].behind = Some(")");
        }
    }
}

/// Does nothing behind the body that `close` ends belong to its value?
fn value_ends(items: &[Item], close: usize) -> bool {
    let next = items[close + 1..].iter().find(|i| !i.is_comment());
    next.is_none_or(|i| {
        let ends = [")", "]", "}", ","].iter().any(|t| i.is(t));
        i.after_nl || ends || i.tok == Some(&Tok::Kw("else"))
    })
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
        items[value].behind = on_own_line.then_some(",");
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

/// Every block spans lines; the chains and cases that may stand on one line are noted for the
/// layout, which knows the lengths. An empty block stays as it is.
fn blocks(items: &mut [Item]) {
    let mut bodies: BTreeMap<u32, Vec<(usize, usize)>> = BTreeMap::new();
    for (open, close) in marked(items, |m| matches!(m, Mark::Block | Mark::Body(_))) {
        if let Some(body) = items[open].body() {
            bodies.entry(body.chain).or_default().push((open, close));
        }
        if open + 1 < close {
            items[open + 1].break_before();
            items[close].break_before();
        }
    }
    for open in 0..items.len() {
        let Some(Mark::Case {
            end, inline: false, ..
        }) = items[open].mark
        else {
            continue;
        };
        let behind = items[open + 1..]
            .iter()
            .take_while(|i| i.end <= end)
            .count();
        if behind > 0 {
            bodies.insert(items[open].from, vec![(open, open + behind)]);
            items[open + 1].break_before();
            items[open + 1].after_nl = true;
        }
    }
    // inner bodies first, also those in a header: the literal in `int f(int(int) g = int x: x): …`
    let mut chains: Vec<&Vec<(usize, usize)>> = bodies.values().collect();
    chains.sort_by_key(|chain| {
        let open = &items[chain[0].0];
        open.body().map_or(open.from, |b| b.head)
    });
    for chain in chains.into_iter().rev() {
        match items[chain[0].0].body() {
            Some(body) => note_chain(items, chain, body),
            None => note_case(items, chain[0]),
        }
    }
}

fn note_chain(items: &mut [Item], chain: &[(usize, usize)], body: Body) {
    let (first, last) = (chain[0].0, chain[chain.len() - 1].1);
    if chain.iter().all(|&(open, close)| open + 1 == close) {
        return;
    }
    let fits = |c: &(usize, usize)| items[c.0].body().is_some_and(|b| b.fits != Fits::No);
    let colon =
        chain.iter().all(fits) && (body.kind != BodyKind::Literal || value_ends(items, last));
    let until = if may_be_short(items, chain) {
        Some(last)
    } else {
        head_of_switch(items, chain[0], body)
    };
    let own_line = body.kind == BodyKind::Function && !colon;
    let broken = matches!(body.kind, BodyKind::Function | BodyKind::Literal)
        && header_breaks(items, body.head, first);
    if !own_line && !broken {
        items[first].short_until = until;
    }
    for &(open, close) in chain {
        let own = items[open].body().unwrap_or(body);
        let returns = own.gives == Gives::Value;
        let always = own.gives == Gives::Unknown || own.inline;
        if !colon && !always {
            continue;
        }
        if always {
            items[open + 1].breaks = 0;
        }
        if !returns || !items[open + 1].is_comment() {
            items[open].colon = Some(Colon {
                close,
                returns,
                always,
            });
        }
    }
}

/// `return switch x {` or `switch x {` and its cases fill a body: only the line up to this `{`
/// has to be short.
fn head_of_switch(items: &[Item], (open, close): (usize, usize), body: Body) -> Option<usize> {
    let returns = body.gives == Gives::Value;
    let word = items.get(open + 1 + usize::from(returns))?;
    let takes_switch = returns || body.kind == BodyKind::Function;
    if !takes_switch || word.tok != Some(&Tok::Kw("switch")) {
        return None;
    }
    let behind = direct(items, open, close);
    let head = *behind.iter().rfind(|&&k| items[k].is("{"))?;
    let fills = behind.last() == Some(&head) && items[close - 1].is("}");
    (fills && on_one_line(items, open + 1, head, |i| i.keeps_lines())).then_some(head)
}

fn header_breaks(items: &[Item], head: u32, open: usize) -> bool {
    let starts = |i: &Item| i.from == head && i.end > i.from;
    let start = items[..open].iter().rposition(starts);
    items[open].breaks > 0 || !on_one_line(items, start.unwrap_or(0), open, |_| false)
}

/// A comment above the next case that does not stand in its column belongs to this case.
fn note_case(items: &mut [Item], (open, last): (usize, usize)) {
    let Some(Mark::Case { single: true, .. }) = items[open].mark else {
        return;
    };
    let word = items[..open]
        .iter()
        .rposition(|i| matches!(i.tok, Some(Tok::Kw("case" | "default"))));
    let header_breaks = word.is_none_or(|w| items[w + 1..=open].iter().any(|i| i.breaks > 0));
    let below = &items[last + 1..];
    let comments = below.iter().take_while(|i| i.is_comment()).count();
    let next = below.get(comments);
    let column = next.filter(|i| !i.is("}")).map(|i| i.column);
    let own_comment = (below[..comments].iter()).any(|c| c.breaks > 0 && Some(c.column) != column);
    if !header_breaks && !own_comment && on_one_line(items, open + 1, last + 1, |i| i.keeps_lines())
    {
        items[open].short_until = Some(last);
    }
}

/// May every branch stand on one line, and does no header behind the first break?
fn may_be_short(items: &[Item], chain: &[(usize, usize)]) -> bool {
    let simple = |&(open, close): &(usize, usize)| {
        if open + 1 == close {
            return items[close].breaks == 0;
        }
        let around_if = items[open]
            .body()
            .is_some_and(|b| b.fits == Fits::ColonAroundIf);
        let refused: fn(&Item) -> bool = match around_if {
            true => |i| i.is_old_literal(),
            false => |i| i.keeps_lines(),
        };
        on_one_line(items, open + 1, close, refused)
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
