//! No `fix` removes a comment or comments out code (spec §0.3a).

use std::collections::HashMap;

use crate::diag::{Diag, Fix};
use crate::lexer;

/// Takes the fix off every diagnostic whose edit would lose a comment; `source` is the text of
/// the file a diagnostic names.
pub(crate) fn keep<'s>(diags: &mut [Diag], source: impl Fn(&str) -> Option<&'s str>) {
    let mut known = HashMap::new();
    // `///` becomes `//`: this fix rewrites a comment and keeps its words
    for d in diags.iter_mut().filter(|d| d.id != "L2.doc_comment") {
        let (Some(fix), Some(src)) = (&d.fix, source(&d.file)) else {
            continue;
        };
        let comments = known
            .entry(d.file.clone())
            .or_insert_with(|| lexer::comments(src));
        if !keeps(src, comments, fix) {
            d.fix = None;
        }
    }
}

/// Is every comment the edit touches still there afterwards, with no code behind a `//`?
/// `comments` are those of `src`.
fn keeps(src: &str, comments: &[(usize, usize)], fix: &Fix) -> bool {
    let (from, to) = (fix.offset as usize, fix.end as usize);
    let Some(rest) = src.get(to..) else {
        return false;
    };
    let new = lexer::comments(&fix.text);
    let mut unused: Vec<&str> = new.iter().map(|&(a, b)| &fix.text[a..b]).collect();
    let first = comments.partition_point(|&(_, end)| end < from);
    for &(start, end) in comments[first..].iter().take_while(|c| c.0 < to) {
        if end == from {
            continue;
        }
        let whole = from <= start && end <= to;
        let kept = unused.iter().position(|&text| text == &src[start..end]);
        let Some(k) = kept.filter(|_| whole) else {
            return false;
        };
        unused.swap_remove(k);
    }
    // a `//` comment right before the edit, or at the end of its text, still ends its line
    let before = comments.get(first);
    let before = before.is_some_and(|&(start, end)| end == from && src[start..].starts_with("//"));
    let last = new.last();
    let last = last.is_some_and(|&(a, b)| b == fix.text.len() && fix.text[a..].starts_with("//"));
    (!before || ends_line(&[&fix.text, rest])) && (!last || ends_line(&[rest]))
}

/// Does the text made of `parts` begin with a line end, blanks aside?
fn ends_line(parts: &[&str]) -> bool {
    let mut chars = parts.iter().flat_map(|p| p.chars());
    let next = chars.find(|c| !matches!(c, ' ' | '\t' | '\r'));
    next.is_none_or(|c| c == '\n')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether the edit that replaces `old` (its first place in `src`) by `new` keeps the comments.
    fn edit(src: &str, old: &str, new: &str) -> bool {
        let at = src.find(old).unwrap();
        let fix = Fix {
            offset: at as u32,
            end: (at + old.len()) as u32,
            text: new.to_string(),
        };
        keeps(src, &lexer::comments(src), &fix)
    }

    #[test]
    fn a_comment_in_the_edited_range_must_be_in_the_new_text() {
        let src = "a +% // keep\nb /* too */\n";
        assert!(!edit(src, "a +% // keep\nb", "a.wrap_add(b)"));
        assert!(edit(src, "a +% // keep\nb", "a.wrap_add( // keep\nb)"));
        // another comment that only begins like it
        assert!(!edit(src, "a +% // keep\nb", "// keep it\nb"));
        assert!(!edit(src, "b /* too */", "b"));
        // twice in the range, once in the new text
        assert!(!edit("/* c */ x /* c */", "/* c */ x /* c */", "x /* c */"));
    }

    #[test]
    fn an_edit_that_cuts_into_a_comment_is_refused() {
        let src = "x // one two\ny\n";
        assert!(!edit(src, "two\ny", "y"));
        assert!(!edit(src, "x // one", "x // one"));
        assert!(!edit(src, " two", ""));
        // insertion in the middle of a comment
        let fix = Fix {
            offset: 7,
            end: 7,
            text: "z".to_string(),
        };
        assert!(!keeps(src, &lexer::comments(src), &fix));
    }

    #[test]
    fn no_code_may_end_up_behind_a_line_comment() {
        // the line end behind the comment goes away
        assert!(!edit("} // c\nelse {", "\nelse", " else"));
        // text put right behind it
        assert!(!edit("x // c\ny", "\n", ")\n"));
        // the new text ends in the comment and code follows
        assert!(!edit("a // c\n+ b c\n", "a // c\n+ b", "f(b) // c"));
        // the line end stays, also after blanks or as CR LF
        assert!(edit("x // c\ny;\n", ";", ""));
        assert!(edit("x // c\r\ny", "\r\ny", "\r\nz"));
        assert!(edit("a // c\n+ b\n", "a // c\n+ b", "f(b) // c"));
        // a block comment swallows nothing
        assert!(edit("} /* c */\nelse {", "\nelse", " else"));
    }

    #[test]
    fn slashes_in_a_string_are_no_comment() {
        assert!(edit("f(\"a // b\", mut x)", "\"a // b\", mut x", "x"));
        // a comment inside an interpolation is one
        assert!(!edit("\"{a /* c */}\"", "a /* c */", "a"));
    }
}
