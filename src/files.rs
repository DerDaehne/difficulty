//! The files of a program laid out one after another, so that a byte offset and a line number
//! each belong to exactly one file. The start file is first: its positions are its own.

use crate::diag::{Diag, Pos};

pub struct FileAt {
    /// As built, and as messages name it.
    pub path: String,
    /// The module path from the start file's folder, `net.http`.
    pub dotted: String,
    /// Where the file starts in `Files::src`: byte offset and number of lines before it.
    pub offset: u32,
    pub line: u32,
    /// The standard module whose embedded text this is.
    pub std: Option<&'static str>,
}

/// The standard error type as programs and messages write it.
pub(crate) const IO_ERR: &str = "io.IoErr";

/// Its key, which no source can write: a module of the program may be called `io` too.
pub(crate) const IO_ERR_KEY: &str = "0io.IoErr";

/// What stands before `int` in the key of `c.int` (R17), for the same reason.
pub(crate) const C_KEY: &str = "0c.";

/// Reads `#1#Point`, the key of the type `Point` of file 1 where another file names it. No
/// source text holds a `#`. An instance of a generic type ends with its `]`.
pub(crate) fn foreign_key<'s>(s: &mut &'s str) -> Option<(usize, &'s str)> {
    let (k, rest) = s.strip_prefix('#')?.split_once('#')?;
    let mut depth = 0;
    let end = rest.find(|c: char| match c {
        '[' => {
            depth += 1;
            false
        }
        ']' if depth > 0 => {
            depth -= 1;
            false
        }
        c => depth == 0 && !(c.is_alphanumeric() || matches!(c, '_' | '.' | '$')),
    });
    let (key, rest) = rest.split_at(end.unwrap_or(rest.len()));
    *s = rest;
    Some((k.parse().ok()?, key))
}

#[derive(Default)]
pub struct Files {
    /// Every source, each but a single one closed by a newline.
    pub src: String,
    pub list: Vec<FileAt>,
    /// The offsets of the line breaks of `src`.
    breaks: Vec<u32>,
}

impl Files {
    pub fn add(&mut self, path: String, dotted: String, src: &str, only: bool) {
        let at = FileAt {
            path,
            dotted,
            offset: self.src.len() as u32,
            line: self.breaks.len() as u32,
            std: None,
        };
        let start = self.src.len();
        self.list.push(at);
        self.src.push_str(src);
        if !only {
            self.src.push('\n');
        }
        let breaks = self.src[start..].match_indices('\n');
        self.breaks.extend(breaks.map(|(i, _)| (start + i) as u32));
    }

    /// The line and column of a byte offset of `src`.
    pub fn line_col(&self, offset: u32) -> (u32, u32) {
        let line = self.breaks.partition_point(|b| *b < offset);
        let start = line.checked_sub(1).map_or(0, |k| self.breaks[k] + 1);
        let col = self.src[start as usize..offset as usize].chars().count();
        (line as u32 + 1, col as u32 + 1)
    }

    /// The first place of file `k`.
    pub fn start(&self, k: usize) -> Pos {
        Pos {
            line: self.list[k].line + 1,
            col: 1,
            offset: self.list[k].offset,
        }
    }

    /// The text of file `k` as it was added.
    pub fn text(&self, k: usize) -> &str {
        let end = match self.list.get(k + 1) {
            Some(next) => next.offset as usize,
            None => self.src.len(),
        };
        let text = &self.src[self.list[k].offset as usize..end];
        match self.list.len() {
            1 => text,
            _ => text.strip_suffix('\n').unwrap_or(text),
        }
    }

    /// What stands in a key before the name of a type or function of file `k`; a program of one
    /// file needs nothing there.
    pub fn mark(&self, k: usize) -> String {
        match self.list.len() {
            1 => String::new(),
            _ => format!("#{k}#"),
        }
    }

    /// The file with the functions of the standard module `std` that are written in difficulty.
    pub fn standard(&self, std: &str) -> Option<usize> {
        self.list.iter().position(|f| f.std == Some(std))
    }

    /// The file of a byte offset of `src`.
    pub fn of_offset(&self, offset: u32) -> usize {
        self.list.partition_point(|f| f.offset <= offset).max(1) - 1
    }

    /// The file of a line of `src` and the line in that file.
    pub fn of_line(&self, line: u32) -> (usize, u32) {
        let k = self.list.partition_point(|f| f.line < line).max(1) - 1;
        (k, line - self.list[k].line)
    }

    /// `path:line:col` of a position in `src`.
    pub fn place(&self, line: u32, col: u32) -> String {
        let (k, line) = self.of_line(line);
        format!("{}:{line}:{col}", self.list[k].path)
    }

    /// Turns the positions of `d` into those of its own file. A fix for another file than the
    /// one of the message is dropped: nothing may edit a file at the offsets of another.
    pub fn localize(&self, d: &mut Diag) {
        let k = self.of_offset(d.pos.offset);
        let file = &self.list[k];
        d.file = file.path.as_str().into();
        d.pos.offset -= file.offset;
        d.pos.line -= file.line;
        if d.fix
            .as_ref()
            .is_some_and(|f| self.of_offset(f.offset) != k)
        {
            d.fix = None;
        }
        if let Some(f) = &mut d.fix {
            f.offset -= file.offset;
            f.end -= file.offset;
        }
    }
}
