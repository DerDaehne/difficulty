//! The hints of a `none` or `err(…)` whose type does not fit its place (R12): every kind of
//! place against both values and a plain one, compared as whole diagnostics. Every suggestion
//! a hint makes is written out as a program, built and run.

mod dif_command;

use dif::check_source;
use dif::diag::{Diag, Pos};

const NONE_HINT: &str = "give it a variable with a type first, for example ?int x = none";
const ERR_HINT: &str = "return it from a function that returns T|E, with E the type of this error";

/// The diagnostic `id` at the first `at` of `src`.
fn diag(src: &str, at: &str, id: &'static str, msg: &str, hint: Option<&str>) -> Diag {
    let offset = src.find(at).unwrap_or_else(|| panic!("no {at:?} in {src}"));
    let before = &src[..offset];
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let pos = Pos {
        line: before.matches('\n').count() as u32 + 1,
        col: before[line_start..].chars().count() as u32 + 1,
        offset: offset as u32,
    };
    let mut d = Diag::new(id, pos, msg);
    d.file = "main.dif".into();
    match hint {
        Some(h) => d.hint(h),
        None => d,
    }
}

/// `src` gives exactly one `R8.type_mismatch` at the first `at`.
#[track_caller]
fn mismatch(src: &str, at: &str, msg: &str, hint: Option<&str>) {
    let want = diag(src, at, "R8.type_mismatch", msg, hint);
    assert_eq!(check_source(src), [want], "{src}");
}

/// `src` compiles and runs: its stdout, stderr and exit code.
#[track_caller]
fn runs(src: &str, stdout: &str, stderr: &str, code: i32) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    assert_eq!(check_source(src), [], "{src}");
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dif-err-none-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.dif"), src).unwrap();
    let r = dif_command::dif()
        .current_dir(&dir)
        .args(["run", "main.dif"])
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let got = (
        String::from_utf8_lossy(&r.stdout).into_owned(),
        String::from_utf8_lossy(&r.stderr).into_owned(),
        r.status.code(),
    );
    assert_eq!(got, (stdout.into(), stderr.into(), Some(code)), "{src}");
}

#[track_caller]
fn prints(src: &str, stdout: &str) {
    runs(src, stdout, "", 0);
}

/// `half` returns `value` for an odd number; `main` prints `half(3)`.
fn half(ret: &str, value: &str) -> String {
    format!(
        "{ret} half(int n) {{\n\tif n % 2 != 0 {{\n\t\treturn {value}\n\t}}\n\treturn n / 2\n}}\n\nvoid main() {{\n\tprint(half(3))\n}}\n"
    )
}

/// `half` returns nothing and prints; `main` is of type `main` and calls it with `call`.
fn nothing(ret: &str, value: &str, main: &str, call: &str) -> String {
    format!(
        "{ret} half(int n) {{\n\tif n % 2 != 0 {{\n\t\treturn{value}\n\t}}\n\tprint(\"even\")\n}}\n\n{main} main() {{\n\t{call}(3)\n\tprint(\"done\")\n}}\n"
    )
}

const ERR: &str = "err(\"odd\")";

#[test]
fn test_err_in_an_optional_function_offers_none_or_a_result() {
    let hint = "return none, or change the return type of `half` to int|str";
    let src = half("?int", ERR);
    mismatch(&src, ERR, "expected ?int, found err(…)", Some(hint));
    let src = half("?int", "(err(\"odd\"))");
    mismatch(&src, ERR, "expected ?int, found err(…)", Some(hint));
    prints(&half("?int", "none"), "none\n");
    prints(&half("int|str", ERR), "err(\"odd\")\n");
}

#[test]
fn test_err_in_a_plain_function_offers_a_result() {
    let hint = "change the return type of `half` to int|str";
    let src = half("int", ERR);
    mismatch(&src, ERR, "expected int, found err(…)", Some(hint));
}

#[test]
fn test_none_in_a_plain_function_offers_an_optional() {
    let src = half("int", "none");
    let hint = "change the return type of `half` to ?int";
    mismatch(&src, "none", "expected int, found none", Some(hint));
    prints(&half("?int", "none"), "none\n");
}

#[test]
fn test_none_in_a_result_function_offers_err_or_an_optional() {
    let src = half("int|str", "none");
    let hint = "return err(…) with a str, or change the return type of `half` to ?int";
    mismatch(&src, "none", "expected int|str, found none", Some(hint));
    prints(&half("int|str", ERR), "err(\"odd\")\n");
    prints(&half("?int", "none"), "none\n");
    // the article follows the error type
    let src = half("int|int", "none");
    let hint = "return err(…) with an int, or change the return type of `half` to ?int";
    mismatch(&src, "none", "expected int|int, found none", Some(hint));
    prints(&half("int|int", "err(3)"), "err(3)\n");
}

#[test]
fn test_none_in_a_void_result_function_offers_err_or_a_bare_return() {
    let src = nothing("void|str", " none", "void|str", "try half");
    let hint = "return err(…) with a str, or write return without a value";
    mismatch(&src, "none", "expected void|str, found none", Some(hint));
    let err = nothing("void|str", " err(\"odd\")", "void|str", "try half");
    runs(&err, "", "error: odd\n", 1);
    prints(&nothing("void|str", "", "void|str", "try half"), "done\n");
}

#[test]
fn test_err_in_a_void_function_is_one_message_that_offers_void_result() {
    let src = nothing("void", " err(\"odd\")", "void", "half");
    let want = diag(
        &src,
        ERR,
        "R12.err_place",
        "`err(\"odd\")` is returned, but this function returns nothing",
        Some("change the return type of `half` to void|str"),
    );
    assert_eq!(check_source(&src), [want]);
    let fixed = nothing("void|str", " err(\"odd\")", "void|str", "try half");
    runs(&fixed, "", "error: odd\n", 1);
}

#[test]
fn test_none_in_a_void_function_is_one_message_that_offers_a_bare_return() {
    for value in [" none", " (none)"] {
        let src = nothing("void", value, "void", "half");
        let want = diag(
            &src,
            "none",
            "R12.none_place",
            "`none` is returned, but this function returns nothing",
            Some("write return without a value"),
        );
        assert_eq!(check_source(&src), [want]);
    }
    prints(&nothing("void", "", "void", "half"), "done\n");
}

#[test]
fn test_main_can_become_a_void_result_but_nothing_else() {
    let src = "void main() {\n\tprint(1)\n\treturn err(\"odd\")\n}\n";
    let want = diag(
        src,
        ERR,
        "R12.err_place",
        "`err(\"odd\")` is returned, but this function returns nothing",
        Some("change the return type of `main` to void|str"),
    );
    assert_eq!(check_source(src), [want]);
    let fixed = "void|str main() {\n\tprint(1)\n\treturn err(\"odd\")\n}\n";
    runs(fixed, "1\n", "error: odd\n", 1);
    // `main` returns nothing or `void|E`: no other return type is offered
    let src = "int main() {\n\treturn err(\"odd\")\n}\n";
    mismatch(src, ERR, "expected int, found err(…)", None);
    let src = "int main() {\n\treturn none\n}\n";
    mismatch(src, "none", "expected int, found none", None);
}

#[test]
fn test_a_method_and_a_generic_function_are_named_in_the_hint() {
    let method = |ret: &str| {
        format!("struct P {{\n\tint x\n}}\n\n{ret} P.get() {{\n\treturn none\n}}\n\nvoid main() {{\n\tP p = P{{x: 1}}\n\tprint(p.get())\n}}\n")
    };
    let hint = "change the return type of `P.get` to ?int";
    mismatch(
        &method("int"),
        "none",
        "expected int, found none",
        Some(hint),
    );
    prints(&method("?int"), "none\n");

    let get = |ret: &str, value: &str| {
        format!(
            "{ret} get[T](T x) {{\n\treturn {value}\n}}\n\nvoid main() {{\n\tprint(get(1))\n}}\n"
        )
    };
    let hint = "change the return type of `get` to ?T";
    mismatch(
        &get("T", "none"),
        "none",
        "expected T, found none",
        Some(hint),
    );
    prints(&get("?T", "none"), "none\n");
    let hint = "return none, or change the return type of `get` to T|T";
    let src = get("?T", "err(x)");
    mismatch(&src, "err", "expected ?T, found err(…)", Some(hint));
    prints(&get("?T", "none"), "none\n");
    prints(&get("T|T", "err(x)"), "err(1)\n");
}

/// The literal `f` of type `ret(int)`, whose body returns `value`; `main` prints `f(1)`.
fn literal(ret: &str, value: &str) -> String {
    format!(
        "void main() {{\n\t{ret}(int) f = int n {{\n\t\treturn {value}\n\t}}\n\tprint(f(1))\n}}\n"
    )
}

#[test]
fn test_a_function_literal_is_called_the_literal() {
    let src = literal("?int", ERR);
    let hint = "return none, or declare `f` as int|str(int) f";
    mismatch(&src, ERR, "expected ?int, found err(…)", Some(hint));
    prints(&literal("?int", "none"), "none\n");
    prints(&literal("int|str", ERR), "err(\"odd\")\n");

    let src = literal("int", "none");
    let hint = "declare `f` as ?int(int) f";
    mismatch(&src, "none", "expected int, found none", Some(hint));
    prints(&literal("?int", "none"), "none\n");

    let void = |ret: &str, value: &str, call: &str| {
        format!("void|str main() {{\n\t{ret}(int) f = int n {{\n\t\tprint(n)\n\t\treturn{value}\n\t}}\n\t{call}(1)\n}}\n")
    };
    let src = void("void", " err(\"odd\")", "f");
    let want = diag(
        &src,
        ERR,
        "R12.err_place",
        "`err(\"odd\")` is returned, but this function returns nothing",
        Some("declare `f` as void|str(int) f"),
    );
    assert_eq!(check_source(&src), [want]);
    runs(
        &void("void|str", " err(\"odd\")", "try f"),
        "1\n",
        "error: odd\n",
        1,
    );
    let src = void("void", " none", "f");
    let want = diag(
        &src,
        "none",
        "R12.none_place",
        "`none` is returned, but this function returns nothing",
        Some("write return without a value"),
    );
    assert_eq!(check_source(&src), [want]);
    prints(&void("void", "", "f"), "1\n");
}

/// `body` in `main`, indented once.
fn in_main(body: &str) -> String {
    format!("void main() {{\n\t{}\n}}\n", body.replace('\n', "\n\t"))
}

#[test]
fn test_a_declaration_offers_the_declaration_that_fits() {
    let src = in_main("?int x = err(\"odd\")\nprint(x)");
    let hint = "write none, or declare it as int|str x";
    mismatch(&src, ERR, "expected ?int, found err(…)", Some(hint));
    prints(&in_main("?int x = none\nprint(x)"), "none\n");
    prints(
        &in_main("int|str x = err(\"odd\")\nprint(x)"),
        "err(\"odd\")\n",
    );

    let src = in_main("int|str x = none\nprint(x)");
    let hint = "declare it as ?int x";
    mismatch(&src, "none", "expected int|str, found none", Some(hint));
    prints(&in_main("?int x = none\nprint(x)"), "none\n");
}

#[test]
fn test_an_argument_field_element_or_assignment_of_an_optional_takes_none() {
    let decls = "struct S {\n\t?int a\n}\n\nvoid show(?int v) {\n\tprint(v)\n}\n\n";
    for body in [
        "show(VALUE)",
        "S s = S{a: VALUE}\nprint(s.a)",
        "[]?int xs = [1, VALUE]\nprint(xs[1])",
        "?int x = 1\nx = VALUE\nprint(x)",
        "map[str]?int m = {\"a\": VALUE}\nprint(m[\"a\"] ?? 2)",
    ] {
        let src = format!("{decls}{}", in_main(&body.replace("VALUE", ERR)));
        let hint = "write none; a ?int holds no error";
        mismatch(&src, ERR, "expected ?int, found err(…)", Some(hint));
        let fixed = format!("{decls}{}", in_main(&body.replace("VALUE", "none")));
        prints(&fixed, "none\n");
    }
}

#[test]
fn test_the_error_type_of_the_hint_is_that_of_the_err_argument() {
    let with = |ret: &str, value: &str| {
        format!("enum CalcErr {{\n\tDivByZero\n}}\n\n{}", half(ret, value))
    };
    let value = "err(CalcErr.DivByZero)";
    let hint = "return none, or change the return type of `half` to int|CalcErr";
    mismatch(
        &with("?int", value),
        value,
        "expected ?int, found err(…)",
        Some(hint),
    );
    prints(&with("int|CalcErr", value), "err(CalcErr.DivByZero)\n");

    let hint = "return none, or change the return type of `half` to int|int";
    mismatch(
        &half("?int", "err(5)"),
        "err",
        "expected ?int, found err(…)",
        Some(hint),
    );
    prints(&half("int|int", "err(5)"), "err(5)\n");

    let hint = "change the return type of `half` to int|[]int";
    mismatch(
        &half("int", "err([5])"),
        "err",
        "expected int, found err(…)",
        Some(hint),
    );
    prints(&half("int|[]int", "err([5])"), "err([5])\n");
}

#[test]
fn test_an_error_type_that_cannot_follow_the_bang_leaves_that_part_out() {
    // a `?str`, a result and a function type cannot be written after `!`
    for (param, value) in [
        ("?str", "err(e)"),
        ("int|str", "err(e)"),
        ("int(int)", "err(e)"),
    ] {
        let src = |ret: &str| {
            format!("{ret} f({param} e) {{\n\treturn {value}\n}}\n\nvoid main() {{\n}}\n")
        };
        let found = "found err(…)";
        mismatch(
            &src("?int"),
            value,
            &format!("expected ?int, {found}"),
            Some("return none"),
        );
        mismatch(&src("int"), value, &format!("expected int, {found}"), None);
        let decl = |ty: &str| {
            format!(
                "void f({param} e) {{\n\t{ty} x = {value}\n\tprint(1)\n}}\n\nvoid main() {{\n}}\n"
            )
        };
        mismatch(
            &decl("?int"),
            value,
            &format!("expected ?int, {found}"),
            Some("write none"),
        );
        mismatch(&decl("int"), value, &format!("expected int, {found}"), None);
    }
    // nothing to say about a `void` function whose error has no writable type
    let src = "void f(?str e) {\n\treturn err(e)\n}\n\nvoid main() {\n}\n";
    let want = diag(
        src,
        "err",
        "R12.err_place",
        "`err(e)` is returned, but this function returns nothing",
        None,
    );
    assert_eq!(check_source(src), [want]);
}

#[test]
fn test_an_unknown_error_type_leaves_that_part_out() {
    let src = half("?int", "err(zz)");
    let want = [
        diag(
            &src,
            "err",
            "R8.type_mismatch",
            "expected ?int, found err(…)",
            Some("return none"),
        ),
        diag(&src, "zz", "R4.unknown_name", "unknown name `zz`", None),
    ];
    assert_eq!(check_source(&src), want);
}

#[test]
fn test_every_return_type_takes_its_own_values_without_a_hint() {
    for (ret, value) in [
        ("?int", "none"),
        ("?int", "1"),
        ("int", "1"),
        ("int|str", ERR),
        ("int|str", "1"),
        ("?int|str", "none"),
        ("?int|str", ERR),
        ("?int|str", "1"),
    ] {
        assert_eq!(check_source(&half(ret, value)), [], "{ret} {value}");
        assert_eq!(
            check_source(&literal(ret, value)),
            [],
            "literal {ret} {value}"
        );
    }
    let src = nothing("void|str", " err(\"odd\")", "void|str", "try half");
    assert_eq!(check_source(&src), []);
    let src = nothing("void|str", " 3", "void|str", "try half");
    mismatch(&src, "3\n", "expected void|str, found int", None);
    let src = nothing("void", " 3", "void", "half");
    let want = diag(
        &src,
        "3\n",
        "R8.return_void_value",
        "`half` returns nothing; remove the value",
        None,
    );
    assert_eq!(check_source(&src), [want]);
}

#[test]
fn test_neighbours_keep_their_message_and_hint() {
    let src = in_main("int y = err(\"odd\")\nprint(y)");
    mismatch(
        &src,
        ERR,
        "expected int, found err(…)",
        Some("declare it as int|str y"),
    );
    let src = in_main("int n = none\nprint(n)");
    mismatch(
        &src,
        "none",
        "expected int, found none",
        Some("declare it as ?int n"),
    );
    // another value on the other side of `==` would be another comparison
    let src = in_main("int n = 1\nprint(n == none)");
    mismatch(&src, "none", "expected int, found none", None);
    let src = format!(
        "?int h() {{\n\treturn 1\n}}\n\n{}",
        in_main("print(h() == err(\"x\"))")
    );
    mismatch(&src, "err", "expected ?int, found err(…)", None);
    let src = format!(
        "?int h() {{\n\treturn 1\n}}\n\n{}",
        in_main("print((err(\"x\")) != h())")
    );
    mismatch(&src, "err", "expected ?int, found err(…)", None);
    // a wrong error type is the argument's mismatch
    let src = half("int|str", "err(5)");
    mismatch(&src, "5)", "expected str, found int", None);
}

#[test]
fn test_without_a_place_and_in_a_test_block_the_messages_stay() {
    for (body, id, msg, hint) in [
        (
            "print(none)",
            "R12.none_place",
            "`none` has no type here: it needs a place of type ?T",
            NONE_HINT,
        ),
        (
            "print(none == none)",
            "R12.none_place",
            "`none` has no type here: it needs a place of type ?T",
            NONE_HINT,
        ),
        (
            "print(err(1))",
            "R12.err_place",
            "`err(1)` has no type here: it needs a place of type T|E",
            ERR_HINT,
        ),
    ] {
        let src = in_main(body);
        let at = if id == "R12.none_place" {
            "none"
        } else {
            "err"
        };
        assert_eq!(
            check_source(&src),
            [diag(&src, at, id, msg, Some(hint))],
            "{body}"
        );
    }

    let src = "test \"t\" {\n\treturn err(\"odd\")\n}\n\nvoid main() {\n}\n";
    let want = [
        diag(
            src,
            "err",
            "R12.err_place",
            "`err(\"odd\")` has no type here: it needs a place of type T|E",
            Some(ERR_HINT),
        ),
        diag(
            src,
            "err",
            "R8.test_return_value",
            "a test returns nothing; remove the value",
            None,
        ),
    ];
    assert_eq!(check_source(src), want);
}

#[test]
fn test_a_list_type_stands_whole_in_the_suggested_return_type() {
    let src = |ret: &str, value: &str| {
        format!("{ret} f() {{\n\treturn {value}\n}}\n\nvoid main() {{\n\tprint(f())\n}}\n")
    };
    let hint = "return none, or change the return type of `f` to []int|str";
    mismatch(
        &src("?[]int", ERR),
        ERR,
        "expected ?[]int, found err(…)",
        Some(hint),
    );
    prints(&src("[]int|str", ERR), "err(\"odd\")\n");
    let hint = "change the return type of `f` to [](int|str)|str";
    mismatch(
        &src("[](int|str)", ERR),
        ERR,
        "expected [](int|str), found err(…)",
        Some(hint),
    );
    prints(&src("[](int|str)|str", ERR), "err(\"odd\")\n");
}

#[test]
fn test_the_result_of_a_void_call_is_no_error_type() {
    let src = "void g() {\n\tprint(1)\n}\n\n?int f() {\n\treturn err(g())\n}\n\nvoid main() {\n}\n";
    mismatch(
        src,
        "err",
        "expected ?int, found err(…)",
        Some("return none"),
    );
}

/// The body of `half`: `first` for big numbers, then `second`, then the number.
fn two(ret: &str, first: &str, second: &str) -> String {
    format!(
        "{ret} half(int n) {{\n\tif n > 5 {{\n\t\treturn {first}\n\t}}\n\twhile n > 1 {{\n\t\treturn {second}\n\t}}\n\treturn n\n}}\n\nvoid main() {{\n\tprint(half(3))\n}}\n"
    )
}

#[test]
fn test_a_body_with_none_and_err_is_offered_the_type_that_takes_both() {
    let both = "change the return type of `half` to ?int|str";
    for (first, second) in [("none", ERR), (ERR, "none")] {
        let optional = format!("return none, or {both}");
        let src = two("?int", first, second);
        mismatch(&src, ERR, "expected ?int, found err(…)", Some(&optional));
        let result = format!("return err(…) with a str, or {both}");
        let src = two("int|str", first, second);
        mismatch(&src, "none", "expected int|str, found none", Some(&result));
        // a plain `T` gets the same type from both lines
        let src = two("int", first, second);
        let hints: Vec<_> = check_source(&src).into_iter().map(|d| d.hint).collect();
        assert_eq!(
            hints,
            [Some(both.to_string()), Some(both.to_string())],
            "{src}"
        );
        let shown = if second == ERR {
            "err(\"odd\")\n"
        } else {
            "ok(none)\n"
        };
        prints(&two("?int|str", first, second), shown);
    }
    let src = literal_two("?int", "none", ERR);
    let hint = "return none, or declare `f` as ?int|str(int) f";
    mismatch(&src, ERR, "expected ?int, found err(…)", Some(hint));
    prints(&literal_two("?int|str", "none", ERR), "ok(none)\n");
}

fn literal_two(ret: &str, first: &str, second: &str) -> String {
    format!(
        "void main() {{\n\t{ret}(int) f = int n {{\n\t\tif n > 5 {{\n\t\t\treturn {first}\n\t\t}}\n\t\treturn {second}\n\t}}\n\tprint(f(9))\n}}\n"
    )
}

#[test]
fn test_the_returns_of_an_inner_literal_are_its_own() {
    let src = "?int f() {\n\t?int() g = () {\n\t\treturn none\n\t}\n\tprint(g())\n\treturn err(\"o\")\n}\n\nvoid main() {\n}\n";
    let hint = "return none, or change the return type of `f` to int|str";
    mismatch(src, "err", "expected ?int, found err(…)", Some(hint));
    let src = "?int f() {\n\tint() g = () {\n\t\treturn err(\"o\")\n\t}\n\tprint(g())\n\treturn none\n}\n\nvoid main() {\n}\n";
    let hint = "declare `g` as int|str() g";
    mismatch(src, "err", "expected int, found err(…)", Some(hint));
}

#[test]
fn test_two_error_types_name_none_of_them() {
    // beside them a `none` is told `?int`, not the type of one of the errors
    let three = "enum E {\n\tA\n}\n\nint f(int n) {\n\tif n > 2 {\n\t\treturn err(E.A)\n\t}\n\tif n > 1 {\n\t\treturn err(\"o\")\n\t}\n\treturn none\n}\n\nvoid main() {\n}\n";
    let hint = "change the return type of `f` to ?int";
    let got = check_source(three)
        .into_iter()
        .find(|d| d.pos.line == 12)
        .and_then(|d| d.hint);
    assert_eq!(got.as_deref(), Some(hint));
    let src = |ret: &str| format!("enum E {{\n\tA\n}}\n\n{}", two(ret, "err(E.A)", ERR));
    for (ret, hint) in [("?int", Some("return none")), ("int", None)] {
        let hints: Vec<_> = check_source(&src(ret))
            .into_iter()
            .map(|d| d.hint)
            .collect();
        let want = hint.map(str::to_string);
        assert_eq!(hints, [want.clone(), want], "{ret}");
    }
    let void = "enum E {\n\tA\n}\n\nvoid f(int n) {\n\tif n > 1 {\n\t\treturn err(E.A)\n\t}\n\treturn err(\"o\")\n}\n\nvoid main() {\n}\n";
    let hints: Vec<_> = check_source(void).into_iter().map(|d| d.hint).collect();
    assert_eq!(hints, [None, None]);
}

#[test]
fn test_a_function_type_is_optional_in_parentheses_and_takes_no_bang() {
    let f = |ret: &str, value: &str| {
        format!("{ret} f(int(int) g) {{\n\treturn {value}\n}}\n\nvoid main() {{\n}}\n")
    };
    let hint = "change the return type of `f` to ?(int(int))";
    mismatch(
        &f("int(int)", "none"),
        "none",
        "expected int(int), found none",
        Some(hint),
    );
    assert_eq!(check_source(&f("?(int(int))", "none")), []);
    mismatch(
        &f("int(int)", ERR),
        ERR,
        "expected int(int), found err(…)",
        None,
    );
    mismatch(
        &f("?(int(int))", ERR),
        ERR,
        "expected ?(int(int)), found err(…)",
        Some("return none"),
    );
    let src = in_main("int(int) x = none\nprint(1)");
    let got: Vec<_> = check_source(&src)
        .into_iter()
        .filter_map(|d| d.hint)
        .collect();
    assert_eq!(got, ["declare it as ?(int(int)) x"]);
    assert_eq!(
        check_source(&in_main("?(int(int)) x = none\nprint(x == none)")).len(),
        0
    );
}

#[test]
fn test_the_article_fits_a_capital_vowel_and_a_renamed_module() {
    let src = format!(
        "enum AgeErr {{\n\tOld\n}}\n\n{}",
        nothing("void|AgeErr", " none", "void", "print")
    );
    let hint = "return err(…) with an AgeErr, or write return without a value";
    let got: Vec<_> = check_source(&src)
        .into_iter()
        .filter(|d| d.pos.line == 7)
        .map(|d| d.hint)
        .collect();
    assert_eq!(got, [Some(hint.to_string())]);

    let std = |ret: &str, value: &str| {
        format!("use std.io as sio\n\n{ret} f(sio.IoErr e) {{\n\treturn {value}\n}}\n\nvoid main() {{\n}}\n")
    };
    let hint = "return err(…) with a sio.IoErr, or change the return type of `f` to ?int";
    mismatch(
        &std("int|sio.IoErr", "none"),
        "none",
        "expected int|io.IoErr, found none",
        Some(hint),
    );
    let hint = "change the return type of `f` to int|sio.IoErr";
    mismatch(
        &std("int", "err(e)"),
        "err",
        "expected int, found err(…)",
        Some(hint),
    );
    assert_eq!(check_source(&std("int|sio.IoErr", "err(e)")), []);
}

#[test]
fn test_an_unknown_name_in_the_error_of_a_void_function_is_reported() {
    let src = nothing("void", " err(zz)", "void", "half");
    let want = [
        diag(
            &src,
            "err",
            "R12.err_place",
            "`err(zz)` is returned, but this function returns nothing",
            None,
        ),
        diag(&src, "zz", "R4.unknown_name", "unknown name `zz`", None),
    ];
    assert_eq!(check_source(&src), want);
}

#[test]
fn test_the_hint_for_a_literal_returning_a_function_compiles_as_written() {
    let start = "int inc(int i): i + 1\n\nvoid main() {\n\tprint([1, 2].map(int i {\n\t\tif i > 1 {\n\t\t\treturn inc\n\t\t}\n\t\treturn none\n\t}).len())\n}\n";
    let hint = "put the list into a variable with its type: []?(int(int)) list = …";
    mismatch(start, "none", "expected int(int), found none", Some(hint));
    let followed = start
        .replace("print([1", "[]?(int(int)) list = [1")
        .replace("}).len())", "})\n\tprint(list.len())");
    prints(&followed, "2\n");
}

/// The literal returns `value` after a 1; `before` and `after` are the text around it.
fn mapped(before: &str, value: &str, after: &str) -> String {
    format!("void main() {{\n\t{before}[1, 9].map(int i {{\n\t\tif i < 5 {{\n\t\t\treturn 1\n\t\t}}\n\t\treturn {value}\n\t}}){after}\n\tprint(xs)\n}}\n")
}

#[test]
fn test_the_hint_in_a_map_names_the_type_of_the_variable() {
    for (value, ty, shown) in [
        ("none", "[]?int", "[some(1), none]\n"),
        (ERR, "[](int|str)", "[ok(1), err(\"odd\")]\n"),
    ] {
        let found = if value == "none" { "none" } else { "err(…)" };
        let src = mapped("[]int xs = ", value, "");
        let hint = format!("declare `xs` as {ty} xs");
        let message = format!("expected int, found {found}");
        mismatch(&src, value, &message, Some(&hint));
        prints(&mapped(&format!("{ty} xs = "), value, ""), shown);
    }
}

#[test]
fn test_the_hint_for_a_literal_at_a_fixed_place_changes_the_value() {
    let src = |ty: &str, value: &str| {
        format!("{ty} apply({ty}() f): f()\n\nvoid main() {{\n\tprint(apply(() {{\n\t\treturn {value}\n\t}}))\n}}\n")
    };
    let hint = "the place of the literal asks for int: return an int";
    mismatch(
        &src("int", "none"),
        "none",
        "expected int, found none",
        Some(hint),
    );
    mismatch(
        &src("int", ERR),
        ERR,
        "expected int, found err(…)",
        Some(hint),
    );
    prints(&src("int", "7"), "7\n");
    let message = "expected ?int, found err(…)";
    mismatch(&src("?int", ERR), ERR, message, Some("return none"));
    prints(&src("?int", "none"), "none\n");
}

/// The program after doing what the hint of `d` says: the return type changed, or the value of
/// the line. `change` picks the change of the type where a hint offers both.
fn follow(src: &str, ret: &str, d: &Diag, change: bool) -> Option<(String, String)> {
    let hint = d.hint.as_deref()?;
    let new_type = hint
        .split_once("change the return type of `half` to ")
        .map(|(_, t)| t);
    let line = hint.split(", or ").find_map(|part| match part {
        "return none" => Some("return none".to_string()),
        "write return without a value" => Some("return".to_string()),
        _ if part.starts_with("return err(…) with a str") => {
            Some("return err(\"o\")".to_string())
        }
        _ if part.starts_with("return err(…) with an E") => Some("return err(E.A)".to_string()),
        _ => None,
    });
    match (new_type, line) {
        (Some(t), line) if change || line.is_none() => Some((
            src.replacen(&format!("{ret} half("), &format!("{t} half("), 1),
            t.to_string(),
        )),
        (_, Some(line)) => {
            let mut lines: Vec<&str> = src.lines().collect();
            let at = &mut lines[d.pos.line as usize - 1];
            let fixed = format!("{}{line}", &at[..d.pos.col as usize - "return ".len() - 1]);
            *at = &fixed;
            Some((lines.join("\n") + "\n", ret.to_string()))
        }
        (_, None) => panic!("unknown hint {hint:?}"),
    }
}

/// Follows the first hint until the program compiles: at most three steps, no program twice.
/// A message without a hint ends it, which only a body with two error types may do.
fn follow_to_the_end(start: &str, ret: &str, change: bool, two_errors: bool) {
    let (mut src, mut ret) = (start.to_string(), ret.to_string());
    let mut seen = vec![src.clone()];
    for _ in 0..3 {
        let diags = check_source(&src);
        let Some(d) = diags.first() else { break };
        let Some(next) = follow(&src, &ret, d, change) else {
            assert!(
                two_errors,
                "no way on from {d:?} in\n{src}\nstarted at\n{start}"
            );
            return;
        };
        (src, ret) = next;
        assert!(
            !seen.contains(&src),
            "back again:\n{src}\nstarted at\n{start}"
        );
        seen.push(src.clone());
    }
    assert_eq!(check_source(&src), [], "started at\n{start}");
    assert!(dif::compile("main.dif", src.as_bytes()).is_ok(), "{src}");
}

#[test]
fn test_following_the_hints_ends_in_a_program_that_compiles() {
    let head = "enum E {\n\tA\n}\n\n";
    let returns = ["int", "?int", "int|str", "int|E"];
    let values = ["none", ERR, "err(E.A)", "n"];
    for ret in returns {
        for first in values {
            for second in values {
                // in `T|E` another error type is a wrong argument, not a wrong return type
                let foreign = (ret == "int|str" && [first, second].contains(&"err(E.A)"))
                    || (ret == "int|E" && [first, second].contains(&ERR));
                if foreign {
                    continue;
                }
                let two_errors = [ERR, "err(E.A)"]
                    .iter()
                    .all(|e| [first, second].contains(e));
                let body = two(ret, first, second).replace("\tprint(half(3))\n", "");
                for change in [true, false] {
                    follow_to_the_end(&format!("{head}{body}"), ret, change, two_errors);
                }
            }
        }
    }
    for ret in ["void", "void|str"] {
        for first in ["", " none", " err(\"o\")"] {
            for second in ["", " none", " err(\"o\")"] {
                let src = format!("{ret} half(int n) {{\n\tif n > 5 {{\n\t\treturn{first}\n\t}}\n\tif n > 1 {{\n\t\treturn{second}\n\t}}\n\tprint(n)\n}}\n\nvoid main() {{\n}}\n");
                for change in [true, false] {
                    follow_to_the_end(&src, ret, change, false);
                }
            }
        }
    }
    let ret = "int(int)";
    for values in [("none", "g"), (ERR, "none"), ("none", "none")] {
        let src = format!("{ret} half(int(int) g, int n) {{\n\tif n > 5 {{\n\t\treturn {}\n\t}}\n\treturn {}\n}}\n\nvoid main() {{\n}}\n", values.0, values.1);
        // a function type has no `|E`, so an `err(…)` there has no hint
        follow_to_the_end(&src, ret, true, values.0 == ERR);
    }
}

/// `none` at a `?T|E` place is the empty value, not an error: the type the hints suggest.
#[test]
fn test_none_at_an_optional_result_is_no_error() {
    let decls = "struct S {\n\t?int|str a = none\n}\n\n?int|str f() {\n\treturn (none)\n}\n\nvoid show(?int|str v) {\n\tprint(v)\n}\n\n";
    let body = "print(f())\n?int|str x = none\nprint(x)\nx = none\nprint(x == none)\nshow(none)\nS s = S{}\nprint(s.a)\n[](?int|str) xs = [none, 1]\nprint(xs)";
    let src = format!("{decls}{}", in_main(body));
    prints(
        &src,
        "ok(none)\nok(none)\ntrue\nok(none)\nok(none)\n[ok(none), ok(some(1))]\n",
    );
}

/// `?(int|str) a = <value>` in `main`, after `enum E`.
fn declared(value: &str) -> String {
    format!("enum E {{\n\tA\n}}\n\nvoid main() {{\n\t?(int|str) a = {value}\n\tprint(a)\n}}\n")
}

#[test]
fn test_err_at_an_optional_result_declares_the_result_itself() {
    let msg = "expected ?(int|str), found err(…)";
    let hint = "write none, or declare it as int|str a";
    mismatch(&declared(ERR), "err", msg, Some(hint));
    mismatch(&declared("err(E.A)"), "err", msg, Some("write none"));
    prints(&declared("none"), "none\n");
    prints(
        &declared(ERR).replace("?(int|str)", "int|str"),
        "err(\"odd\")\n",
    );
}

/// `f` of type `?(int|str)` with the body `body`; `main` prints `f(1)`.
fn optional_result_fn(body: &str) -> String {
    format!("?(int|str) f(int n) {{\n{body}}}\n\nvoid main() {{\n\tprint(f(1))\n}}\n")
}

#[test]
fn test_return_err_in_an_optional_result_function_names_a_type_that_can_be_written() {
    let msg = "expected ?(int|str), found err(…)";
    let plain = optional_result_fn("\treturn err(\"odd\")\n");
    let hint = "return none, or change the return type of `f` to int|str";
    mismatch(&plain, "err", msg, Some(hint));
    prints(&plain.replace("?(int|str)", "int|str"), "err(\"odd\")\n");

    let other = optional_result_fn("\treturn err(3)\n");
    mismatch(&other, "err", msg, Some("return none"));
    prints(&other.replace("err(3)", "none"), "none\n");

    let with_none =
        optional_result_fn("\tif n == 0 {\n\t\treturn none\n\t}\n\treturn err(\"odd\")\n");
    let hint = "return none, or change the return type of `f` to ?int|str";
    mismatch(&with_none, "err", msg, Some(hint));
    prints(
        &with_none.replace("?(int|str)", "?int|str"),
        "err(\"odd\")\n",
    );
}

#[test]
fn test_err_as_argument_and_field_value_names_the_optional_result_in_parentheses() {
    let types = "struct S {\n\t?(int|str) v\n}\n\nvoid g(?(int|str) x) {\n\tprint(x)\n}\n\n";
    let msg = "expected ?(int|str), found err(…)";
    let hint = "write none; a ?(int|str) holds no error";
    for body in [
        "g(@)",
        "print(S{v: @})",
        "S s = S{v: none}\ns.v = @\nprint(s)",
    ] {
        let src = format!("{types}{}", in_main(&body.replace('@', ERR)));
        mismatch(&src, "err", msg, Some(hint));
        let fixed = format!("{types}{}", in_main(&body.replace('@', "none")));
        assert_eq!(check_source(&fixed), [], "{fixed}");
    }
}

#[test]
fn test_nested_types_stand_in_messages_as_they_are_written() {
    let head = "int inc(int x) {\n\treturn x + 1\n}\n\nstruct Box[T] {\n\tT v\n}\n\n";
    let cases = [
        ("?(int(int))", "inc"),
        ("?(int|str)", "some(1)"),
        ("[](int(int))", "[inc]"),
        ("map[str](int(int))", "{\"a\": inc}"),
        ("map[(int(int))]int", "{}"),
        ("Box[?(int|str)]", "Box{v: some(1)}"),
        ("[](int|str)", "[1]"),
        ("map[(int|str)]int", "{}"),
        ("[]?int", "[1]"),
        ("?int|str", "1"),
        ("?int(int)", "lookup"),
        ("Box[int(int)]", "Box{v: inc}"),
        ("Box[int|str]", "Box{v: 1}"),
    ];
    for (ty, value) in cases {
        let value = if value == "lookup" {
            "[1].first"
        } else {
            value
        };
        let src = format!(
            "{head}{}",
            in_main(&format!("{ty} a = {value}\nbool b = a"))
        );
        let got: Vec<_> = check_source(&src).into_iter().map(|d| d.msg).collect();
        assert_eq!(
            got.last(),
            Some(&format!("expected bool, found {ty}")),
            "{src}"
        );
    }
    let src = format!(
        "int|str g() {{\n\treturn 1\n}}\n\n?int|str f() {{\n\treturn g()\n}}\n\n{}",
        in_main("?(int|str) a = some(1)\n?int|str b = f()\na = b")
    );
    let msg = "expected ?(int|str), found ?int|str";
    assert_eq!(
        check_source(&src).pop().map(|d| d.msg),
        Some(msg.to_string())
    );
}

/// `f` of type `ret` with the body `body`, next to `inc` and `g`, which gives an `int|str`.
fn beside_g(ret: &str, body: &str) -> String {
    format!(
        "int inc(int x) {{\n\treturn x + 1\n}}\n\nint|str g() {{\n\treturn 1\n}}\n\n{ret} f(?int a) {{\n{body}}}\n\nvoid main() {{\n}}\n"
    )
}

fn first_hint(src: &str) -> Option<String> {
    check_source(src).into_iter().find_map(|d| d.hint)
}

#[test]
fn test_try_hint_writes_a_return_type_that_compiles() {
    let body = "\tint n = try a\n\tprint(n)\n\treturn inc\n";
    let hint = "change the return type to ?(int(int)), or use ?? or switch";
    assert_eq!(
        first_hint(&beside_g("int(int)", body)),
        Some(hint.to_string())
    );
    assert_eq!(check_source(&beside_g("?(int(int))", body)), []);
    let body = "\tint n = try g()\n\tprint(n)\n\treturn inc\n";
    let hint = Some("use ?? or switch".to_string());
    assert_eq!(first_hint(&beside_g("int(int)", body)), hint);
}

#[test]
fn test_or_hint_writes_no_second_bang() {
    let body = "\treturn try g() or 2\n";
    let hint = "remove the or part, or return int|str";
    assert_eq!(
        first_hint(&beside_g("?(int|str)", body)),
        Some(hint.to_string())
    );
    assert_eq!(check_source(&beside_g("int|str", "\treturn try g()\n")), []);
    let body = "\tint n = try g() or 2\n\tprint(n)\n\treturn inc\n";
    let hint = Some("remove the or part".to_string());
    assert_eq!(first_hint(&beside_g("?(int(int))", body)), hint);
}
