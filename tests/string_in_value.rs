//! A string inside the `{…}` of a string (spec §1.4): `"{xs.join(", ")}"`. Where the line is
//! broken, the message stands at the quote or brace that is wrong, and nothing follows it.

const OPEN: &str = "L5.string_unclosed string is not closed on this line";
const BRACE: &str = "L6.brace_unclosed `{` in a string is not closed";
const SINGLE: &str = "L6.single_rbrace single `}` in a string";
const INNER: &str = "L5.string_in_value the string that starts here, inside `{…}`, is not closed";
const STRAY: &str = "L5.string_in_value this `\"` ends the string, but its `{…}` is still open";
const ESCAPED: &str = "S1.interp_escape a string inside the `{…}` of a string begins and ends with `\"`, not with `\\\"`";

fn program(line: &str) -> String {
    format!("str f(str s): s\n\nvoid main() {{\n{line}\n\tint x = 1\n\tstr s = \"s\"\n\t[]str xs = [\"a\"]\n\tprint(\"{{x}} {{f(s)}} {{xs}}\")\n}}\n")
}

/// The messages for `line`, each as `column id message`.
fn found(line: &str) -> Vec<String> {
    let text = |d: dif::diag::Diag| {
        assert_eq!(d.pos.line, 4, "{line}: {d:?}");
        format!("{} {} {}", d.pos.col, d.id, d.msg)
    };
    dif::check_source(&program(line))
        .into_iter()
        .map(text)
        .collect()
}

fn check(cases: &[(&str, &[(u32, &str)])]) {
    for (line, want) in cases {
        let want: Vec<String> = want.iter().map(|(c, m)| format!("{c} {m}")).collect();
        assert_eq!(found(line), want, "{line}");
    }
}

fn only(text: &str) -> String {
    format!("S1.interp_string this `{{…}}` holds only the string `{text}`, which needs no `{{…}}`")
}

#[test]
fn a_string_without_its_last_quote_is_reported_where_it_starts() {
    check(&[
        ("print(\"a {x}", &[(7, OPEN)]),
        ("print(\"a {x)", &[(7, OPEN)]),
        ("print(\"a {xs.join(\", \")})", &[(7, OPEN)]),
        ("str t = \"a {xs.join(\", \")} b", &[(9, OPEN)]),
        ("print(\"a {x}\"\")", &[(14, OPEN)]),
        ("print(\"a\") // it's \"{x", &[]),
    ]);
}

#[test]
fn a_brace_without_its_end_is_reported_where_it_opens() {
    check(&[
        ("print(\"a {x\")", &[(10, BRACE)]),
        ("print(\"{\")", &[(8, BRACE)]),
        ("print(\"a {xs.join(\", \")\")", &[(10, BRACE)]),
        ("print(\"{s} {xs.join(\" \")\")", &[(12, BRACE)]),
        // the strings behind it are read as strings again
        ("print(\"a {x\", \"b {y}\")", &[(10, BRACE)]),
        ("print(\"a {f(\"x\")\", \"b {f(\"y\")}\")", &[(10, BRACE)]),
        ("print(\"{\", s, \"is}\")", &[(8, BRACE), (18, SINGLE)]),
        ("print(\"{\", x, \"!}\")", &[(8, BRACE), (17, SINGLE)]),
        ("print(\"{\", x, \".}\")", &[(8, BRACE), (17, SINGLE)]),
        ("print(\"{\", x, \")}\")", &[(8, BRACE), (17, SINGLE)]),
    ]);
}

#[test]
fn one_quote_too_few_or_too_many_inside_is_reported_at_a_quote() {
    check(&[
        ("print(\"a {xs.join(\", )} b\")", &[(19, INNER)]),
        ("print(\"a {xs.join(, \")} b\")", &[(21, INNER)]),
        ("print(\"a {f(\"b {x\")}\")", &[(13, INNER)]),
        ("print(\"a {f(\"b {x})}\")", &[(13, INNER)]),
        ("print(\"a {f(x\")} b\")", &[(14, STRAY)]),
        (
            "print(\"{xs.join(\", \")} {xs.join(\", )}\")",
            &[(33, INNER)],
        ),
        (
            "print(\"{xs.join(\", )} {xs.join(\", \")}\")",
            &[(17, INNER)],
        ),
    ]);
}

#[test]
fn a_block_on_the_same_line_takes_no_part_in_the_string() {
    check(&[
        ("if true { print(\"a {x\") }", &[(20, BRACE)]),
        ("if true { print(\"{\") }", &[(18, BRACE)]),
        ("if true { print(\"{xs.join(\", )}\") }", &[(27, INNER)]),
        ("if true { print(\"{xs.join(, \")}\") }", &[(29, INNER)]),
        ("if true { print(\"{f(x\")}\") }", &[(22, STRAY)]),
        ("if true { print(\"{f(\"}\")}\") }", &[(22, SINGLE)]),
    ]);
}

#[test]
fn a_brace_behind_the_quote_belongs_to_the_string() {
    let swapped =
        "L6.quote_before_brace this `\"` ends the string in front of the `}` of its `{…}`";
    check(&[
        ("print(\"a {x\"})", &[(12, swapped)]),
        ("print(\"{xs.join(\", \")\"})", &[(22, swapped)]),
        ("for int i in range(3): print(\"{i\"})", &[(33, swapped)]),
        ("map[str]int m = \"{a\": 1, \"b\": 2}", &[(18, BRACE)]),
        ("if true { print(\"a {x\") }", &[(20, BRACE)]),
    ]);
    let (out, left, _) = dif::fix_source("main.dif", &program("\tprint(\"a {f(\"b\")\"})"), false);
    assert_eq!(
        (out, left),
        (program("\tprint(\"a {f(\"b\")}\")"), Vec::new())
    );
}

/// Without this message `print("{", x, "}")` would print `, x, `.
#[test]
fn a_brace_meant_as_a_character_is_never_a_silent_value() {
    let twice = "print(\"if {\", x, \"} else {\", x, \"}\")";
    let text = only("\", x, \"");
    check(&[
        ("print(\"{\", x, \"}\")", &[(8, &text)]),
        (twice, &[(11, &text), (26, &text)]),
        ("print(\"{\"name\": \"{s}\"}\")", &[(8, &only("\"name\""))]),
        ("print(\"a {\"b\"}\")", &[(10, &only("\"b\""))]),
        ("print(\"{\\\"a\\\": 1}\")", &[(8, &only("\\\"a\\\": 1"))]),
        (
            "print(\"a {{x}} b\")",
            &[(10, "S1.interp_forbidden `{{` opens a `{…}` in a string, whose value cannot begin with `{`")],
        ),
    ]);
}

#[test]
fn an_escaped_quote_inside_loses_its_backslash() {
    let old =
        program("\tprint(\"{f(\\\", \\\")} {f(\\\"=\\\")} {\\\"=\\\".repeat(3)} {f(\"\\\"\")}\")");
    let got: Vec<String> = dif::check_source(&old)
        .into_iter()
        .map(|d| format!("{} {}", d.pos.col, d.msg))
        .collect();
    let msg = ESCAPED.split_once(' ').unwrap().1;
    assert_eq!(got, [12, 24, 33].map(|col| format!("{col} {msg}")));
    let new = program("\tprint(\"{f(\", \")} {f(\"=\")} {\"=\".repeat(3)} {f(\"\\\"\")}\")");
    assert_eq!(
        dif::fix_source("main.dif", &old, false),
        (new, Vec::new(), 3)
    );
}

#[test]
fn strings_in_strings_end_at_the_common_limit() {
    let nested = |n: usize| {
        let line = format!("print(\"{}x{}\")", "{f(\"".repeat(n), "\")}".repeat(n));
        found(&line)
    };
    assert_eq!(nested(20), [""; 0]);
    let too_deep = "8 S1.too_deep nesting is deeper than 256 levels";
    assert!(
        nested(300).iter().any(|d| d == too_deep),
        "{:?}",
        nested(300)
    );
    assert!(nested(50_000).iter().any(|d| d == too_deep));
}

#[test]
fn a_value_in_a_string_knows_the_names_of_the_file() {
    let program = |value: &str| {
        format!("use std.c\nuse std.io as files\n\nstruct Point {{\n\tint x\n}}\n\nconst int N = 2\n\nvoid main() {{\n\t[][]Point xs = []\n\tprint({value})\n}}\n")
    };
    let told = |value: &str| {
        let text = |d: dif::diag::Diag| format!("{} | {}", d.msg, d.hint.unwrap_or_default());
        let found = dif::check_source(&program(value)).into_iter().map(text);
        found.collect::<Vec<_>>()
    };
    for (value, messages) in [
        ("[files.Err.NotFound(\"x\")].map(files.Err e: e.text())", 0),
        ("[].map(c.long n: n)", 1),
        ("xs.map([N]Point p: p.len())", 1),
        ("xs.map(Point *p: 1)", 1),
    ] {
        let plain = told(value);
        assert_eq!(plain.len(), messages, "{value}: {plain:?}");
        assert_eq!(told(&format!("\"{{{value}}}\"")), plain, "{value}");
    }
}
