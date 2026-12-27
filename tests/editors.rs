//! The editor files list exactly the words of the compiler, and the sample they are
//! all checked against is a real program.
use std::collections::BTreeSet;
use std::process::Command;

use dif::lexer::KEYWORDS;

/// `map` is a type and `f32` is reserved for one.
const TYPES: &[&str] = &[
    "int", "i8", "i16", "i32", "u8", "u16", "u32", "u64", "f32", "f64", "bool", "str", "rune",
    "map",
];
const BUILTINS: &[&str] = &[
    "print",
    "range",
    "repeat",
    "expect",
    "expect_panic",
    "assert",
];
/// A word only in a `use` line (spec §1.5).
const CONTEXT_KEYWORDS: &[&str] = &["as"];

fn read(file: &str) -> String {
    std::fs::read_to_string(file).unwrap()
}

/// The words of the `syn keyword` lines.
fn vim_words(text: &str) -> Vec<&str> {
    text.lines()
        .filter_map(|line| line.strip_prefix("syn keyword "))
        .filter(|rest| !rest.starts_with("difTodo "))
        .flat_map(|rest| rest.split_whitespace().skip(1))
        .filter(|w| !matches!(*w, "contained" | "skipwhite") && !w.starts_with("nextgroup="))
        .collect()
}

/// The strings of the `defconst` word lists.
fn emacs_words(text: &str) -> Vec<&str> {
    const LISTS: [&str; 5] = [
        "dif-keywords",
        "dif-context-keywords",
        "dif-constants",
        "dif-types",
        "dif-builtins",
    ];
    text.split("(defconst ")
        .filter(|form| {
            LISTS
                .iter()
                .any(|name| form.split_whitespace().next() == Some(name))
        })
        .filter_map(|form| form.split("\n\n").next())
        .flat_map(|form| form.split('"').skip(1).step_by(2))
        .collect()
}

/// The alternatives of the `\b(?:a|b)\b` rules.
fn textmate_words(text: &str) -> Vec<&str> {
    text.split(r#""match": "\\b(?:"#)
        .skip(1)
        .filter_map(|rest| rest.split_once(r#")\\b""#))
        .map(|(alternatives, _)| alternatives)
        .filter(|a| {
            a.chars()
                .all(|c| c.is_ascii_alphanumeric() || "_|".contains(c))
        })
        .flat_map(|a| a.split('|'))
        .collect()
}

type Extract = fn(&str) -> Vec<&str>;

#[test]
fn editor_files_list_exactly_the_words_of_the_compiler() {
    let expected: BTreeSet<&str> = [KEYWORDS, TYPES, BUILTINS, CONTEXT_KEYWORDS]
        .concat()
        .into_iter()
        .collect();
    let files: [(&str, Extract); 3] = [
        ("editors/vim/syntax/dif.vim", vim_words),
        ("editors/emacs/dif-mode.el", emacs_words),
        (
            "editors/vscode/syntaxes/dif.tmLanguage.json",
            textmate_words,
        ),
    ];
    for (file, words) in files {
        let text = read(file);
        let listed: BTreeSet<&str> = words(&text).into_iter().collect();
        let missing: Vec<_> = expected.difference(&listed).collect();
        let outdated: Vec<_> = listed.difference(&expected).collect();
        assert!(missing.is_empty(), "{file} is missing {missing:?}");
        assert!(outdated.is_empty(), "{file} lists outdated {outdated:?}");
    }
}

#[test]
fn parameter_rules_know_every_type() {
    // `map[K]V m` ends with its value type, so `map` is no part of these rules
    let types = &TYPES[..TYPES.len() - 1];
    let vim = read("editors/vim/syntax/dif.vim");
    assert!(vim.contains(&format!(r"\%({}\)", types.join(r"\|"))));
    let textmate = read("editors/vscode/syntaxes/dif.tmLanguage.json");
    let alternatives = format!("(?:{}|map)", types.join("|"));
    assert!(textmate.contains(&format!(r#""match": "(\\b{alternatives}\\b|"#)));
}

/// `tree-sitter generate` writes the parser from grammar.js; editors/check/tree-sitter.js
/// compares the two, which needs the tool.
#[test]
fn tree_sitter_files_know_every_word_of_the_compiler() {
    let grammar = read("editors/tree-sitter-dif/grammar.js");
    for word in [KEYWORDS, TYPES, CONTEXT_KEYWORDS].concat() {
        assert!(
            grammar.contains(&format!("\"{word}\"")),
            "grammar.js: {word}"
        );
    }
    let scanner = read("editors/tree-sitter-dif/src/scanner.c");
    for word in [KEYWORDS, TYPES].concat() {
        assert!(
            scanner.contains(&format!("\"{word}\"")),
            "scanner.c: {word}"
        );
    }
    let queries = read("editors/tree-sitter-dif/queries/highlights.scm");
    for word in [KEYWORDS, CONTEXT_KEYWORDS, &["map"]].concat() {
        // a token, or a node such as `(self)` and `(break_statement)`
        let coloured = [
            format!("\"{word}\""),
            format!("({word})"),
            format!("({word}_"),
        ];
        assert!(
            coloured.iter().any(|form| queries.contains(form)),
            "highlights.scm: {word}"
        );
    }
    let types = &TYPES[..TYPES.len() - 1];
    for words in [types, BUILTINS] {
        let rule = format!("\"^({})$\"", words.join("|"));
        assert!(queries.contains(&rule), "highlights.scm: {rule}");
    }
}

#[test]
fn highlighting_sample_compiles_without_diagnostics() {
    let output = Command::new(env!("CARGO_BIN_EXE_dif"))
        .args(["check", "editors/sample/main.dif"])
        .output()
        .unwrap();
    let diagnostics = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{diagnostics}");
}

#[test]
fn every_expected_position_points_at_one_place_of_the_sample() {
    let sample = read("editors/sample/main.dif");
    let lines: Vec<&str> = sample.lines().collect();
    let expected = read("editors/sample/expected.tsv");
    assert!(!expected.is_empty());
    for row in expected.lines() {
        let fields: Vec<&str> = row.split('\t').collect();
        let line: usize = fields[0].parse().unwrap();
        let text = fields[2].replace(['⟦', '⟧'], "");
        assert!(fields[2].contains('⟦') && fields[2].contains('⟧'), "{row}");
        assert_eq!(lines[line - 1].matches(&text).count(), 1, "{row}");
    }
}
