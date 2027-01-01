//! Spans of time: a whole number directly before a unit is an `int` in nanoseconds (spec §1.4).

use super::{Lexer, Tok, Token, Unit};
use crate::diag::Pos;

const SECOND: u64 = 1_000_000_000;

/// The units with their nanoseconds and the word for them in messages, the longest first.
const UNITS: [(&str, u64, &str); 7] = [
    ("d", 24 * 60 * 60 * SECOND, "days"),
    ("h", 60 * 60 * SECOND, "hours"),
    ("min", 60 * SECOND, "minutes"),
    ("s", SECOND, "seconds"),
    ("ms", 1_000_000, "milliseconds"),
    ("us", 1000, "microseconds"),
    ("ns", 1, "nanoseconds"),
];

/// Other spellings. `M` is missing: it may as well stand for a million.
const MISSPELLED: [(&str, &str); 23] = [
    ("day", "d"),
    ("hr", "h"),
    ("hrs", "h"),
    ("hour", "h"),
    ("m", "min"),
    ("mins", "min"),
    ("minute", "min"),
    ("sec", "s"),
    ("secs", "s"),
    ("second", "s"),
    ("msec", "ms"),
    ("msecs", "ms"),
    ("milli", "ms"),
    ("millis", "ms"),
    ("millisecond", "ms"),
    ("usec", "us"),
    ("usecs", "us"),
    ("µs", "us"),
    ("μs", "us"),
    ("microsecond", "us"),
    ("nsec", "ns"),
    ("nanos", "ns"),
    ("nanosecond", "ns"),
];

/// An integer as it is written: `5s` for 5 000 000 000 with the unit `s`.
pub fn int_text(value: i128, unit: Unit) -> String {
    match unit {
        Some(u) => format!("{}{u}", value / i128::from(unit_size(u))),
        None => value.to_string(),
    }
}

/// The nanoseconds of one `unit`.
pub fn unit_size(unit: &str) -> u64 {
    UNITS.iter().find(|u| u.0 == unit).map_or(1, |u| u.1)
}

fn exact(word: &str) -> Unit {
    UNITS.iter().find(|u| u.0 == word).map(|u| u.0)
}

/// The unit that `word` means, and how many of it one `word` is: a week is seven days.
fn meant(word: &str) -> Option<(&'static str, u64)> {
    if let Some(unit) = exact(word) {
        return Some((unit, 1));
    }
    let lower = word.to_lowercase();
    if matches!(&*lower, "w" | "week" | "weeks") {
        return Some(("d", 7));
    }
    let named = UNITS.iter().find(|u| u.2 == lower).map(|u| u.0);
    let other = MISSPELLED.iter().find(|m| m.0 == lower).map(|m| m.1);
    let unit = exact(&lower).or(named).or(other);
    unit.filter(|_| word != "M").map(|u| (u, 1))
}

/// `1h30min`, written as one word: numbers that each have a unit, two or more.
fn is_sum(word: &str) -> bool {
    let mut rest = word;
    let mut parts = 0;
    while rest.starts_with(|c: char| c.is_ascii_digit()) {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == '_');
        let end = rest.find(|c: char| !c.is_ascii_alphabetic());
        let (unit, behind) = rest.split_at(end.unwrap_or(rest.len()));
        if exact(unit).is_none() {
            return false;
        }
        rest = behind;
        parts += 1;
    }
    rest.is_empty() && parts > 1
}

/// The number before a unit: `007_` is `7`.
fn plain(number: &str) -> &str {
    let number = number.trim_start_matches(['0', '_']).trim_end_matches('_');
    if number.is_empty() {
        "0"
    } else {
        number
    }
}

/// `times` the decimal number `number` in units of `size` nanoseconds, if that is whole.
fn nanoseconds(number: &str, size: u64) -> Option<u128> {
    let digits = number.replace('_', "");
    let (whole, fraction) = digits.split_once('.').unwrap_or((&digits, ""));
    let fraction = fraction.trim_end_matches('0');
    let all: u128 = format!("{whole}{fraction}").parse().ok()?;
    let parts = 10u128.checked_pow(u32::try_from(fraction.len()).ok()?)?;
    let product = all.checked_mul(u128::from(size))?;
    (product % parts == 0).then_some(product / parts)
}

/// `n` nanoseconds in the longest unit that leaves a whole number: `1_500ms`.
fn shortest(n: u128) -> String {
    let fits = |u: &&(&str, u64, &str)| n.is_multiple_of(u128::from(u.1));
    let (unit, size, _) = UNITS.iter().find(fits).unwrap_or(&UNITS[6]);
    format!("{}{unit}", with_underscores(n / u128::from(*size)))
}

fn with_underscores(n: u128) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('_');
        }
        out.push(c);
    }
    out
}

/// What is wrong with a span: id, what the message says behind the text, and the text that is
/// right, if it is clear.
type Fault = (&'static str, String, Option<String>);

fn fault(number: &str, word: &str, unit: &'static str, times: u64) -> Option<Fault> {
    let size = unit_size(unit) * times;
    if number.contains(['.', 'e']) {
        let right = nanoseconds(number, size).filter(|&n| n <= i64::MAX as u128);
        let msg = "is not a number: only a whole number takes a unit of time".to_string();
        return Some(("L8.unit_fraction", msg, right.map(shortest)));
    }
    let number = plain(number);
    let Some(n) = nanoseconds(number, size).filter(|&n| n <= i64::MAX as u128) else {
        let most = with_underscores(u128::from(i64::MAX as u64 / unit_size(unit)));
        let msg = format!("is too long: an int holds at most {most}{unit}");
        return Some(("L4.span_too_big", msg, None));
    };
    if times > 1 {
        let msg = "is not a number: there is no unit for weeks".to_string();
        return Some(("L8.unit_name", msg, Some(shortest(n))));
    }
    if word != unit {
        let long = UNITS.iter().find(|u| u.0 == unit).map_or("", |u| u.2);
        let msg = format!("is not a number: the unit for {long} is `{unit}`");
        return Some(("L8.unit_name", msg, Some(format!("{number}{unit}"))));
    }
    None
}

impl Lexer<'_> {
    /// The unit behind the number that starts at `p` and ends here; `false` if none follows.
    pub(super) fn unit(&mut self, p: Pos) -> bool {
        let word = self.word_ahead();
        let number = self.text_from(p.offset);
        if is_sum(&format!("{number}{word}")) {
            // the next number starts behind this unit, `split_spans` reports them together
            let letters = word.find(|c: char| c.is_ascii_digit());
            let unit = exact(&word[..letters.unwrap_or(word.len())]);
            return self.push_span(p, number, unit.unwrap_or("s"));
        }
        let Some((unit, times)) = meant(&word) else {
            return false;
        };
        let found = fault(&number.to_lowercase(), &word, unit, times);
        self.skip_word();
        let written = self.text_from(p.offset);
        let Some((id, msg, right)) = found else {
            self.misplaced_digits(p, number, unit);
            self.push_int_token(p, number, unit);
            return true;
        };
        let hint = match &right {
            Some(right) => Some(format!("write {right}")),
            None if id == "L8.unit_fraction" => Some("write it like 1_500ms".to_string()),
            None => None,
        };
        self.err(id, p, format!("`{written}` {msg}"), hint.as_deref());
        if let Some(right) = right {
            self.fix_last(p.offset, self.byte(), right);
        }
        self.push(Tok::Int(0, Some(unit)), p);
        true
    }

    /// `0xffs`: a unit stands only behind a decimal number.
    pub(super) fn unit_behind_prefix(&mut self, p: Pos, digits: &str, radix: u32) -> bool {
        let word = self.word_ahead();
        let (Some(unit), Ok(n)) = (exact(&word), u64::from_str_radix(digits, radix)) else {
            return false;
        };
        self.skip_word();
        let kind = if radix == 16 { "hex" } else { "binary" };
        let written = self.text_from(p.offset);
        let first = &word[..1];
        let msg = format!("`{written}` contains `{first}`, which is not a {kind} digit");
        let hint = format!("write {n}{unit}: a unit stands only behind a decimal number");
        self.err("L8.bad_digit", p, msg, Some(&hint));
        self.fix_last(p.offset, self.byte(), format!("{n}{unit}"));
        self.push(Tok::Int(0, Some(unit)), p);
        true
    }

    fn word_ahead(&self) -> String {
        (self.chars[self.i..].iter())
            .map(|&(_, c)| c)
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect()
    }

    fn push_span(&mut self, p: Pos, number: &str, unit: &'static str) -> bool {
        for _ in unit.chars() {
            self.adv();
        }
        self.push_int_token(p, number, unit);
        true
    }

    fn push_int_token(&mut self, p: Pos, number: &str, unit: &'static str) {
        let n = nanoseconds(plain(number), unit_size(unit)).unwrap_or(0);
        self.push(Tok::Int(n, Some(unit)), p);
    }

    /// `05s` and `5_s`.
    fn misplaced_digits(&mut self, p: Pos, number: &str, unit: &'static str) {
        let right = format!("{}{unit}", plain(number));
        let written = self.text_from(p.offset);
        if number.ends_with('_') {
            self.apart(p, self.byte(), written, &right);
        } else if number.len() > 1 && number.starts_with('0') {
            let msg = format!("the number `{written}` starts with a zero");
            self.err("L8.leading_zero", p, msg, Some(&format!("write {right}")));
        }
    }

    fn apart(&mut self, p: Pos, end: u32, written: &str, right: &str) {
        let msg = format!("`{written}` is not a number: a unit directly follows the digits");
        let hint = format!("write {right}");
        self.err("L8.unit_apart", p, msg, Some(&hint));
        self.fix_last(p.offset, end, right);
    }

    /// Spans that are several tokens: `5 s` and `2min 30s` become one, with one message.
    pub(super) fn split_spans(&mut self) {
        let mut i = 0;
        while i + 1 < self.toks.len() {
            if matches!(self.toks[i].tok, Tok::Int(_, Some(_))) {
                self.sum_of_spans(i);
            } else if let Some(unit) = self.unit_behind_blank(i) {
                self.join_unit(i, unit);
            }
            i += 1;
        }
    }

    fn sum_of_spans(&mut self, i: usize) {
        let line = self.toks[i].pos.line;
        let more = |t: &&Token| matches!(t.tok, Tok::Int(_, Some(_))) && t.pos.line == line;
        let n = self.toks[i..].iter().take_while(more).count();
        if n == 1 {
            return;
        }
        let run = &self.toks[i..i + n];
        let (p, end) = (run[0].pos, run[n - 1].end);
        let parts: Vec<&str> = run
            .iter()
            .map(|t| self.between(t.pos.offset, t.end))
            .collect();
        let right = parts.join(" + ");
        let alone = (i == 0 || self.is_edge(i - 1)) && self.is_edge(i + n);
        let msg = format!(
            "`{}` is not a number: a number has one unit",
            self.between(p.offset, end)
        );
        self.toks[i].end = end;
        self.toks.drain(i + 1..i + n);
        self.err("L8.unit_sum", p, msg, Some(&format!("write {right}")));
        if alone {
            self.fix_last(p.offset, end, right);
        }
    }

    /// Is the token a border over which no operator binds: what stands at it can become a sum?
    fn is_edge(&self, i: usize) -> bool {
        matches!(
            self.toks[i].tok,
            Tok::Op(
                "(" | ")"
                    | "["
                    | "]"
                    | "{"
                    | "}"
                    | ","
                    | ":"
                    | "="
                    | "=="
                    | "<"
                    | ">"
                    | "<="
                    | ">="
            ) | Tok::Kw("return")
                | Tok::Nl
                | Tok::Eof
        )
    }

    fn between(&self, from: u32, to: u32) -> &str {
        &self.src[(from - self.base) as usize..(to - self.base) as usize]
    }

    /// The unit in `5 s`, where the program has nothing that is called `s`.
    fn unit_behind_blank(&self, i: usize) -> Option<(&'static str, u64)> {
        let [number, word, next] = self.toks.get(i..i + 3)? else {
            return None;
        };
        let (Tok::Int(_, None), Tok::Ident(name)) = (&number.tok, &word.tok) else {
            return None;
        };
        let called = matches!(next.tok, Tok::Op("(" | "." | "[" | "{" | "="));
        let decimal = !self
            .between(number.pos.offset, number.end)
            .starts_with("0x")
            && !self
                .between(number.pos.offset, number.end)
                .starts_with("0b");
        if self.fragment || called || !decimal || number.pos.line != word.pos.line {
            return None;
        }
        meant(name).filter(|_| !self.is_name(name))
    }

    /// Does `word` stand anywhere else than behind a number or a dot?
    fn is_name(&self, word: &str) -> bool {
        let is_word = |t: &Token| matches!(&t.tok, Tok::Ident(n) if n == word);
        let free = |t: Option<&Token>| {
            !t.is_some_and(|t| matches!(t.tok, Tok::Op(".") | Tok::Int(_, None)))
        };
        (self.toks.iter().enumerate())
            .any(|(k, t)| is_word(t) && free(k.checked_sub(1).map(|b| &self.toks[b])))
    }

    fn join_unit(&mut self, i: usize, (unit, times): (&'static str, u64)) {
        let (p, end) = (self.toks[i].pos, self.toks[i + 1].end);
        let number = self.between(p.offset, self.toks[i].end).to_string();
        let written = self.between(p.offset, end).to_string();
        let value = nanoseconds(plain(&number), unit_size(unit) * times);
        let Some(n) = value.filter(|&n| n <= i64::MAX as u128) else {
            return;
        };
        let right = match times {
            1 => format!("{}{unit}", plain(&number)),
            _ => shortest(n),
        };
        self.toks[i].tok = Tok::Int(n, Some(unit));
        self.toks[i].end = end;
        self.toks.remove(i + 1);
        self.apart(p, end, &written, &right);
    }
}
