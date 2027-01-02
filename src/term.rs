//! What `dif` writes to a terminal: the one place for colours, symbols and widths. Text for a
//! pipe, a file or CI only passes through `write_out`.

use std::collections::VecDeque;
use std::io::{ErrorKind, IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::char_table::{COMBINING, HIDDEN, WIDE};
use crate::status_line;

mod c {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub const TIOCGWINSZ: std::ffi::c_ulong = 0x5413;
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    pub const TIOCGWINSZ: std::ffi::c_ulong = 0x4008_7468;

    extern "C" {
        pub fn ioctl(fd: i32, request: std::ffi::c_ulong, ...) -> i32;
    }
}

const TAB: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stream {
    Out,
    Err,
}

/// What the terminal behind a stream can show.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub color: bool,
    pub unicode: bool,
    pub columns: usize,
}

/// Every colour has one meaning.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    Plain,
    Strong,
    /// Less important: line numbers, separators.
    Minor,
    Bad,
    Good,
    /// Where something is.
    Place,
}

impl Style {
    /// Only the 16 standard colours: the user's theme makes them readable.
    fn code(self) -> &'static str {
        match self {
            Style::Plain => "",
            Style::Strong => "1",
            Style::Minor => "2",
            Style::Bad => "1;31",
            Style::Good => "32",
            Style::Place => "1;34",
        }
    }
}

static FOR_MACHINES: AtomicBool = AtomicBool::new(false);

/// With `--json` everything is written as into a pipe.
pub fn write_for_machines() {
    FOR_MACHINES.store(true, Ordering::Relaxed);
}

/// The reader sees both streams, so what the last line says needs no second line.
pub fn shows_both_streams() -> bool {
    Stream::Out.look().is_some() && Stream::Err.look().is_some()
}

impl Stream {
    /// `None` if the stream is not a terminal: then the text stays plain.
    pub fn look(self) -> Option<Look> {
        let (terminal, fd) = match self {
            Stream::Out => (std::io::stdout().is_terminal(), 1),
            Stream::Err => (std::io::stderr().is_terminal(), 2),
        };
        let is_styled = terminal && !FOR_MACHINES.load(Ordering::Relaxed);
        is_styled.then(|| Look {
            color: is_unset("NO_COLOR") && !is_dumb(),
            unicode: has_utf8_locale(),
            columns: columns(fd),
        })
    }
}

fn is_unset(name: &str) -> bool {
    std::env::var_os(name).is_none_or(|value| value.is_empty())
}

/// A terminal that knows no escape sequences.
pub fn is_dumb() -> bool {
    is_unset("TERM") || std::env::var_os("TERM").is_some_and(|term| term == "dumb")
}

fn has_utf8_locale() -> bool {
    let set = ["LC_ALL", "LC_CTYPE", "LANG"]
        .into_iter()
        .find(|name| !is_unset(name));
    let locale = set.and_then(|name| std::env::var(name).ok());
    let locale = locale.unwrap_or_default().to_lowercase();
    locale.contains("utf-8") || locale.contains("utf8")
}

/// The smaller of the window and `COLUMNS`: a longer line would wrap.
fn columns(fd: i32) -> usize {
    let mut size = [0u16; 4];
    let known = unsafe { c::ioctl(fd, c::TIOCGWINSZ, size.as_mut_ptr()) } == 0;
    let window = known.then_some(size[1] as usize);
    let wanted = std::env::var("COLUMNS").ok().and_then(|c| c.parse().ok());
    let known = [window, wanted].into_iter().flatten().filter(|&c| c > 0);
    known.min().unwrap_or(80)
}

/// One character as shown, with the combining ones behind it.
pub struct Cell {
    pub text: String,
    pub width: usize,
}

fn is_in(table: &[(u32, u32)], c: char) -> bool {
    let c = c as u32;
    let next = table.partition_point(|&(_, last)| last < c);
    table.get(next).is_some_and(|&(first, _)| first <= c)
}

/// Asks the terminal to show the character before it in colour: how wide is anyone's guess.
const EMOJI_SELECTOR: char = '\u{fe0f}';

pub fn is_combining(c: char) -> bool {
    !c.is_ascii() && is_in(COMBINING, c)
}

pub fn width(cells: &[Cell]) -> usize {
    cells.iter().map(|cell| cell.width).sum()
}

/// Appends `text` as cells. This is where text from
/// outside becomes harmless: control characters, invisible ones and those that change the
/// direction of the text are written as `\u{…}`, and without a UTF-8 locale all but ASCII.
pub fn push_cells(cells: &mut Vec<Cell>, text: &str, unicode: bool) {
    let mut at = width(cells);
    for c in text.chars() {
        let (text, width) = match c {
            '\t' => (" ".repeat(TAB - at % TAB), TAB - at % TAB),
            ' '..='~' => (c.to_string(), 1),
            '…' if !unicode => ("...".to_string(), 3),
            _ if !unicode || c.is_control() || is_in(HIDDEN, c) => {
                let text = format!("\\u{{{:x}}}", c as u32);
                (text.clone(), text.len())
            }
            EMOJI_SELECTOR => continue,
            _ if is_combining(c) => match cells.last_mut() {
                Some(cell) => {
                    cell.text.push(c);
                    continue;
                }
                None => (format!(" {c}"), 1),
            },
            _ if is_in(WIDE, c) => (c.to_string(), 2),
            _ => (c.to_string(), 1),
        };
        at += width;
        cells.push(Cell { text, width });
    }
}

/// Text for a terminal. Everything put in is made harmless (`push_cells`).
pub struct Text {
    pub look: Look,
    out: String,
}

impl Text {
    pub fn new(look: Look) -> Text {
        Text {
            look,
            out: String::new(),
        }
    }

    pub fn put(&mut self, style: Style, text: &str) -> &mut Text {
        let mut cells = Vec::new();
        push_cells(&mut cells, text, self.look.unicode);
        let shown: String = cells.into_iter().map(|cell| cell.text).collect();
        self.put_shown(style, &shown)
    }

    /// For text that is already made of cells.
    pub fn put_shown(&mut self, style: Style, shown: &str) -> &mut Text {
        if self.look.color && style != Style::Plain && !shown.is_empty() {
            self.out += &format!("\x1b[{}m{shown}\x1b[0m", style.code());
        } else {
            self.out += shown;
        }
        self
    }

    pub fn end_line(&mut self) -> &mut Text {
        self.out.push('\n');
        self
    }

    pub fn into_string(self) -> String {
        self.out
    }

    /// `✓` or `✗` and a space.
    pub fn mark(&mut self, good: bool) -> &mut Text {
        let (style, mark) = match (good, self.look.unicode) {
            (true, true) => (Style::Good, "✓"),
            (true, false) => (Style::Good, "ok"),
            (false, true) => (Style::Bad, "✗"),
            (false, false) => (Style::Bad, "x"),
        };
        self.put(style, mark).put(Style::Plain, " ")
    }

    /// The facts of one line with a separator between them.
    pub fn facts(&mut self, facts: &[(Style, String)]) -> &mut Text {
        for (k, (style, fact)) in facts.iter().enumerate() {
            if k > 0 {
                self.put(Style::Minor, self.look.separator());
            }
            self.put(*style, fact);
        }
        self
    }
}

impl Look {
    pub fn separator(&self) -> &'static str {
        if self.unicode {
            " · "
        } else {
            " - "
        }
    }

    pub fn cut_mark(&self) -> &'static str {
        if self.unicode {
            "…"
        } else {
            "..."
        }
    }
}

/// Facts that fit into `columns`: what does not fit is cut with a mark at the end.
pub fn cut(facts: &[(Style, String)], columns: usize, look: Look) -> String {
    let mut cells = VecDeque::new();
    for (style, fact) in facts {
        let mut row = Vec::new();
        push_cells(&mut row, fact, look.unicode);
        cells.extend(row.into_iter().map(|cell| (*style, cell)));
    }
    let mut text = Text::new(look);
    let width: usize = cells.iter().map(|(_, cell)| cell.width).sum();
    let mark = look.cut_mark();
    let is_cut = width > columns;
    let mut room = if is_cut {
        columns.saturating_sub(mark.chars().count())
    } else {
        columns
    };
    // neighbours of one style share their escape sequences
    while let Some((style, _)) = cells.front() {
        let (style, mut run, mut is_full) = (*style, String::new(), false);
        while let Some((_, cell)) = cells.pop_front_if(|(s, _)| *s == style) {
            if cell.width > room {
                is_full = true;
                break;
            }
            room -= cell.width;
            run += &cell.text;
        }
        text.put_shown(style, &run);
        if is_full {
            break;
        }
    }
    if is_cut && columns >= mark.chars().count() {
        text.put_shown(Style::Minor, mark);
    }
    text.into_string()
}

static LOST: AtomicBool = AtomicBool::new(false);

/// Was there text for stdout that could not be written?
pub fn lost_text() -> bool {
    LOST.load(Ordering::Relaxed)
}

/// Writes plain text to stdout. A reader that stops early (`| head`) is no error; any other failure
/// is said once, and the command goes on.
pub fn write_out(bytes: &[u8]) {
    let mut written = Ok(());
    status_line::make_way(|| {
        let mut out = std::io::stdout();
        written = out.write_all(bytes).and_then(|()| out.flush());
    });
    match written {
        Err(e) if e.kind() != ErrorKind::BrokenPipe => {
            if !LOST.swap(true, Ordering::Relaxed) {
                failure(&format!("cannot write to stdout: {e}"));
            }
        }
        _ => {}
    }
}

/// Writes styled text; the status line makes way.
pub fn print(stream: Stream, text: Text) {
    let mut to: Box<dyn Write> = match stream {
        Stream::Out => Box::new(std::io::stdout()),
        Stream::Err => Box::new(std::io::stderr()),
    };
    status_line::make_way(|| {
        // a terminal that is gone must not end the command
        let _ = to.write_all(text.out.as_bytes()).and_then(|()| to.flush());
    });
}

/// Why a command stops: `dif: <message>` on stderr.
pub fn failure(message: &str) {
    complaint("dif", message);
}

/// `<from>: <message>` on stderr; in a terminal the mark says enough.
pub fn complaint(from: &str, message: &str) {
    let Some(look) = Stream::Err.look() else {
        eprintln!("{from}: {message}");
        return;
    };
    let mut text = Text::new(look);
    let mut lines = message.lines();
    let first = lines.next().unwrap_or_default();
    text.mark(false).put(Style::Strong, first).end_line();
    for line in lines {
        text.put(Style::Plain, line).end_line();
    }
    print(Stream::Err, text);
}

/// The last line of a command on stderr; in a pipe there is none.
pub fn closing(good: bool, facts: &[(Style, String)]) {
    let Some(look) = Stream::Err.look() else {
        return;
    };
    let mut text = Text::new(look);
    text.mark(good).facts(facts).end_line();
    // a frame must never follow the result
    status_line::end();
    print(Stream::Err, text);
}

pub fn plain(fact: impl Into<String>) -> (Style, String) {
    (Style::Plain, fact.into())
}

/// `1 error`, `2 errors`.
pub fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// A file name as a shell takes it.
pub fn shell_word(name: &str) -> String {
    let is_safe = |c: char| c.is_alphanumeric() || "/._-+@:,".contains(c);
    if !name.is_empty() && name.chars().all(is_safe) {
        return name.to_string();
    }
    format!("'{}'", name.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOK: Look = Look {
        color: false,
        unicode: true,
        columns: 80,
    };

    fn put(text: &str, unicode: bool) -> String {
        let mut out = Text::new(Look { unicode, ..LOOK });
        out.put(Style::Plain, text);
        out.into_string()
    }

    #[test]
    fn control_and_direction_characters_are_written_as_escapes() {
        assert_eq!(put("a\x1b[2J\x07b", true), "a\\u{1b}[2J\\u{7}b");
        assert_eq!(
            put("\u{9b}2J\u{7f}\r\n", true),
            "\\u{9b}2J\\u{7f}\\u{d}\\u{a}"
        );
        assert_eq!(
            put("\u{202e}\u{2066}\u{200b}", true),
            "\\u{202e}\\u{2066}\\u{200b}"
        );
        assert_eq!(put("ü界é", true), "ü界é");
    }

    /// In UTF-8 `ś` contains the byte 9b, which other terminals take for the start of a sequence.
    #[test]
    fn without_a_utf8_locale_only_ascii_is_written() {
        assert_eq!(put("ś…", false), "\\u{15b}...");
    }

    #[test]
    fn a_line_is_cut_to_its_columns_and_a_fitting_one_is_not() {
        let facts = [plain("ab界"), (Style::Strong, "cd".to_string())];
        assert_eq!(cut(&facts, 6, LOOK), "ab界cd");
        assert_eq!(cut(&facts, 5, LOOK), "ab界…");
        assert_eq!(cut(&facts, 4, LOOK), "ab…");
        assert_eq!(cut(&facts, 1, LOOK), "…");
        assert_eq!(cut(&facts, 0, LOOK), "");
        let ascii = Look {
            unicode: false,
            ..LOOK
        };
        assert_eq!(cut(&[plain("abcdef")], 5, ascii), "ab...");
        assert_eq!(cut(&[plain("abcdef")], 2, ascii), "");
    }

    #[test]
    fn a_shell_takes_the_shown_file_name() {
        assert_eq!(shell_word("src/kino.dif"), "src/kino.dif");
        assert_eq!(shell_word("my file's.dif"), "'my file'\\''s.dif'");
    }
}
