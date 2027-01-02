//! Diagnostics for a terminal: the message, its place, the source line with the marked part, the
//! hint.

use std::collections::HashMap;

use crate::term::{is_combining, push_cells, width, Cell, Look, Stream, Style, Text};
use dif::diag::Diag;
use dif::{Source, Start};

/// Narrower excerpts say nothing.
pub const LEAST_COLUMNS: usize = 12;

/// The part of a source line that fits, and the columns of the marked part in it.
#[derive(Debug, PartialEq)]
pub struct Row {
    pub shown: String,
    from: usize,
    to: usize,
}

struct File {
    bytes: Vec<u8>,
    /// The end of each token by its offset.
    tokens: HashMap<usize, usize>,
}

impl File {
    fn new(bytes: Vec<u8>) -> File {
        let text = std::str::from_utf8(&bytes).unwrap_or_default();
        let (tokens, _) = dif::lexer::lex(text);
        let tokens = (tokens.iter())
            .map(|t| (t.pos.offset as usize, t.end as usize))
            .collect();
        File { bytes, tokens }
    }
}

/// The condition of the `assert` at `offset`, which `message` ends with, else the
/// token there.
pub fn condition_at(source: &[u8], offset: usize, message: &str) -> (usize, usize) {
    let file = File::new(source.to_vec());
    let end = file.tokens.get(&offset).copied().unwrap_or(offset);
    let condition = message.split_once(": ").map_or("", |(_, text)| text);
    let here = source.get(offset..).unwrap_or_default();
    if !condition.is_empty() && here.starts_with(condition.as_bytes()) {
        return (offset, offset + condition.len()); // an example is the condition itself
    }
    let call = [b"(", condition.as_bytes()].concat();
    let is_there = source
        .get(end..)
        .is_some_and(|rest| rest.starts_with(&call));
    if is_there && !condition.is_empty() {
        (end + 1, end + call.len())
    } else {
        (offset, end)
    }
}

/// Writes `diags` of the program that starts with `start`, whose other files are on disk.
pub fn print(diags: &[Diag], start: &Start, look: Look) {
    let mut files: HashMap<&str, Option<File>> = HashMap::new();
    let mut text = Text::new(look);
    for diag in diags {
        let file = files.entry(&diag.file).or_insert_with(|| {
            let bytes = if *diag.file == *start.path {
                Some(start.bytes.to_vec())
            } else {
                dif::Disk.read(diag.file.as_ref().as_ref()).ok()
            };
            bytes.map(File::new)
        });
        put(&mut text, diag, file.as_ref());
    }
    crate::term::print(Stream::Err, text);
}

fn put(text: &mut Text, diag: &Diag, file: Option<&File>) {
    let is_error = diag.severity() == "error";
    let style = if is_error { Style::Bad } else { Style::Strong };
    let place = format!("{}:{}:{}", diag.file, diag.pos.line, diag.pos.col);
    text.put(style, &format!("{}[{}]", diag.severity(), diag.code()))
        .put(Style::Strong, &format!(": {}", diag.msg))
        .end_line()
        .put(Style::Plain, "  ")
        .put(Style::Place, &place)
        .end_line();
    if let Some(file) = file {
        let offset = diag.pos.offset as usize;
        let end = marked_end(diag, file);
        put_excerpt(text, &file.bytes, diag.pos.line, (offset, end), style);
    }
    for (k, line) in diag.hint.iter().flat_map(|h| h.lines()).enumerate() {
        let start = if k == 0 { "  hint: " } else { "        " };
        text.put(Style::Minor, start).put(Style::Plain, line);
        text.end_line();
    }
    if let Some(example) = &diag.example {
        text.put(Style::Minor, "  example: ")
            .put(Style::Plain, &example.code)
            .end_line();
    }
    text.end_line();
}

/// A diagnostic knows only where it starts. The marked part is the longest of what is known to
/// start there: the token, the text its fix replaces, the code its message quotes.
fn marked_end(diag: &Diag, file: &File) -> usize {
    let offset = diag.pos.offset as usize;
    let token = file.tokens.get(&offset).copied();
    let fix = (diag.fix.iter())
        .find(|fix| fix.offset == diag.pos.offset)
        .map(|fix| fix.end as usize);
    let rest = file.bytes.get(offset..).unwrap_or_default();
    let quoted = (diag.msg.split('`').skip(1).step_by(2))
        .filter(|code| rest.starts_with(code.as_bytes()))
        .map(|code| offset + code.len())
        .max();
    [token, fix, quoted]
        .into_iter()
        .flatten()
        .max()
        .unwrap_or(offset)
}

/// Line `number` of `source` around the bytes `part`, with the part marked below it.
pub fn put_excerpt(
    text: &mut Text,
    source: &[u8],
    number: u32,
    part: (usize, usize),
    style: Style,
) {
    let number = number.to_string();
    let gutter = format!("  {} | ", " ".repeat(number.len()));
    let room = text.look.columns.saturating_sub(gutter.len() + 1);
    if room < LEAST_COLUMNS {
        return;
    }
    let row = row(source, part, room, text.look);
    text.put(Style::Minor, &format!("  {number} | "))
        .put_shown(Style::Plain, row.shown.trim_end())
        .end_line()
        .put(Style::Minor, &gutter)
        .put(Style::Plain, &" ".repeat(row.from))
        .put(style, &"^".repeat(row.to - row.from))
        .end_line();
}

/// The line of `source` that holds `part`, cut around it to `room` columns. Reads only as many
/// bytes as can matter: a line may be megabytes long.
pub fn row(source: &[u8], (from, to): (usize, usize), room: usize, look: Look) -> Row {
    const MOST_BYTES: usize = 8; // for one column: a letter with combining characters
    let from = from.min(source.len());
    let (start, is_cut_left) = line_start(source, from, room * MOST_BYTES);
    let (end, is_cut_right) = line_end(source, from, room * MOST_BYTES);
    let to = part_end(source, from, to.min(end), end);

    let mut cells = Vec::new();
    let text = |from: usize, to: usize| String::from_utf8_lossy(&source[from..to]);
    push_cells(&mut cells, &text(start, from), look.unicode);
    let mut first = width(&cells);
    let part = text(from, to);
    if part.starts_with(is_combining) {
        first -= cells.last().map_or(0, |cell| cell.width);
    }
    push_cells(&mut cells, &part, look.unicode);
    let last = width(&cells).max(first + 1);
    push_cells(&mut cells, &text(to, end), look.unicode);
    window(
        &cells,
        (first, last),
        (is_cut_left, is_cut_right),
        room,
        look,
    )
}

/// Where the line of `at` starts, or a character at most `most` bytes before `at` (then `true`).
fn line_start(source: &[u8], at: usize, most: usize) -> (usize, bool) {
    let low = at.saturating_sub(most);
    if let Some(k) = source[low..at].iter().rposition(|&b| b == b'\n') {
        return (low + k + 1, false);
    }
    (char_start(source, low, at), low > 0)
}

/// Where the line of `at` ends, or a character at most `most` bytes behind `at` (then `true`).
fn line_end(source: &[u8], at: usize, most: usize) -> (usize, bool) {
    let high = source.len().min(at + most);
    if let Some(k) = source[at..high].iter().position(|&b| b == b'\n') {
        let end = at + k;
        let has_return = k > 0 && source[end - 1] == b'\r';
        return (end - usize::from(has_return), false);
    }
    let is_cut = high < source.len();
    (
        if is_cut {
            char_start(source, high, high + 3)
        } else {
            high
        },
        is_cut,
    )
}

/// The first byte from `at` on, before `limit`, that is not inside a UTF-8 character.
fn char_start(source: &[u8], at: usize, limit: usize) -> usize {
    let is_inside = |&k: &usize| k < limit && source.get(k).is_some_and(|b| b & 0xc0 == 0x80);
    (at..).find(|k| !is_inside(k)).unwrap_or(at)
}

/// At least one character if the line has one; no spaces at the end.
fn part_end(source: &[u8], from: usize, to: usize, line_end: usize) -> usize {
    if from >= line_end {
        return from;
    }
    let one = char_start(source, from + 1, line_end);
    let part = source[from..to.max(from)].trim_ascii_end();
    one.max(from + part.len())
}

/// The cells that fit into `room` columns, with a mark where the line goes on.
fn window(
    cells: &[Cell],
    (first, last): (usize, usize),
    (is_cut_left, is_cut_right): (bool, bool),
    room: usize,
    look: Look,
) -> Row {
    let mark = look.cut_mark();
    let mark_width = mark.chars().count();
    let total = width(cells).max(last);
    // the part in the middle, unless the line starts or ends in the window
    let middle = first + (last - first).min(room / 2) / 2;
    let mut left = middle.saturating_sub(room / 2);
    if !is_cut_right {
        left = left.min(total.saturating_sub(room));
    }
    if !is_cut_left && last + mark_width <= room {
        left = 0;
    }
    let goes_on_left = is_cut_left || left > 0;
    let goes_on_right = is_cut_right || total > left + room;
    let low = left + if goes_on_left { mark_width } else { 0 };
    let high = left + room - if goes_on_right { mark_width } else { 0 };

    let mut shown = String::from(if goes_on_left { mark } else { "" });
    let mut at = 0;
    for cell in cells {
        let end = at + cell.width;
        if at >= low && end <= high {
            shown += &cell.text;
        } else {
            // half of a wide character
            shown += &" ".repeat(end.min(high).saturating_sub(at.max(low)));
        }
        at = end;
    }
    if goes_on_right {
        shown += mark;
    }
    let from = first.max(low) - left;
    Row {
        shown,
        from,
        to: (last.min(high).max(low) - left).max(from + 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOK: Look = Look {
        color: false,
        unicode: true,
        columns: 80,
    };

    /// The row of the first `part` in `line`, with the marker under it.
    fn marked(line: &str, part: &str, room: usize) -> (String, String) {
        let from = line.find(part).unwrap();
        let row = row(line.as_bytes(), (from, from + part.len()), room, LOOK);
        let marker = " ".repeat(row.from) + &"^".repeat(row.to - row.from);
        (row.shown, marker)
    }

    fn pair(shown: &str, marker: &str) -> (String, String) {
        (shown.to_string(), marker.to_string())
    }

    #[test]
    fn the_marker_stands_below_the_part_behind_any_characters() {
        assert_eq!(marked("\tab x", "x", 40), pair("    ab x", "       ^"));
        assert_eq!(marked("ab\tx", "x", 40), pair("ab  x", "    ^"));
        assert_eq!(marked("äöü xy", "xy", 40), pair("äöü xy", "    ^^"));
        assert_eq!(marked("日本 x", "x", 40), pair("日本 x", "     ^"));
        assert_eq!(marked("日本 x", "本", 40), pair("日本 x", "  ^^"));
        assert_eq!(marked("e\u{301}a x", "x", 40), pair("e\u{301}a x", "   ^"));
        assert_eq!(
            marked("ae\u{301} x", "\u{301}", 40),
            pair("ae\u{301} x", " ^")
        );
        assert_eq!(marked("\u{1b}x", "x", 40), pair("\\u{1b}x", "      ^"));
    }

    #[test]
    fn a_part_over_several_lines_is_marked_to_the_end_of_its_first_line() {
        assert_eq!(
            marked("a\nb cd\r\ne\n", "cd\r\ne", 40),
            pair("b cd", "  ^^")
        );
        assert_eq!(
            marked("var x = 5", "var x = ", 40),
            pair("var x = 5", "^^^^^^^")
        );
    }

    #[test]
    fn the_end_of_a_file_or_line_is_marked_behind_its_text() {
        let at = |source: &str, at: usize| {
            let row = row(source.as_bytes(), (at, at), 40, LOOK);
            (row.shown, row.from, row.to)
        };
        assert_eq!(at("ab", 2), ("ab".to_string(), 2, 3));
        assert_eq!(at("ab\n", 2), ("ab".to_string(), 2, 3));
        assert_eq!(at("ab\n", 3), (String::new(), 0, 1));
        assert_eq!(at("ab\n", 99), (String::new(), 0, 1));
        assert_eq!(at("", 0), (String::new(), 0, 1));
        assert_eq!(at("ab\r\nc", 2), ("ab".to_string(), 2, 3));
    }

    #[test]
    fn a_long_line_is_cut_around_the_part() {
        let line = format!("{}XY{}", "a".repeat(100), "b".repeat(100));
        let (shown, marker) = marked(&line, "XY", 20);
        assert_eq!(shown, "…aaaaaaaaXYbbbbbbbb…");
        assert_eq!(marker, "         ^^");
        let (shown, marker) = marked(&line, "aa", 20);
        assert_eq!(
            (shown.as_str(), marker.as_str()),
            ("aaaaaaaaaaaaaaaaaaa…", "^^")
        );
        let end = format!("{}Z", "a".repeat(100));
        let (shown, marker) = marked(&end, "Z", 20);
        assert_eq!(shown, format!("…{}Z", "a".repeat(18)));
        assert_eq!(marker.len(), 20);
        let (shown, marker) = marked(&line, &line[50..], 20);
        assert_eq!(shown, format!("…{}…", "a".repeat(18)));
        assert!(marker.starts_with(' ') && marker.len() == 19, "{marker}");
    }

    #[test]
    fn a_character_with_very_many_combining_ones_cuts_the_line_too() {
        let line = format!("abc{}X", "\u{301}".repeat(1000));
        let (shown, _) = marked(&line, "X", 20);
        assert!(shown.starts_with('…') && shown.ends_with('X'), "{shown}");
    }

    /// Every cut of a line with wide characters keeps to the columns and to the part.
    #[test]
    fn a_cut_line_never_passes_its_columns() {
        let line = "日x\tö".repeat(300);
        for (from, c) in line.char_indices() {
            for room in [LEAST_COLUMNS, 13, 40] {
                let row = row(line.as_bytes(), (from, from + c.len_utf8()), room, LOOK);
                let mut cells = Vec::new();
                push_cells(&mut cells, &row.shown, true);
                assert!(
                    width(&cells) <= room && row.to <= room,
                    "{from} {room} {row:?}"
                );
                let mut at = 0;
                let below = cells.iter().find(|cell| {
                    at += cell.width;
                    at > row.from
                });
                let expected = if c == '\t' { ' ' } else { c };
                assert_eq!(below.map(|c| c.text.as_str()), Some(&*expected.to_string()));
            }
        }
    }

    #[test]
    fn a_line_of_megabytes_is_read_only_around_the_part() {
        let mut line = "日".repeat(1_000_000);
        line.insert(1_500_000, 'x');
        let row = row(line.as_bytes(), (1_500_000, 1_500_001), 21, LOOK);
        assert_eq!(row.shown, "… 日日日日x日日日日 …");
        assert_eq!((row.from, row.to), (10, 11));
    }
}
