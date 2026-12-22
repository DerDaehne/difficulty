//! The hints of a `none` or `err(…)` whose type does not fit its place (R12): every kind of
//! place against both values and a plain one, compared as whole diagnostics. Every suggestion
//! a hint makes is written out as a program, built and run.

use std::process::Command;

use dif::check_source;
use dif::diag::{Diag, Pos};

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
    let r = Command::new(env!("CARGO_BIN_EXE_dif"))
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
    let hint = "return none, or change the return type of `half` to int!str";
    let src = half("?int", ERR);
    mismatch(&src, ERR, "expected ?int, found err(…)", Some(hint));
    let src = half("?int", "(err(\"odd\"))");
    mismatch(&src, ERR, "expected ?int, found err(…)", Some(hint));
    prints(&half("?int", "none"), "none\n");
    prints(&half("int!str", ERR), "err(\"odd\")\n");
}

#[test]
fn test_err_in_a_plain_function_offers_a_result() {
    let hint = "change the return type of `half` to int!str";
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
    let src = half("int!str", "none");
    let hint = "return err(…) with a str, or change the return type of `half` to ?int";
    mismatch(&src, "none", "expected int!str, found none", Some(hint));
    prints(&half("int!str", ERR), "err(\"odd\")\n");
    prints(&half("?int", "none"), "none\n");
    // the article follows the error type
    let src = half("int!int", "none");
    let hint = "return err(…) with an int, or change the return type of `half` to ?int";
    mismatch(&src, "none", "expected int!int, found none", Some(hint));
    prints(&half("int!int", "err(3)"), "err(3)\n");
}

#[test]
fn test_none_in_a_void_result_function_offers_err_or_a_bare_return() {
    let src = nothing("void!str", " none", "void!str", "try half");
    let hint = "return err(…) with a str, or write return without a value";
    mismatch(&src, "none", "expected void!str, found none", Some(hint));
    let err = nothing("void!str", " err(\"odd\")", "void!str", "try half");
    runs(&err, "", "error: odd\n", 1);
    prints(&nothing("void!str", "", "void!str", "try half"), "done\n");
}

#[test]
fn test_err_in_a_void_function_is_one_message_that_offers_void_result() {
    let src = nothing("void", " err(\"odd\")", "void", "half");
    let want = diag(
        &src,
        ERR,
        "R12.err_place",
        "`err(…)` needs a place of type T!E",
        Some("change the return type of `half` to void!str"),
    );
    assert_eq!(check_source(&src), [want]);
    let fixed = nothing("void!str", " err(\"odd\")", "void!str", "try half");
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
            "`none` needs a place of type ?T",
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
        "`err(…)` needs a place of type T!E",
        Some("change the return type of `main` to void!str"),
    );
    assert_eq!(check_source(src), [want]);
    let fixed = "void!str main() {\n\tprint(1)\n\treturn err(\"odd\")\n}\n";
    runs(fixed, "1\n", "error: odd\n", 1);
    // `main` returns nothing or `void!E`: no other return type is offered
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
    let hint = "return none, or change the return type of `get` to T!T";
    let src = get("?T", "err(x)");
    mismatch(&src, "err", "expected ?T, found err(…)", Some(hint));
    prints(&get("?T", "none"), "none\n");
    prints(&get("T!T", "err(x)"), "err(1)\n");
}

/// The literal `f` of type `ret(int)`, whose body returns `value`; `main` prints `f(1)`.
fn literal(ret: &str, value: &str) -> String {
    format!(
        "void main() {{\n\t{ret}(int) f = {ret}(int n) {{\n\t\treturn {value}\n\t}}\n\tprint(f(1))\n}}\n"
    )
}

#[test]
fn test_a_function_literal_is_called_the_literal() {
    let src = literal("?int", ERR);
    let hint = "return none, or change the return type of the literal to int!str";
    mismatch(&src, ERR, "expected ?int, found err(…)", Some(hint));
    prints(&literal("?int", "none"), "none\n");
    prints(&literal("int!str", ERR), "err(\"odd\")\n");

    let src = literal("int", "none");
    let hint = "change the return type of the literal to ?int";
    mismatch(&src, "none", "expected int, found none", Some(hint));
    prints(&literal("?int", "none"), "none\n");

    let void = |ret: &str, value: &str, call: &str| {
        format!("void!str main() {{\n\t{ret}(int) f = {ret}(int n) {{\n\t\tprint(n)\n\t\treturn{value}\n\t}}\n\t{call}(1)\n}}\n")
    };
    let src = void("void", " err(\"odd\")", "f");
    let want = diag(
        &src,
        ERR,
        "R12.err_place",
        "`err(…)` needs a place of type T!E",
        Some("change the return type of the literal to void!str"),
    );
    assert_eq!(check_source(&src), [want]);
    runs(
        &void("void!str", " err(\"odd\")", "try f"),
        "1\n",
        "error: odd\n",
        1,
    );
    let src = void("void", " none", "f");
    let want = diag(
        &src,
        "none",
        "R12.none_place",
        "`none` needs a place of type ?T",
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
    let hint = "write none, or declare it as int!str x";
    mismatch(&src, ERR, "expected ?int, found err(…)", Some(hint));
    prints(&in_main("?int x = none\nprint(x)"), "none\n");
    prints(
        &in_main("int!str x = err(\"odd\")\nprint(x)"),
        "err(\"odd\")\n",
    );

    let src = in_main("int!str x = none\nprint(x)");
    let hint = "declare it as ?int x";
    mismatch(&src, "none", "expected int!str, found none", Some(hint));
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
    let hint = "return none, or change the return type of `half` to int!CalcErr";
    mismatch(
        &with("?int", value),
        value,
        "expected ?int, found err(…)",
        Some(hint),
    );
    prints(&with("int!CalcErr", value), "err(CalcErr.DivByZero)\n");

    let hint = "return none, or change the return type of `half` to int!int";
    mismatch(
        &half("?int", "err(5)"),
        "err",
        "expected ?int, found err(…)",
        Some(hint),
    );
    prints(&half("int!int", "err(5)"), "err(5)\n");

    let hint = "change the return type of `half` to int![]int";
    mismatch(
        &half("int", "err([5])"),
        "err",
        "expected int, found err(…)",
        Some(hint),
    );
    prints(&half("int![]int", "err([5])"), "err([5])\n");
}

#[test]
fn test_an_error_type_that_cannot_follow_the_bang_leaves_that_part_out() {
    // a `?str`, a result and a function type cannot be written after `!`
    for (param, value) in [
        ("?str", "err(e)"),
        ("int!str", "err(e)"),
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
        "`err(…)` needs a place of type T!E",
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
        ("int!str", ERR),
        ("int!str", "1"),
        ("?int!str", "none"),
        ("?int!str", ERR),
        ("?int!str", "1"),
    ] {
        assert_eq!(check_source(&half(ret, value)), [], "{ret} {value}");
        assert_eq!(
            check_source(&literal(ret, value)),
            [],
            "literal {ret} {value}"
        );
    }
    let src = nothing("void!str", " err(\"odd\")", "void!str", "try half");
    assert_eq!(check_source(&src), []);
    let src = nothing("void!str", " 3", "void!str", "try half");
    mismatch(&src, "3\n", "expected void!str, found int", None);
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
        Some("declare it as int!str y"),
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
    let src = half("int!str", "err(5)");
    mismatch(&src, "5)", "expected str, found int", None);
}

#[test]
fn test_without_a_place_and_in_a_test_block_the_messages_stay() {
    for (body, id, msg) in [
        (
            "print(none)",
            "R12.none_place",
            "`none` needs a place of type ?T",
        ),
        (
            "print(none == none)",
            "R12.none_place",
            "`none` needs a place of type ?T",
        ),
        (
            "print(err(1))",
            "R12.err_place",
            "`err(…)` needs a place of type T!E",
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
            [diag(&src, at, id, msg, None)],
            "{body}"
        );
    }

    let src = "test \"t\" {\n\treturn err(\"odd\")\n}\n\nvoid main() {\n}\n";
    let want = [
        diag(
            src,
            "err",
            "R12.err_place",
            "`err(…)` needs a place of type T!E",
            None,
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
    let hint = "return none, or change the return type of `f` to []int!str";
    mismatch(
        &src("?[]int", ERR),
        ERR,
        "expected ?[]int, found err(…)",
        Some(hint),
    );
    prints(&src("[]int!str", ERR), "err(\"odd\")\n");
    let hint = "change the return type of `f` to [](int!str)!str";
    mismatch(
        &src("[](int!str)", ERR),
        ERR,
        "expected [](int!str), found err(…)",
        Some(hint),
    );
    prints(&src("[](int!str)!str", ERR), "err(\"odd\")\n");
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
