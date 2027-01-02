//! `some x` is only a pattern (`R12.some_value`), and `==` compares a `?T` or `T!E` with a plain
//! value (spec R12, R28).

use std::fs;

use dif::diag::Diag;

mod dif_command;

const SOME_VALUE: &str = "R12.some_value";

const HEAD: &str = "enum E { Odd(?int n) }

struct P {
	?int a
	?f64 f = 1.0
}

void show[T](?T x): print(x)
void all[T]([]?T xs): print(xs)
T id[T](T x): x
?T told[T](): none
int!T failed[T](T e): err e

";

fn in_main(body: &str) -> String {
    format!("{HEAD}void main() {{\n\tint n = 1\n\t?int x = n\n\tprint(x)\n\t{body}\n}}\n")
}

fn some_value(src: &str) -> Diag {
    let diags = dif::check_source(src);
    let [d] = &diags[..] else {
        panic!("{diags:?} in {src}")
    };
    assert_eq!(d.id, SOME_VALUE, "{src}");
    d.clone()
}

/// Standard output, standard error and the exit code.
fn run(src: &str) -> (String, String, Option<i32>) {
    let folder = dif_command::new_cache_folder();
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("main.dif"), src).unwrap();
    let mut dif = dif_command::dif();
    let out = dif.args(["run", "main.dif"]).current_dir(&folder);
    let out = out.output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (text(out.stdout), text(out.stderr), out.status.code())
}

#[test]
fn the_value_alone_replaces_some_where_it_means_the_same() {
    let cases = [
        ("?int a = some(3)\n\tprint(a)", "?int a = 3\n\tprint(a)"),
        ("print(x == some n)", "print(x == n)"),
        ("print(some(3) != x)", "print(3 != x)"),
        ("print(x == some (n + 1))", "print(x == (n + 1))"),
        ("print(some 2 == some n)", "print(2 == n)"),
        (
            "print(x == if n == 1: some 2 else: none)",
            "print(x == if n == 1: 2 else: none)",
        ),
        (
            "[]?int ys = [x]\n\tprint([some 1] == ys)",
            "[]?int ys = [x]\n\tprint([1] == ys)",
        ),
        ("print(P{a: some n})", "print(P{a: n})"),
        ("E e = Odd(some n)\n\tprint(e)", "E e = Odd(n)\n\tprint(e)"),
        ("show(some n)", "show(n)"),
        ("print(id(some n) == some 2)", "print(id(some n) == 2)"),
        (
            "print(failed(x) == err some 1)",
            "print(failed(x) == err 1)",
        ),
        (
            "[]?int ys = [1].map(int q: some q)\n\tprint(ys)",
            "[]?int ys = [1].map(int q: q)\n\tprint(ys)",
        ),
        (
            "?(int!str) r = some(3)\n\tprint(r)",
            "?(int!str) r = 3\n\tprint(r)",
        ),
        (
            "print(x == some switch n {\n\t\tcase 1: 2\n\t\tdefault: 3\n\t})",
            "print(x == (switch n {\n\t\tcase 1: 2\n\t\tdefault: 3\n\t}))",
        ),
        (
            "?int a = some(n\n\t\t+ 1)\n\tprint(a)",
            "?int a = (n\n\t\t+ 1)\n\tprint(a)",
        ),
        (
            "?int a = some( // why\n\t\tn)\n\tprint(a)",
            "?int a = ( // why\n\t\tn)\n\tprint(a)",
        ),
    ];
    for (old, new) in cases {
        let (fixed, left, _) = dif::fix_source("main.dif", &in_main(old), false);
        assert_eq!(fixed, in_main(new));
        let unfixable = new.matches("some").count();
        assert_eq!(left.len(), unfixable, "{new}: {left:?}");
    }
}

#[test]
fn the_message_names_the_value_and_the_line_without_some() {
    let d = some_value(&in_main("print(x == some(n + 1))"));
    assert_eq!(
        d.msg,
        "`some(n + 1)` is used as a value, but `some` works only in a case of a switch"
    );
    let hint = "write the value itself: print(x == (n + 1))";
    assert_eq!(d.hint.as_deref(), Some(hint));
}

#[test]
fn without_a_place_that_tells_the_type_a_variable_is_the_way_out() {
    let cases = [
        ("print(some 3)", "?int n2 = 3"),
        ("print(\"{some n}\")", "?int n2 = n"),
        ("print(id(some \"a\"))", "?str n2 = \"a\""),
        ("all([some 1, none])", "?int n2 = 1"),
        ("print([1].map(int q: some q))", "?int n2 = q"),
        ("print(told() == some 2)", "?int n2 = 2"),
    ];
    for (body, variable) in cases {
        let d = some_value(&in_main(body));
        let hint = format!("declare a variable with the type first and use it here: {variable}");
        assert_eq!((d.hint, d.fix), (Some(hint), None), "{body}");
    }
}

#[test]
fn a_value_that_would_calculate_as_f64_gets_no_fix() {
    let d = some_value(&in_main("?f64 g = some(1 / 2)\n\tprint(g)"));
    let hint = "write the value itself, which calculates as f64: ?f64 g = 1 / 2";
    assert_eq!((d.hint.as_deref(), d.fix), (Some(hint), None));
}

#[test]
fn another_error_is_reported_without_this_one() {
    let diags = dif::check_source(&in_main("?int a = some(3)\n\tprint(b)\n\tprint(a)"));
    let ids: Vec<&str> = diags.iter().map(|d| d.id).collect();
    assert_eq!(ids, ["R4.unknown_name"]);
}

#[test]
fn a_type_that_does_not_fit_stays_an_error() {
    let cases = [
        ("print(x == \"a\")", "cannot apply `==` to ?int and str"),
        ("print(1.5 != x)", "cannot apply `!=` to f64 and ?int"),
        ("print(x < 3)", "cannot apply `<` to ?int and int"),
        ("?u8 u = 1\n\tprint(u == 300)", "expected u8, found 300"),
        (
            "[]?int xs = []\n\tprint(xs == [\"a\"])",
            "expected ?int, found str",
        ),
    ];
    for (body, msg) in cases {
        let diags = dif::check_source(&in_main(body));
        let found: Vec<&str> = diags.iter().map(|d| d.msg.as_str()).collect();
        assert_eq!(found, [msg], "{body}");
    }
}

#[test]
fn a_failed_check_shows_the_optional_and_the_plain_value() {
    let head = "?str word(): \"ab\"\n\nint!str count(): err \"no\"\n\n";
    let failed = |check: &str| {
        let (out, err, code) = run(&format!(
            "{head}void main() {{\n\tint n = 3\n\tassert({check})\n}}\n"
        ));
        assert_eq!((out.as_str(), code), ("", Some(2)), "{check}");
        err
    };
    assert_eq!(
        failed("word() == \"b\""),
        "panic: assertion failed: word() == \"b\" (main.dif:7:2)\n    word() = some(\"ab\")\n"
    );
    assert_eq!(
        failed("n == count()"),
        "panic: assertion failed: n == count() (main.dif:7:2)\n    n = 3\n    count() = err(\"no\")\n"
    );
}
