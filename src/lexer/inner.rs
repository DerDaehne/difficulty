//! Where the `{…}` of a string ends (spec §1.4), found before its tokens are read: a string in
//! it has an end of its own, and braces in it count in pairs.

use super::KEYWORDS;
use crate::parser::MAX_DEPTH;

pub(super) type Chars = [(usize, char)];

/// What the characters behind the `{` tell.
#[derive(Debug, PartialEq)]
pub(super) enum End {
    /// The index of its `}`.
    Closed(usize),
    /// The line ends first.
    Line,
    /// At this `"` the string around it ends, because no value can hold it there.
    Outer(usize),
    /// The string that starts at this `"` has no end.
    Inner(usize),
    /// A raw string starts here.
    Raw(usize),
    TooDeep,
}

/// What stands directly before a character, blanks aside.
#[derive(Clone, Copy, PartialEq)]
enum Before {
    /// The end of a value: nothing but an operator, a bracket or a `.` may follow.
    Value,
    /// The end of the string that starts at this index.
    Text(usize),
    Other,
}

/// Reads the value behind a `{`, from the index `i`; `depth` counts the strings around it.
pub(super) fn end_of_value(chars: &Chars, i: usize, depth: u32) -> End {
    let mut swallowed = None;
    let end = read_value(chars, i, depth, &mut swallowed);
    if let (End::Closed(brace), Some(text)) = (&end, swallowed) {
        // the `"` behind the `}` was taken for the end of a string in the value
        if end_of_text(chars, brace + 1, depth).is_err() {
            return End::Inner(text);
        }
    }
    end
}

/// `swallowed` becomes the first string in the value that holds a single `}`, which no right
/// program has.
fn read_value(chars: &Chars, mut i: usize, depth: u32, swallowed: &mut Option<usize>) -> End {
    if depth > MAX_DEPTH {
        return End::TooDeep;
    }
    let mut before = Before::Other;
    let mut first_text = None;
    let (mut braces, mut others) = (0, 0);
    while let Some(c) = at(chars, i).filter(|&c| c != '\n') {
        if let Before::Text(start) = before {
            if !c.is_whitespace() && !may_follow_a_text(chars, i) {
                return End::Outer(start);
            }
        }
        let mut next = i + 1;
        match c {
            '}' if braces == 0 => return End::Closed(i),
            '"' if before == Before::Value => return End::Outer(i),
            '"' => match end_of_text(chars, i + 1, depth) {
                Ok((end, single_brace)) => {
                    if single_brace {
                        swallowed.get_or_insert(i);
                    }
                    first_text.get_or_insert(i);
                    (before, next) = (Before::Text(i), end);
                }
                Err(End::TooDeep) => return End::TooDeep,
                Err(_) => return End::Inner(first_text.unwrap_or(i)),
            },
            '`' => return End::Raw(i),
            '\'' => {
                next = end_of_rune(chars, i);
                before = Before::Value;
            }
            '(' | '[' => (before, others) = (Before::Other, others + 1),
            '{' => (before, braces) = (Before::Other, braces + 1),
            '}' => (before, braces) = (Before::Value, braces - 1),
            ')' | ']' => match first_text {
                Some(start) if others == 0 => return End::Outer(start),
                _ => (before, others) = (Before::Value, others - 1),
            },
            // `\"` is read as the `"` it stands for and reported later
            '\\' => (before, next) = (Before::Other, i + 2),
            _ if c.is_whitespace() => {}
            _ if is_word(c) => {
                next = end_of_word(chars, i);
                before = match is_operator(&chars[i..next]) {
                    true => Before::Other,
                    false => Before::Value,
                };
            }
            _ => before = Before::Other,
        }
        i = next;
    }
    match first_text {
        Some(start) => End::Inner(start),
        None => End::Line,
    }
}

/// From `i` on inside a string: the index behind its `"` and whether it holds a single `}`, or
/// what keeps it from ending on its line.
fn end_of_text(chars: &Chars, mut i: usize, depth: u32) -> Result<(usize, bool), End> {
    let mut single_brace = false;
    loop {
        match at(chars, i).unwrap_or('\n') {
            '\n' => return Err(End::Line),
            '"' => return Ok((i + 1, single_brace)),
            '\\' if at(chars, i + 1) == Some('u') && at(chars, i + 2) == Some('{') => {
                i = end_of_unicode_escape(chars, i + 3);
            }
            '\\' => i += 2,
            '{' => match read_value(chars, i + 1, depth + 1, &mut None) {
                End::Closed(end) => i = end + 1,
                broken => return Err(broken),
            },
            c => {
                single_brace |= c == '}';
                i += 1;
            }
        }
    }
}

fn end_of_unicode_escape(chars: &Chars, i: usize) -> usize {
    let digits = line_from(chars, i).take_while(char::is_ascii_hexdigit);
    let end = i + digits.count();
    end + usize::from(at(chars, end) == Some('}'))
}

/// The index behind the rune literal at `i`; a `'` that starts none counts alone.
fn end_of_rune(chars: &Chars, i: usize) -> usize {
    let close = match at(chars, i + 1) {
        Some('\\') if at(chars, i + 2) == Some('u') => {
            let line = chars[i + 1..].iter().take_while(|(_, c)| *c != '\n');
            line.clone()
                .position(|&(_, c)| c == '\'')
                .map(|n| i + 1 + n)
        }
        Some('\\') => Some(i + 3),
        _ => Some(i + 2),
    };
    match close.filter(|&k| at(chars, k) == Some('\'')) {
        Some(k) => k + 1,
        None => i + 1,
    }
}

/// Two values never stand side by side: behind a string comes an operator, a `.name`, a word
/// like `else`, or the end of something.
fn may_follow_a_text(chars: &Chars, i: usize) -> bool {
    let next = at(chars, i + 1);
    match at(chars, i) {
        Some('"' | '\'' | '{' | '(') => false,
        Some('.') => next.is_some_and(char::is_alphabetic),
        Some('!') => next == Some('='),
        Some('?') => next == Some('?'),
        Some(c) if is_word(c) => is_operator(&chars[i..end_of_word(chars, i)]),
        _ => true,
    }
}

fn end_of_word(chars: &Chars, i: usize) -> usize {
    let word = chars[i..].iter().take_while(|(_, c)| is_word(*c));
    i + word.count()
}

/// A word a value may stand behind: a keyword that is no value itself.
fn is_operator(word: &Chars) -> bool {
    let word: String = word.iter().map(|(_, c)| c).collect();
    KEYWORDS.contains(&word.as_str()) && !["true", "false", "none", "self"].contains(&word.as_str())
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn at(chars: &Chars, i: usize) -> Option<char> {
    chars.get(i).map(|&(_, c)| c)
}

/// Does the string end at the `"` at `i`? Then the line goes on like behind a string, and every
/// string on the rest of it is closed. Otherwise one `"` is missing or too many.
pub(super) fn string_ends_at(chars: &Chars, i: usize) -> bool {
    let rest: Vec<char> = line_from(chars, i + 1).collect();
    let follows = rest.iter().find(|c| !c.is_whitespace());
    !follows.is_some_and(|&c| is_word(c) || c == '"') && count_quotes(&rest).is_multiple_of(2)
}

fn count_quotes(line: &[char]) -> usize {
    let mut escaped = false;
    let quotes = line.iter().filter(|&&c| {
        let counts = c == '"' && !escaped;
        escaped = c == '\\' && !escaped;
        counts
    });
    quotes.count()
}

/// The characters from `i` to the end of the line.
pub(super) fn line_from(chars: &Chars, i: usize) -> impl Iterator<Item = char> + '_ {
    let rest = chars.get(i..).unwrap_or_default();
    rest.iter().map(|&(_, c)| c).take_while(|&c| c != '\n')
}

/// The index behind the `}` that closes the value of a broken string, or the end of the line.
/// Where a `{` in between has no `}`, the first `}` counts.
pub(super) fn skip_to_brace(chars: &Chars, i: usize) -> usize {
    let mut open = 0;
    let closes = |&(_, c): &(usize, char)| {
        open += i32::from(c == '{') - i32::from(c == '}');
        open < 0
    };
    let line: Vec<(usize, char)> = line_from(chars, i).enumerate().collect();
    let found = line.iter().position(closes);
    let end = found.or_else(|| line.iter().position(|&(_, c)| c == '}'));
    i + end.map_or(line.len(), |n| n + 1)
}

/// The first `}` of the code from `i` to the end of the line that closes no `{` of it.
pub(super) fn unmatched_brace(chars: &Chars, mut i: usize) -> Option<usize> {
    let mut open = 0;
    while let Some(c) = at(chars, i).filter(|&c| c != '\n') {
        match c {
            '"' => {
                i = end_of_text(chars, i + 1, 0).map_or(i + 1, |(end, _)| end);
                continue;
            }
            '\'' => {
                i = end_of_rune(chars, i);
                continue;
            }
            '/' if at(chars, i + 1) == Some('/') => return None,
            '{' => open += 1,
            '}' if open == 0 => return Some(i),
            '}' => open -= 1,
            _ => {}
        }
        i += 1;
    }
    None
}

/// The characters of a value with its strings and runes left out, each with its byte offset.
pub(super) fn code(text: &str) -> Vec<(usize, char)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(c) = at(&chars, i) {
        i = match c {
            '"' => end_of_text(&chars, i + 1, 0).map_or(i + 1, |(end, _)| end),
            '\'' => end_of_rune(&chars, i),
            '\\' => {
                out.extend(chars.iter().skip(i).take(2));
                i + 2
            }
            _ => {
                out.push(chars[i]);
                i + 1
            }
        };
    }
    out
}
