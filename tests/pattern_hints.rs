//! The hints around patterns and `try` (R10, R12): a case of the other form, a pattern inside
//! `ok(…)`, `err(…)` or `some(…)`, and a sign behind `try`. Every suggestion a hint makes is
//! written out as a program, built and run.

use std::process::Command;

use dif::{check_source, fix_source};

/// The only diagnostic of `src`, as `id line:col: message (hint)`.
#[track_caller]
fn only(src: &str) -> String {
    let diags = check_source(src);
    assert_eq!(diags.len(), 1, "{src}\n{diags:#?}");
    let d = &diags[0];
    let hint = d.hint.as_deref().unwrap_or("");
    format!("{} {}:{}: {} ({hint})", d.id, d.pos.line, d.pos.col, d.msg)
}

/// `src` compiles, runs and prints `stdout`.
#[track_caller]
fn prints(src: &str, stdout: &str) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    assert_eq!(check_source(src), [], "{src}");
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dif-patterns-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.dif"), src).unwrap();
    let r = Command::new(env!("CARGO_BIN_EXE_dif"))
        .current_dir(&dir)
        .args(["run", "main.dif"])
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(String::from_utf8_lossy(&r.stdout), stdout, "{src}");
    assert_eq!(r.status.code(), Some(0), "{src}");
}

const ENUM: &str = "enum E {\n\tZero\n\tTwo(int a, str b)\n}\n\n";

/// `main` switches over `f()` of type `ty` with `cases`; the `switch` is at line 11.
fn switch(ty: &str, value: &str, cases: &str) -> String {
    format!("{ENUM}{ty} f() {{\n\treturn {value}\n}}\n\nvoid main() {{\n\tswitch f() {{\n{cases}\t}}\n}}\n")
}

fn case(pattern: &str, body: &str) -> String {
    format!("\tcase {pattern}:\n\t\t{body}\n")
}

#[test]
fn test_cases_of_the_other_form_give_one_message_with_the_cases_of_the_type() {
    let cases = case("ok(v)", "print(v)") + &case("err(w)", "print(w)");
    let want = "R8.switch_wrong_type 12:7: `ok` needs a switch over T!E, found ?int (a ?int has the cases some(n) and none)";
    assert_eq!(only(&switch("?int", "1", &cases)), want);

    let mixed = case("ok(v)", "print(v)") + &case("none", "print(0)");
    assert_eq!(only(&switch("?int", "1", &mixed)), want);

    let cases = case("some(v)", "print(v)") + &case("none", "print(0)");
    let want = "R8.switch_wrong_type 12:7: `some` needs a switch over ?T, found int!str (an int!str has the cases ok(n) and err(e))";
    assert_eq!(only(&switch("int!str", "1", &cases)), want);

    let want = "R8.switch_wrong_type 12:7: `some` needs a switch over ?T, found void!str (a void!str has the cases ok and err(e))";
    let src = format!(
        "void!str f() {{\n}}\n\n{}",
        "void main() {\n\tswitch f() {\n\tcase some:\n\t\tprint(1)\n\t}\n}\n"
    );
    let want = want.replace("12:7", "6:7");
    assert_eq!(only(&src), want);
}

#[test]
fn test_the_named_cases_compile_also_where_their_names_are_taken() {
    let src = "?int f() {\n\treturn 1\n}\n\nvoid main() {\n\tint n = 7\n\tswitch f() {\n\tcase ok:\n\t\tprint(n)\n\t}\n}\n";
    let want = "R8.switch_wrong_type 8:7: `ok` needs a switch over T!E, found ?int (a ?int has the cases some(n2) and none)";
    assert_eq!(only(src), want);
    let fixed = src.replace(
        "case ok:\n\t\tprint(n)\n",
        "case some(n2):\n\t\tprint(n + n2)\n\tcase none:\n\t\tprint(n)\n",
    );
    prints(&fixed, "8\n");
}

#[test]
fn test_a_wrong_case_over_a_plain_type_and_a_missing_case_stay_as_they_were() {
    let src =
        "void main() {\n\tswitch 1 {\n\tcase ok:\n\t\tprint(1)\n\tdefault:\n\t\tprint(2)\n\t}\n}\n";
    assert_eq!(
        only(src),
        "R8.switch_wrong_type 3:7: `ok` needs a switch over T!E, found int ()"
    );
    let src = switch("?int", "1", &case("none", "print(0)"));
    let want =
        "R10.switch_missing 11:2: switch does not handle some (add case some: …, or default:)";
    assert_eq!(only(&src), want);
}

#[test]
fn test_a_pattern_inside_a_pattern_shows_the_second_switch_once() {
    let cases = case("ok(v)", "print(v)")
        + &case("err(E.Two(a, _))", "print(a)")
        + &case("err(E.Zero)", "print(0)");
    let want = "R10.nested_pattern 14:11: a pattern does not look inside err(…) (case err(e): then switch e { case E.Two(a): … })";
    let want = want.replace("E.Two(a)", "E.Two(a, _)");
    assert_eq!(only(&switch("int!E", "1", &cases)), want);

    for (ty, pattern, want) in [
        (
            "int!E",
            "err(E.Zero)",
            "err(e): then switch e { case E.Zero: … }",
        ),
        (
            "int!E",
            "err(E.Two(int a, str b))",
            "err(e): then switch e { case E.Two(a, b): … }",
        ),
        (
            "int!E",
            "err(E.Two(_, _))",
            "err(e): then switch e { case E.Two: … }",
        ),
        (
            "?E",
            "some(E.Zero)",
            "some(x): then switch x { case E.Zero: … }",
        ),
        (
            "E!str",
            "ok(E.Two(a, b))",
            "ok(n): then switch n { case E.Two(a, b): … }",
        ),
    ] {
        let kind = &pattern[..pattern.find('(').unwrap()];
        let src = switch(
            ty,
            "E.Zero",
            &(case(pattern, "print(1)") + "\tdefault:\n\t\tprint(2)\n"),
        );
        let want = format!(
            "R10.nested_pattern 12:{}: a pattern does not look inside {kind}(…) (case {want})",
            8 + kind.len()
        );
        assert_eq!(only(&src), want);
    }
}

#[test]
fn test_the_second_switch_prints_the_value_of_the_variant_also_where_e_is_taken() {
    let src = switch(
        "int!E",
        "err(E.Two(8, \"s\"))",
        &(case("err(E.Two(a, b))", "print(a)\n\t\tprint(b)") + "\tdefault:\n\t\tprint(2)\n"),
    )
    .replace("\tswitch f() {", "\tint e = 1\n\tprint(e)\n\tswitch f() {");
    let want = "case err(e2): then switch e2 { case E.Two(a, b): … }";
    assert_eq!(check_source(&src)[0].hint.as_deref(), Some(want));
    let followed = src.replace(
        "case err(E.Two(a, b)):\n\t\tprint(a)\n\t\tprint(b)\n",
        "case err(e2):\n\t\tswitch e2 {\n\t\tcase E.Two(a, b):\n\t\t\tprint(a)\n\t\t\tprint(b)\n\t\tdefault:\n\t\t\tprint(3)\n\t\t}\n",
    );
    prints(&followed, "1\n8\ns\n");
}

#[test]
fn test_a_type_before_a_name_is_only_the_removed_form_and_a_sign_before_try_stays_valid() {
    let src = "use std.io\n\nint!io.IoErr f() {\n\treturn 1\n}\n\nint!io.IoErr g(int x) {\n\treturn -try f() + try f() * x\n}\n\nvoid main() {\n\tswitch g(-2) {\n\tcase ok(int n):\n\t\tprint(n)\n\tcase err(io.IoErr e):\n\t\tprint(e)\n\t}\n}\n";
    let (fixed, rest, n) = fix_source("main.dif", src, false);
    assert_eq!((rest, n), (vec![], 2));
    prints(&fixed, "-3\n");
}

#[test]
fn test_a_sign_behind_try_is_moved_before_it() {
    for (sign, value) in [("-", "-3"), ("~", "-4")] {
        let src = format!("?int f(str s) {{\n\treturn try {sign}s.parse_int()\n}}\n\nvoid main() {{\n\tprint(f(\"3\"))\n}}\n");
        let want = format!("S1.expected_expr 2:13: expected an expression, found `{sign}` (the sign goes before try: {sign}try s.parse_int())");
        assert_eq!(only(&src), want);
        let (fixed, rest, _) = fix_source("main.dif", &src, false);
        assert_eq!(rest, []);
        prints(&fixed, &format!("some({value})\n"));
    }
    let src = "?bool f() {\n\treturn true\n}\n\n?bool g() {\n\treturn try !f()\n}\n\nvoid main() {\n\tprint(g())\n}\n";
    let (fixed, _, _) = fix_source("main.dif", src, false);
    assert_eq!(fixed, src.replace("try !", "!try "));
    prints(&fixed, "some(false)\n");
}

#[test]
fn test_two_signs_around_try_get_no_fix() {
    for body in ["try --x", "-try -x", "try - -x"] {
        let diags = check_source(&format!(
            "void f(int x) {{\n\t_ = {body}\n}}\n\nvoid main() {{\n}}\n"
        ));
        assert!(diags.iter().all(|d| d.fix.is_none()), "{body}: {diags:#?}");
    }
}
