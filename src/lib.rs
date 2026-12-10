//! The `dif` compiler: lexer → parser → checker → C emitter.

pub mod ast;
pub mod checker;
pub mod diag;
pub mod emit_c;
pub mod generics;
pub mod lexer;
pub mod live;
pub mod parser;

use diag::Diag;

/// Checks one source file; returns all diagnostics in source order. Names and
/// types are checked only when the file has no lexical or syntax errors, so a
/// broken statement causes no follow-up diagnostics.
pub fn check_file(file: &str, src: &str) -> Vec<Diag> {
    on_big_stack(|| front(file, src).err().unwrap_or_default())
}

/// `check_file` for a file named `main.dif`, as in the examples of the spec.
pub fn check_source(src: &str) -> Vec<Diag> {
    check_file("main.dif", src)
}

/// Like `check_file`, starting from raw bytes (invalid UTF-8 is `L1`).
pub fn check_bytes(file: &str, bytes: &[u8]) -> Vec<Diag> {
    match lexer::decode(bytes) {
        Ok(src) => check_file(file, src),
        Err(d) => vec![d],
    }
}

/// Like `check_bytes`; a file without errors gets its hints (`H` codes, spec §0.1) instead.
pub fn check_hints(file: &str, bytes: &[u8]) -> Vec<Diag> {
    match lexer::decode(bytes) {
        Ok(src) => diags_or_hints(file, src, true),
        Err(d) => vec![d],
    }
}

/// The errors of a source; none → its notes if `hints`.
fn diags_or_hints(file: &str, src: &str, hints: bool) -> Vec<Diag> {
    on_big_stack(|| match front(file, src) {
        Ok((_, info)) if hints => info.hints,
        Ok(_) => vec![],
        Err(d) => d,
    })
}

/// Most rounds of `dif fix`.
const FIX_ROUNDS: usize = 10;

/// `dif fix` on one source (spec §0.3a): applies the fixes of the diagnostics from back to front,
/// checks again, and repeats until no diagnostic has a fix left, at most 10 rounds. Of two
/// overlapping fixes in a round the one with the smaller offset is applied; the other waits for
/// the next round. Notes are included only with `hints`. Returns the new source, the diagnostics
/// that remain and the number of fixes applied.
pub fn fix_source(file: &str, src: &str, hints: bool) -> (String, Vec<Diag>, usize) {
    fix_with(src, |s| diags_or_hints(file, s, hints))
}

fn fix_with(src: &str, diags_of: impl Fn(&str) -> Vec<Diag>) -> (String, Vec<Diag>, usize) {
    let (mut cur, mut applied) = (src.to_string(), 0);
    let mut diags = diags_of(&cur);
    for _ in 0..FIX_ROUNDS {
        let mut fixes: Vec<&diag::Fix> = diags
            .iter()
            .filter_map(|d| d.fix.as_deref())
            .filter(|f| {
                f.offset <= f.end
                    && cur.is_char_boundary(f.offset as usize)
                    && cur.is_char_boundary(f.end as usize)
            })
            .collect();
        fixes.sort_by_key(|f| (f.offset, f.end));
        // keep a fix only if it starts after the one kept before it and not inside it
        let mut kept: Vec<&diag::Fix> = Vec::new();
        for f in fixes {
            if kept
                .last()
                .is_none_or(|k| f.offset >= k.end && f.offset > k.offset)
            {
                kept.push(f);
            }
        }
        let mut next = cur.clone();
        for f in kept.iter().rev() {
            next.replace_range(f.offset as usize..f.end as usize, &f.text);
        }
        if next == cur {
            break;
        }
        applied += kept.len();
        cur = next;
        diags = diags_of(&cur);
    }
    (cur, diags, applied)
}

/// C source of a program, or its diagnostics (a program needs `void main()`, R1).
pub fn compile(file: &str, bytes: &[u8]) -> Result<String, Vec<Diag>> {
    let src = lexer::decode(bytes).map_err(|d| vec![d])?;
    on_big_stack(|| {
        let (module, info) = front(file, src)?;
        if let Some(d) = checker::main_diag(&module) {
            return Err(vec![d]);
        }
        Ok(emit_c::emit(file, src, &module, &info))
    })
}

fn front(file: &str, src: &str) -> Result<(ast::Module, checker::Info), Vec<Diag>> {
    let (toks, mut diags) = lexer::lex(src);
    let (module, pdiags) = parser::parse(src, &toks, &diags);
    diags.extend(pdiags);
    if !diags.is_empty() {
        diags.sort_by_key(|d| d.pos.offset);
        return Err(diags);
    }
    // Generic declarations are copied for every instance the checker asks for (R27, `generics.rs`);
    // each round checks the module with the copies so far and may ask for more.
    let (templates, mut module) = generics::split(module);
    let stride = src.len() as u32 + 1;
    module.decls.extend(templates.seed());
    let mut done = std::collections::HashSet::new();
    let mut serial = 0u32;
    loop {
        let (cdiags, mut info, requests) =
            checker::check(file, src, &module, &templates.decls, stride);
        let fresh: Vec<_> = requests
            .into_iter()
            .filter(|r| done.insert(r.key.clone()))
            .collect();
        if fresh.is_empty() {
            let hints = std::mem::take(&mut info.hints);
            info.hints = generics::map_diags(hints, stride);
            let cdiags = generics::map_diags(cdiags, stride);
            if cdiags.is_empty() {
                return Ok((module, info));
            }
            return Err(cdiags);
        }
        for r in fresh {
            serial += 1;
            let shift = serial
                .checked_mul(stride)
                .filter(|_| serial <= MAX_INSTANCES);
            let Some(shift) = shift else {
                // instances that ask for more instances without end, wider than deep
                let msg = format!("`{}` needs more than {MAX_INSTANCES} instances", r.generic);
                let hint = format!(
                    "the call at {file}:{}:{} asks for new types without end",
                    r.pos.line, r.pos.col
                );
                let mut at = r.pos;
                at.offset %= stride;
                return Err(vec![Diag::new("R27.instance_count", at, msg).hint(hint)]);
            };
            module.decls.extend(templates.instance(&r, shift));
        }
    }
}

/// Most instances of generic declarations in one program.
const MAX_INSTANCES: u32 = 4000;

/// Parser, checker and emitter recurse once per nesting level (bounded by the
/// S1/R4 limits); their own thread gives that depth room in debug builds too.
fn on_big_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn_scoped(s, f)
            .expect("cannot start the compiler thread")
            .join()
            .unwrap_or_else(|e| std::panic::resume_unwind(e))
    })
}

/// One `test` block of a module, in the order of the C test binary (R18).
pub struct TestMeta {
    pub name: String,
    /// Line of the word `test`.
    pub line: u32,
    pub panics: Option<String>,
}

/// C source of the test binary of a module and its tests. Unlike `compile` it does not
/// need `void main()`; a `main` that is there must still be well formed (R1).
pub fn compile_tests(file: &str, bytes: &[u8]) -> Result<(String, Vec<TestMeta>), Vec<Diag>> {
    let src = lexer::decode(bytes).map_err(|d| vec![d])?;
    on_big_stack(|| {
        let (module, info) = front(file, src)?;
        let has_main = module
            .decls
            .iter()
            .any(|d| matches!(d, ast::Decl::Func(f) if f.name == "main" && f.recv.is_none()));
        if let Some(d) = checker::main_diag(&module).filter(|_| has_main) {
            return Err(vec![d]);
        }
        let tests = (module.decls.iter())
            .filter_map(|d| match d {
                ast::Decl::Test(t) => Some(TestMeta {
                    name: t.name.clone(),
                    line: t.pos.line,
                    panics: t.panics.as_ref().map(|p| p.0.clone()),
                }),
                _ => None,
            })
            .collect();
        Ok((emit_c::emit_tests(file, src, &module, &info), tests))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // bare codes, so that the id test of the compiler does not take them for messages
    const ERR: &str = "R2";
    const NOTE: &str = "H9";

    /// A fake checker: every `AA` has a fix to `a`, every `AB` a fix to `b`; `n` is a note
    /// (`H9`) with a fix that deletes it, shown only with `hints`.
    fn fake(hints: bool) -> impl Fn(&str) -> Vec<Diag> {
        move |s: &str| {
            let mut v = Vec::new();
            for (pat, to) in [("AA", "a"), ("AB", "b"), ("n", "")] {
                if pat == "n" && !hints {
                    continue;
                }
                for (i, _) in s.match_indices(pat) {
                    let id = if pat == "n" { NOTE } else { ERR };
                    let at = diag::Pos {
                        offset: i as u32,
                        ..Default::default()
                    };
                    v.push(Diag::new(id, at, "x").fix(i as u32, (i + pat.len()) as u32, to));
                }
            }
            v
        }
    }

    #[test]
    fn overlapping_fixes_the_smaller_offset_first() {
        // "AA" [0,2) and "AB" [1,3) overlap: only the first is applied, no `AB` is left
        let (out, diags, n) = fix_with("AAB", fake(false));
        assert_eq!((out.as_str(), n, diags.len()), ("aB", 1, 0));
        // "AA" [0,2) and "AA" [1,3) overlap: the second is not applied to stale offsets
        let (out, diags, n) = fix_with("AAA", fake(false));
        assert_eq!((out.as_str(), n, diags.len()), ("aA", 1, 0));
        // the overlap does not hold back the fix behind them
        let (out, _, n) = fix_with("AABAB", fake(false));
        assert_eq!((out.as_str(), n), ("aBb", 2));
    }

    /// A checker whose diagnostics carry `fixes` as long as the source is shorter than `until`.
    fn fixes_until(
        until: usize,
        fixes: Vec<(u32, u32, &'static str)>,
    ) -> impl Fn(&str) -> Vec<Diag> {
        move |s: &str| {
            let at = diag::Pos::default();
            let diag = |&(a, b, t)| Diag::new(ERR, at, "x").fix(a, b, t);
            if s.len() < until {
                fixes.iter().map(diag).collect()
            } else {
                vec![]
            }
        }
    }

    #[test]
    fn fixes_that_start_at_the_same_place_overlap() {
        // two insertions at one place: one per round, the other waits for the next round
        let (out, _, n) = fix_with("", fixes_until(2, vec![(0, 0, "A"), (0, 0, "B")]));
        assert_eq!((out.as_str(), n), ("AA", 2));
        // an insertion and a replacement from the same place: the shorter one (smaller `end`) first
        let (out, _, n) = fix_with("xy", fixes_until(3, vec![(0, 2, "b"), (0, 0, "A")]));
        assert_eq!((out.as_str(), n), ("Axy", 1));
    }

    #[test]
    fn a_fix_that_does_not_fit_the_text_is_ignored() {
        // "é" is two bytes: start behind end, inside the character, past the end
        for fix in [
            (2, 0, "x"),
            (1, 2, "x"),
            (0, 1, "x"),
            (2, 5, "x"),
            (7, 9, "x"),
        ] {
            let (out, diags, n) = fix_with("é", fixes_until(usize::MAX, vec![fix]));
            assert_eq!((out.as_str(), n, diags.len()), ("é", 0, 1), "{fix:?}");
        }
    }

    #[test]
    fn independent_fixes_go_from_back_to_front() {
        let (out, _, n) = fix_with("AAxAAxAB", fake(false));
        assert_eq!((out.as_str(), n), ("axaxb", 3));
    }

    #[test]
    fn notes_with_a_fix_only_with_hints() {
        assert_eq!(fix_with("AnA", fake(false)).0, "AnA");
        // the note is removed in round 1, `AA` appears and is fixed in round 2
        let (out, _, n) = fix_with("AnA", fake(true));
        assert_eq!((out.as_str(), n), ("a", 2));
    }

    #[test]
    fn at_most_ten_rounds() {
        // a fix that is never done: ten rounds, then the rest is reported
        let grow = |_: &str| {
            let at = diag::Pos::default();
            vec![Diag::new(ERR, at, "x").fix(0, 0, "A")]
        };
        let (out, diags, n) = fix_with("", grow);
        assert_eq!((out.len(), n, diags.len()), (10, 10, 1));
    }
}
