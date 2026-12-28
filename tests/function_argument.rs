//! A value that is no function where a function is expected (R8): one message at the argument,
//! for every built-in method that takes a function and for functions of the program.

use dif::check_source;

/// The messages for `body` in `main`: the source text at the position, the id, the message and
/// the hint.
fn messages(body: &str) -> Vec<String> {
    let src = format!(
        "typedef int(int) Fn\n\nint f(int n) {{\n\treturn n + 1\n}}\n\nbool g(int n) {{\n\treturn n > 0\n}}\n\nbool less(int a, int b) {{\n\treturn a < b\n}}\n\nvoid log(int n) {{\n\tprint(n)\n}}\n\nT apply[T](T(T) k, T x) {{\n\treturn k(x)\n}}\n\nvoid main() {{\n\t[]int xs = [1, 2]\n\t[]Fn fs = [f]\n\t?Fn o = f\n\tprint(\"{{xs}} {{fs.len()}} {{o != none}}\")\n\t{body}\n}}\n"
    );
    let line = |d: &dif::diag::Diag| {
        let at = &src[d.pos.offset as usize..];
        let word = at.split([')', '\n']).next().unwrap_or_default();
        let hint = d.hint.as_deref().unwrap_or("-");
        format!("{word} | {} | {} | {hint}", d.id, d.msg)
    };
    check_source(&src).iter().map(line).collect()
}

const NONE: [&str; 0] = [];

/// `call` is one `R8.type_mismatch` with this message and hint.
#[track_caller]
fn mismatch(call: &str, msg: &str, hint: &str) {
    let got = messages(call);
    let want = format!(" | R8.type_mismatch | {msg} | {hint}");
    assert!(got.len() == 1 && got[0].ends_with(&want), "{call}: {got:?}");
}

#[test]
fn test_map_of_an_optional_function_is_reported_at_the_argument() {
    assert_eq!(
        messages("print(xs.map(some(f)))"),
        ["some(f | R8.type_mismatch | expected int(int), found ?(int(int)) | use f directly"]
    );
}

#[test]
fn test_map_reports_every_argument_that_is_no_function() {
    let takes = "`map` needs a function that takes int, found";
    mismatch("print(xs.map(none))", &format!("{takes} none"), "-");
    mismatch("print(xs.map([f]))", &format!("{takes} [](int(int))"), "-");
    mismatch("print(xs.map(err(f)))", &format!("{takes} err(…)"), "-");
    mismatch("print(xs.map(3))", &format!("{takes} int"), "-");
    mismatch("print(xs.map(some(3)))", &format!("{takes} ?int"), "-");
    mismatch("print(xs.map([]))", &format!("{takes} []"), "-");
    mismatch("print(xs.map(o))", &format!("{takes} ?(int(int))"), "-");
    mismatch("print(xs.map(xs))", &format!("{takes} []int"), "-");
    mismatch(
        "print(xs.map(some(int(int n) { return n })))",
        "expected int(int), found ?(int(int))",
        "remove `some(…)` around the function",
    );
}

#[test]
fn test_map_takes_every_value_of_a_function_type() {
    for call in [
        "xs.map(fs[0])",
        "xs.map(o ?? f)",
        "xs.map((f))",
        "xs.map(if xs.is_empty() { f } else { fs[0] })",
    ] {
        assert_eq!(messages(&format!("print({call})")), NONE, "{call}");
    }
    assert_eq!(
        messages("print(xs.map((log)))"),
        ["(log | R8.map_needs_value | `map` needs a literal that returns a value, found void(int) | use a for loop to do something for each element"]
    );
}

#[test]
fn test_every_method_with_a_function_argument_rejects_what_is_no_function() {
    for (call, name, ty) in [
        ("print(xs.filter(ARG))", "g", "bool(int)"),
        ("print(xs.any(ARG))", "g", "bool(int)"),
        ("print(xs.all(ARG))", "g", "bool(int)"),
        ("xs.sort_by(ARG)", "less", "bool(int, int)"),
    ] {
        let with = |arg: &str| call.replace("ARG", arg);
        mismatch(
            &with(&format!("some({name})")),
            &format!("expected {ty}, found ?({ty})"),
            &format!("use {name} directly"),
        );
        mismatch(&with("none"), &format!("expected {ty}, found none"), "-");
        mismatch(
            &with(&format!("[{name}]")),
            &format!("expected {ty}, found []({ty})"),
            "-",
        );
        mismatch(
            &with(&format!("err({name})")),
            &format!("expected {ty}, found err(…)"),
            "-",
        );
    }
}

#[test]
fn test_a_generic_function_rejects_what_is_no_function() {
    let want = "expected int(int), found";
    mismatch(
        "print(apply(some(f), 1))",
        &format!("{want} ?(int(int))"),
        "use f directly",
    );
    mismatch("print(apply(none, 1))", &format!("{want} none"), "-");
    mismatch("print(apply([f], 1))", &format!("{want} [](int(int))"), "-");
    mismatch("print(apply(err(f), 1))", &format!("{want} err(…)"), "-");
}

#[test]
fn test_expect_panic_rejects_what_is_no_function() {
    let test = |arg: &str| {
        let src = format!("void f() {{\n}}\n\ntest \"t\" {{\n\texpect_panic(\"x\", {arg})\n}}\n");
        let msgs = check_source(&src).into_iter().map(|d| d.msg);
        msgs.collect::<Vec<_>>()
    };
    assert_eq!(test("some(f)"), ["expected void(), found ?(void())"]);
    assert_eq!(test("none"), ["expected void(), found none"]);
    assert_eq!(test("[f]"), ["expected void(), found [](void())"]);
    assert_eq!(test("err(f)"), ["expected void(), found err(…)"]);
}

#[test]
fn test_an_unknown_name_as_argument_of_map_is_one_message() {
    let got = messages("print(xs.map(nothing))");
    assert_eq!(
        got,
        ["nothing | R4.unknown_name | unknown name `nothing` | -"]
    );
}

#[test]
fn test_map_of_a_stored_function_counts_as_an_effect_like_filter() {
    for call in ["[1].map(fs[0])", "[1].map(o ?? fs[0])"] {
        let src = format!(
            "typedef int(int) Fn\n\nvoid main() {{\n\t[]Fn fs = []\n\t?Fn o = none\n\tprint(o == none)\n\t{call}\n}}\n"
        );
        assert_eq!(check_source(&src), [], "{call}");
    }
}

#[test]
fn test_map_of_a_value_checks_its_parameters_and_gives_a_list_of_its_results() {
    mismatch(
        "print(xs.map((less)))",
        "expected bool(int), found bool(int, int)",
        "-",
    );
    mismatch(
        "[]str ys = xs.map(fs[0])\n\tprint(ys)",
        "expected []str, found []int",
        "-",
    );
}
