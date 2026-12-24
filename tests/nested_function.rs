//! A function inside a function is one message (§0.1); a missing `}` stays `S1.block_unclosed`.

use dif::check_source;

fn told(src: &str) -> Vec<(&'static str, u32, u32, String)> {
    check_source(src)
        .into_iter()
        .map(|d| (d.id, d.pos.line, d.pos.col, d.hint.unwrap_or_default()))
        .collect()
}

fn nested(line: u32, col: u32, name: &str, from: &str) -> (&'static str, u32, u32, String) {
    let hint = format!(
        "move `{name}` out of {from} and pass the variables it uses as parameters \
         (mut if it changes them)"
    );
    ("S1.nested_function", line, col, hint)
}

fn unclosed(col: u32, line: u32) -> (&'static str, u32, u32, String) {
    let hint = format!("add `}}` before line {line}");
    ("S1.block_unclosed", 1, col, hint)
}

#[test]
fn each_nested_function_is_reported_at_its_name_with_the_way_out() {
    let src =
        "void main() {\n\tint one() {\n\t\treturn 1\n\t}\n\tint two()\n\t{\n\t\treturn 2\n\t}\n}\n";
    let got = told(src);
    assert_eq!(got[0], nested(2, 6, "one", "`main`"));
    assert_eq!(got[1], nested(5, 6, "two", "`main`"));
    assert_eq!(got[2].0, "R3.body_next_line");
    assert_eq!(got.len(), 3);
}

#[test]
fn an_error_in_the_inner_body_is_reported_too() {
    let src = "void main() {\n\tint one() {\n\t\treturn 1 2\n\t}\n\tprint(1)\n}\n";
    let got = told(src);
    assert_eq!(got[0], nested(2, 6, "one", "`main`"));
    assert_eq!((got[1].0, got[1].1), ("S1.unexpected_token", 3));
    assert_eq!(got.len(), 2);
}

#[test]
fn the_hint_names_the_outermost_function_or_the_test() {
    let literal = "void main() {\n\tint(int) f = int(int n) {\n\t\tint g(int k) {\n\t\t\treturn k\n\t\t}\n\t\treturn n\n\t}\n}\n";
    assert_eq!(told(literal), [nested(3, 7, "g", "`main`")]);
    let test = "test \"t\" {\n\tint g(int k) {\n\t\treturn k\n\t}\n}\n";
    assert_eq!(told(test), [nested(2, 6, "g", "the test")]);
    let deeper =
        "void main() {\n\tint a() {\n\t\tint b() {\n\t\t\treturn 1\n\t\t}\n\t\treturn 1\n\t}\n}\n";
    assert_eq!(
        told(deeper),
        [nested(2, 6, "a", "`main`"), nested(3, 7, "b", "`main`")]
    );
}

#[test]
fn a_function_without_indentation_or_closing_brace_stays_a_missing_brace() {
    let half = "int half(int n) {\n\treturn n / 2\n\n";
    let twice = "int twice(int n) {\n\treturn n * 2\n}\n";
    let main = "void main() {\n\tprint(half(4))\n}\n";
    assert_eq!(told(&format!("{half}{twice}\n{main}")), [unclosed(17, 4)]);
    let comment = "// half\n\n\n";
    assert_eq!(
        told(&format!("{half}{comment}{twice}\n{main}")),
        [unclosed(17, 7)]
    );
    // indented, but the outer `{` has no `}`
    let open = "void main() {\n\tint g() {\n\t\treturn 1\n\t}\n";
    assert_eq!(told(open), [unclosed(13, 2)]);
    // in column 1 inside a block that is closed
    let flat = "void main() {\nint g() {\n\treturn 1\n}\n}\n";
    let ids: Vec<_> = told(flat).iter().map(|d| d.0).collect();
    assert_eq!(ids, ["S1.block_unclosed", "S1.stray_rbrace"]);
}

#[test]
fn neighbours_of_a_nested_function_keep_their_messages() {
    let ids = |body: &str| -> Vec<&'static str> {
        told(&format!("void main() {{\n{body}\n}}\n"))
            .iter()
            .map(|d| d.0)
            .collect()
    };
    assert!(ids("\tint(int) f = int(int n) {\n\t\treturn n\n\t}\n\tprint(f(1))").is_empty());
    assert_eq!(ids("\ttest \"x\" {\n\t}"), ["R18.test_nested"]);
    assert_eq!(ids("\tdef f():\n\t\tpass"), ["R2.foreign_fn_keyword"]);
    assert_eq!(
        ids("\tPoint p(1, 2)"),
        ["S1.block_unclosed", "S1.expected_type", "S1.stray_rbrace"]
    );
}
