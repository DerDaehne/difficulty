//! The tokens of a source without the white space between them.

use dif::lexer::{self, Tok};

pub fn same(a: &str, b: &str) -> bool {
    texts(a) == texts(b)
}

/// The end of a statement is a line break, the last one left out.
fn texts(src: &str) -> Vec<&str> {
    let toks = lexer::lex(src).0;
    let text = |t: &lexer::Token| match t.tok {
        Tok::Nl => "\n",
        _ => &src[t.pos.offset as usize..t.end as usize],
    };
    let mut all: Vec<&str> = toks.iter().map(text).filter(|t| !t.is_empty()).collect();
    all.pop_if(|t| *t == "\n");
    all
}
