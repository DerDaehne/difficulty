//! The canonical forms of `dif fmt` (spec §0.3b) that need types: `x` for `some(x)` and the
//! fields of a struct literal in the order of the declaration, `V` for the variant `E.V`. The checker finds the places;
//! here the text changes. It is laid out again afterwards, as lines get shorter.

use std::collections::BTreeMap;

use crate::ast::could_be_variant;
use crate::checker::{Forms, Span};
use crate::lexer::{self, Tok, Token};

/// `src` with these forms, `None` if it stays the same. `check` gives the places in a text, or
/// `None` for a program with errors.
pub(crate) fn rewritten(src: &str, check: impl Fn(&str) -> Option<Forms>) -> Option<String> {
    let toks = lexer::lex(src).0;
    if !has_candidates(&toks) {
        return None;
    }
    let mut good = None;
    let mut next = changed(src, &toks, &check(src)?);
    // `[some(1)]` gets a place only once the `some(…)` around it is gone
    while let Some(text) = next {
        let Some(forms) = check(&text) else { break };
        next = changed(&text, &lexer::lex(&text).0, &forms);
        good = Some(text);
    }
    good
}

/// `some` that is no pattern, something like a struct literal, or a name that may be a variant
/// behind its enum: only then are types needed.
fn has_candidates(toks: &[Token]) -> bool {
    let mut words = toks.iter().map(|t| &t.tok).filter(|t| **t != Tok::Nl);
    let mut last = [&Tok::Nl; 3];
    words.any(|tok| {
        let found = match (last, tok) {
            ([_, _, before], Tok::Kw("some")) => *before != Tok::Kw("case"),
            ([Tok::Ident(_), Tok::Op("{"), Tok::Ident(_)], Tok::Op(":" | ",")) => true,
            ([_, Tok::Ident(_), Tok::Op(".")], Tok::Ident(v)) => could_be_variant(v),
            _ => false,
        };
        last = [last[1], last[2], tok];
        found
    })
}

/// The start of `V` in `io.E.V`, which starts at `from`; `None` if a comment or a line break
/// stands between.
fn last_name(src: &str, toks: &[Token], from: u32) -> Option<u32> {
    let mut k = toks.binary_search_by_key(&from, |t| t.pos.offset).ok()?;
    while let [Tok::Op("."), Tok::Ident(_)] = [&toks.get(k + 1)?.tok, &toks.get(k + 2)?.tok] {
        k += 2;
    }
    let to = toks[k].pos.offset;
    let names = &src[from as usize..to as usize];
    (to > from && !names.contains('\n')).then_some(to)
}

fn changed(src: &str, toks: &[Token], forms: &Forms) -> Option<String> {
    let comments = lexer::comments(src);
    let no_comment = |from: u32, to: u32| {
        let next = comments.partition_point(|c| c.0 < from as usize);
        comments.get(next).is_none_or(|c| c.0 >= to as usize)
    };
    // the code inside a string is no token of its own and stays; other modules and the copies of
    // generic declarations have offsets behind the text
    let starts_token = |at: u32| toks.binary_search_by_key(&at, |t| t.pos.offset).is_ok();
    let mut edits = BTreeMap::new();
    for (&(from, to), &(a, b)) in &forms.wrapped {
        let bare = no_comment(from, a) && no_comment(b, to);
        if starts_token(from) && bare && stands_alone(src, (a, b), to) {
            edits.insert(from, Edit::Drop(a));
            // `some x` has no end of its own
            if b < to {
                edits.insert(b, Edit::Drop(to));
            }
        }
    }
    for &from in &forms.full_names {
        if let Some(to) = last_name(src, toks, from) {
            edits.insert(from, Edit::Drop(to));
        }
    }
    for (&(from, to), unordered) in &forms.unordered {
        if starts_token(from) && no_comment(from, to) {
            let (fields, order) = (&unordered.fields[..], &unordered.order[..]);
            let first = fields[0].0;
            edits.insert(first, Edit::Sort { fields, order, to });
        }
    }
    if edits.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(src.len());
    copy(src, (0, src.len() as u32), &mut edits, &mut out);
    Some(out)
}

/// Can the value `x` stand without the parentheses that end at `close`? Not if a line break in
/// it would end the statement, and only some characters may follow the end of a raw string.
fn stands_alone(src: &str, x: Span, close: u32) -> bool {
    let text = &src[x.0 as usize..x.1 as usize];
    let behind = &src[close as usize..];
    let ends_well = !text.ends_with('`')
        || behind.is_empty()
        || behind.starts_with(['.', ')', ',', '\n'])
        || behind.starts_with("\r\n");
    ends_well && !(text.contains('\n') && breaks_outside_brackets(text))
}

fn breaks_outside_brackets(text: &str) -> bool {
    let mut depth = 0;
    lexer::lex(text).0.iter().any(|t| {
        match t.tok {
            Tok::Op("(" | "[" | "{") => depth += 1,
            Tok::Op(")" | "]" | "}") => depth -= 1,
            _ => {}
        }
        t.tok == Tok::Nl && depth == 0 && (t.pos.offset as usize) < text.len()
    })
}

/// A change by the offset where it starts.
enum Edit<'a> {
    /// Leaves out the text up to here.
    Drop(u32),
    /// The fields of a struct literal, which ends at `to`.
    Sort {
        fields: &'a [Span],
        order: &'a [usize],
        to: u32,
    },
}

/// Appends the text of `span` with its edits; each is taken out before it is written.
fn copy(src: &str, span: Span, edits: &mut BTreeMap<u32, Edit>, out: &mut String) {
    let (mut at, end) = span;
    while let Some(from) = edits.range(at..end).next().map(|(from, _)| *from) {
        out.push_str(&src[at as usize..from as usize]);
        at = match edits.remove(&from).expect("an edit starts there") {
            Edit::Sort { fields, order, to } => {
                sorted(src, fields, order, to, edits, out);
                to
            }
            Edit::Drop(to) => to,
        };
    }
    out.push_str(&src[at as usize..end as usize]);
}

/// The fields change places, the white space between them stays. Every one gets its comma right
/// behind it, as the end of a raw string needs it; the layout removes the last if it is too much.
fn sorted(
    src: &str,
    fields: &[Span],
    order: &[usize],
    to: u32,
    edits: &mut BTreeMap<u32, Edit>,
    out: &mut String,
) {
    let next = fields.iter().skip(1).map(|f| f.0).chain([to]);
    for ((place, next), k) in fields.iter().zip(next).zip(order) {
        copy(src, fields[*k], edits, out);
        out.push(',');
        out.push_str(&src[place.1 as usize..next as usize].replacen(',', "", 1));
    }
}
