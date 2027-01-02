//! `T|E`, a value or an error: read as a type where types stand and as a calculation where
//! values stand. The old sign `T!E` is one error per type, and `dif fix` changes only the sign.

use dif::diag::Diag;

const TYPES: &str = "struct Box[T] {\n\tT v\n}\n\nT same[T](T x): x\n\nint bits(): 4\n\n";

fn found(src: &str) -> Vec<String> {
    let text = |d: Diag| format!("{}:{} {} {}", d.pos.line, d.pos.col, d.id, d.msg);
    dif::check_source(src).into_iter().map(text).collect()
}

/// `old` has one `R12.error_sign` for each of `types`, and its fix gives `new`.
fn check(old: &str, types: &[(&str, &str)], new: &str) {
    let got = dif::check_source(old);
    let ids: Vec<&str> = got.iter().map(|d| d.id).collect();
    assert_eq!(ids, vec!["R12.error_sign"; types.len()], "{old}");
    for (d, (right, written)) in got.iter().zip(types) {
        let msg = format!("a type with an error is written `{right}`, not `{written}`");
        assert_eq!((&*d.msg, d.hint.as_deref()), (&*msg, Some(*right)), "{old}");
    }
    let (out, rest, _) = dif::fix_source("main.dif", old, false);
    assert_eq!((out.as_str(), rest), (new, Vec::new()));
}

#[test]
fn each_type_with_the_old_sign_is_one_error() {
    check(
        "int!str(int) f(str!int q, str ! int a, []int !str b) { // int!str\n\tprint(\"{a}{b}!x\")\n\treturn int x: x\n}\n\nvoid main() {}\n",
        &[
            ("int|str(int)", "int!str(int)"),
            ("str|int", "str!int"),
            ("str|int", "str ! int"),
            ("[]int|str", "[]int !str"),
        ],
        "int|str(int) f(str|int q, str | int a, []int |str b) { // int!str\n\tprint(\"{a}{b}!x\")\n\treturn int x: x\n}\n\nvoid main() {}\n",
    );
}

#[test]
fn a_fix_keeps_comments_and_line_breaks_inside_a_type() {
    check(
        "void f(int!str( // first\n\tstr!int, // second\n\tint\n) g) {\n\tprint(g(\"a\", 2))\n}\n\nvoid main() {}\n",
        &[("int|str(str|int, int)", "int!str( // first str!int, // second int )")],
        "void f(int|str( // first\n\tstr|int, // second\n\tint\n) g) {\n\tprint(g(\"a\", 2))\n}\n\nvoid main() {}\n",
    );
}

#[test]
fn the_old_sign_is_found_in_type_arguments_and_in_texts() {
    let old = "void main() {\n\tBox[int!str] b = Box{v: 1}\n\tprint(\"{b}! {[b].map(Box[int!str] x: x.v)}\")\n}\n";
    check(
        &format!("{TYPES}{old}"),
        &[("Box[int|str]", "Box[int!str]"); 2],
        &format!("{TYPES}{}", old.replace("!s", "|s")),
    );
}

#[test]
fn two_bars_in_a_type_are_the_same_error() {
    check(
        "int||str f() {\n\tint||str x = 1\n\treturn x\n}\n\nvoid main() {\n\tprint(f())\n}\n",
        &[("int|str", "int||str"); 2],
        "int|str f() {\n\tint|str x = 1\n\treturn x\n}\n\nvoid main() {\n\tprint(f())\n}\n",
    );
}

#[test]
fn a_second_error_type_gets_only_its_own_message() {
    for ty in ["int|str|bool", "int!str!bool"] {
        let msg = format!("1:1 S1.type_nested `{ty}` has a `?` or `|E` too many");
        let src = format!("{ty} f() {{\n\treturn 1\n}}\n\nvoid main() {{}}\n");
        assert_eq!(found(&src), [msg]);
    }
}

/// The body of `main` that `line` stands in, with two numbers `a` and `b` in front of it.
fn in_main(line: &str) -> Vec<String> {
    found(&format!(
        "{TYPES}void main() {{\n\tint a = 1\n\tint b = 2\n\tprint(a + b)\n\t{line}\n}}\n"
    ))
}

#[test]
fn a_line_is_a_declaration_only_if_a_name_follows_the_type() {
    let nothing = |calc: &str| format!("13:2 S4.no_effect `{calc}` does nothing as a statement");
    assert_eq!(in_main("a | b"), [nothing("a | b")]);
    assert_eq!(in_main("a | bits()"), [nothing("a | bits()")]);
    assert_eq!(
        in_main("a|b c = 3"),
        ["13:2 R4.unknown_type unknown type `a`"]
    );
    assert_eq!(in_main("int|str c = 3\n\tprint(c)"), [""; 0]);
}

#[test]
fn in_brackets_the_name_in_front_decides() {
    assert_eq!(in_main("[]int xs = [5]\n\tprint(xs[a | b])"), [""; 0]);
    let types = "13:12 R27.type_arg_inferred";
    for call in ["same[int|str](3)", "same[a | b](3)"] {
        let got = in_main(&format!("print({call})"));
        assert!(got[0].starts_with(types), "{got:?}");
    }
}

/// The old form of a binding names its type, also one with an error.
#[test]
fn a_type_in_front_of_a_binding_is_read_to_its_name() {
    let src = "struct Err {\n\tint n\n}\n\nvoid main() {\n\t?(Err|str) x = none\n\tswitch x {\n\tcase some(Err|str e): print(e)\n\tcase none: print(0)\n\t}\n}\n";
    let want = "8:12 R10.pattern_type this pattern gives `e` a type, but `some` already tells it";
    assert_eq!(found(src), [want]);
}

/// `int|str() {` starts a function literal, `a | bits() {` a call with a block behind it.
#[test]
fn only_the_name_of_a_type_makes_a_literal_in_the_place_of_a_value() {
    let id = |line: &str| in_main(line)[0].split(' ').nth(1).unwrap().to_string();
    assert_eq!(
        id("int|str() f = int|str() { return 1 }"),
        "R26.literal_return_type"
    );
    assert_eq!(id("int c = a | bits() { return 1 }"), "R26.block_argument");
}
