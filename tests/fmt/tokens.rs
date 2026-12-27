//! Compares the tokens before and after `dif fmt`. Every difference must be one that a canonical
//! form allows at exactly that place.

use std::collections::HashSet;

use dif::lexer::{self, Tok};

struct Word<'a> {
    text: &'a str,
    line: u32,
}

/// The tokens; the end of a statement is a line break, the last one left out.
fn words(src: &str) -> Vec<Word<'_>> {
    let toks = lexer::lex(src).0;
    let mut all: Vec<Word> = toks
        .iter()
        .map(|t| Word {
            text: match t.tok {
                Tok::Nl => "\n",
                _ => &src[t.pos.offset as usize..t.end as usize],
            },
            line: t.pos.line,
        })
        .filter(|w| !w.text.is_empty())
        .collect();
    if all.last().is_some_and(|w| w.text == "\n") {
        all.pop();
    }
    all
}

pub fn same(a: &str, b: &str) -> bool {
    let texts = |src| words(src).iter().map(|w| w.text.to_string()).collect();
    let (a, b): (Vec<String>, Vec<String>) = (texts(a), texts(b));
    a == b
}

/// The first difference between `old` and `new` that no form explains.
pub fn unexplained(old: &str, new: &str) -> Option<String> {
    let (old, new) = (words(old), words(new));
    let mut c = Compared {
        old: &old,
        new: &new,
        i: 0,
        j: 0,
        gone: HashSet::new(),
    };
    while c.i < old.len() || c.j < new.len() {
        if !(c.dropped_closer()
            || c.dropped_type()
            || c.dropped_parenthesis()
            || c.equal()
            || c.explained())
        {
            let near = |w: &[Word], at: usize| -> Vec<String> {
                let from = at.saturating_sub(3);
                w[from..].iter().take(8).map(|w| w.text.into()).collect()
            };
            return Some(format!("{:?} from {:?}", near(&new, c.j), near(&old, c.i)));
        }
    }
    None
}

struct Compared<'a> {
    old: &'a [Word<'a>],
    new: &'a [Word<'a>],
    i: usize,
    j: usize,
    /// Closing parentheses in `old` whose opening one was left out.
    gone: HashSet<usize>,
}

fn at<'a>(words: &[Word<'a>], k: usize) -> &'a str {
    words.get(k).map_or("", |w| w.text)
}

fn before<'a>(words: &[Word<'a>], k: usize) -> &'a str {
    k.checked_sub(1).map_or("", |k| at(words, k))
}

fn is_closer(text: &str) -> bool {
    matches!(text, ")" | "]" | "}")
}

fn closer_of(words: &[Word], open: usize) -> usize {
    let mut depth = 0;
    for (k, word) in words.iter().enumerate().skip(open) {
        depth += i32::from(matches!(word.text, "(" | "[" | "{"));
        depth -= i32::from(is_closer(word.text));
        if depth == 0 {
            return k;
        }
    }
    words.len()
}

/// The innermost bracket open at `k`.
fn opener_of(words: &[Word], k: usize) -> Option<usize> {
    let mut depth = 0;
    (0..k).rev().find(|&k| {
        depth += i32::from(is_closer(words[k].text));
        depth -= i32::from(matches!(words[k].text, "(" | "[" | "{"));
        depth < 0
    })
}

fn in_enum(words: &[Word], k: usize) -> bool {
    let Some(open) = opener_of(words, k).filter(|&o| words[o].text == "{") else {
        return false;
    };
    let head = words[..open].iter().rposition(|w| w.text == "\n");
    let head = head.map_or(0, |k| k + 1);
    at(words, head) == "enum" || at(words, head) == "pub" && at(words, head + 1) == "enum"
}

impl Compared<'_> {
    fn dropped_closer(&mut self) -> bool {
        let dropped = self.gone.remove(&self.i);
        self.i += usize::from(dropped);
        dropped
    }

    fn dropped_type(&mut self) -> bool {
        let name = self.pattern_name().filter(|&k| k > self.i);
        self.i = name.unwrap_or(self.i);
        name.is_some()
    }

    /// The outer ones of several are those left out.
    fn dropped_parenthesis(&mut self) -> bool {
        let run = |w: &[Word], k: usize| w[k..].iter().take_while(|w| w.text == "(").count();
        let fewer = run(self.old, self.i) > run(self.new, self.j);
        let dropped = fewer && self.left_out_parentheses();
        if dropped {
            self.gone.insert(closer_of(self.old, self.i));
            self.i += 1;
        }
        dropped
    }

    fn equal(&mut self) -> bool {
        let equal = at(self.old, self.i) == at(self.new, self.j)
            && self.i < self.old.len()
            && self.j < self.new.len();
        self.i += usize::from(equal);
        self.j += usize::from(equal);
        equal
    }

    /// Steps over one difference that a form allows here.
    fn explained(&mut self) -> bool {
        if self.variant_on_its_own_line() {
            (self.i, self.j) = (self.i + 1, self.j + 1);
        } else if self.dropped_comma()
            || edge_of_block(self.old, self.i)
            || self.break_before_last_comma()
        {
            self.i += 1;
        } else if self.added_comma() || edge_of_block(self.new, self.j) {
            self.j += 1;
        } else {
            return false;
        }
        true
    }

    fn variant_on_its_own_line(&self) -> bool {
        at(self.old, self.i) == "," && at(self.new, self.j) == "\n" && in_enum(self.old, self.i)
    }

    /// `if (…) {`, `for … in (…) {`, or the type `[](…)`, `?(…)`, `map[(…)]`.
    fn left_out_parentheses(&self) -> bool {
        if at(self.old, self.i) != "(" {
            return false;
        }
        let close = closer_of(self.old, self.i);
        let first = (0..self.i).rev().find(|&k| self.old[k].text != "(");
        let first = first.map_or("", |k| self.old[k].text);
        let behind = self.old[close..].iter().find(|w| w.text != ")");
        let header = matches!(first, "if" | "while" | "in" | "switch")
            && behind.is_some_and(|w| w.text == "{");
        let inner = &self.old[self.i + 1..close];
        let of_type = matches!(first, "]" | "?" | "[")
            && (before(self.old, self.i) == "(" || !inner.iter().any(|w| w.text == "!"));
        header || of_type
    }

    /// The name behind a type in `case E.V(int w, …):`.
    fn pattern_name(&self) -> Option<usize> {
        let open = opener_of(self.old, self.i)?;
        let line = self.old[..open].iter().rposition(|w| w.text == "\n")?;
        let starts = matches!(before(self.old, self.i), "(" | ",");
        if at(self.old, line + 1) != "case" || !starts {
            return None;
        }
        let name = at(self.new, self.j);
        (self.i..closer_of(self.old, open)).find(|&k| {
            at(self.old, k) == name
                && opener_of(self.old, k) == Some(open)
                && matches!(at(self.old, k + 1), "," | ")")
        })
    }

    /// The last comma before a closing bracket: none on one line.
    fn dropped_comma(&self) -> bool {
        let one_line =
            is_closer(at(self.new, self.j)) && self.new[self.j].line == self.new[self.j - 1].line;
        let last = self.old[self.i + 1..].iter().find(|w| w.text != "\n");
        let last_of_enum = in_enum(self.old, self.i) && edge_of_block(self.new, self.j);
        at(self.old, self.i) == ","
            && last.is_some_and(|w| is_closer(w.text))
            && (one_line || last_of_enum)
    }

    /// `{x: 1`, a line break and `, }`: the comma moves up.
    fn break_before_last_comma(&self) -> bool {
        at(self.old, self.i) == "\n"
            && at(self.old, self.i + 1) == ","
            && is_closer(at(self.old, self.i + 2))
    }

    /// The last comma before a closing bracket that starts a line.
    fn added_comma(&self) -> bool {
        at(self.new, self.j) == ","
            && is_closer(at(self.new, self.j + 1))
            && self.new[self.j + 1].line > self.new[self.j].line
    }
}

/// A line break directly behind `{` or before `}`.
fn edge_of_block(words: &[Word], k: usize) -> bool {
    at(words, k) == "\n" && (before(words, k) == "{" || at(words, k + 1) == "}")
}
