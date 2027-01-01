//! Patterns and the hints around them and `try` (R10, R12): a case of the other form, a pattern
//! inside `ok(…)`, `err(…)` or `some(…)`, and a sign behind `try`. Every suggestion a hint makes
//! is written out as a program, built and run.

mod dif_command;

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
    let r = dif_command::dif()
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
fn test_a_pattern_inside_a_pattern_takes_the_value_of_its_variant() {
    for (value, printed) in [("err(E.Two(8, \"s\"))", "8\ns\n"), ("err(E.Zero)", "0\n")] {
        let bracketed = case("ok(v)", "print(v)")
            + &case("err(E.Two(a, b))", "print(a)\n\t\tprint(b)")
            + &case("err(E.Zero)", "print(0)");
        prints(&switch("int!E", value, &bracketed), printed);
        let short = case("ok v", "print(v)")
            + &case("err Two(a, b)", "print(a)\n\t\tprint(b)")
            + &case("err Zero", "print(0)");
        prints(&switch("int!E", value, &short), printed);
    }
    let cases = case("some(E.Two(_, b))", "print(b)") + "\tdefault:\n\t\tprint(2)\n";
    prints(&switch("?E", "E.Two(1, \"t\")", &cases), "t\n");
    prints(&switch("?E", "E.Zero", &cases), "2\n");
    prints(&switch("?E", "none", &cases), "2\n");
}

#[test]
fn test_a_hint_for_a_pattern_inside_a_pattern_keeps_what_stands_before_it() {
    let nothing = "R10.nothing_bound 14:11: this pattern names none of the values of `E.Two`, so it needs no `(_, _)`";
    let ok = case("ok v", "print(v)");
    let rest = case("err e", "print(e)");
    let result = |pattern: &str| {
        let pattern = case(pattern, "print(9)");
        switch(
            "int!E",
            "err E.Two(8, \"s\")",
            &format!("{ok}{pattern}{rest}"),
        )
    };
    let want = format!("{nothing} (case err Two:)");
    let wrong = result("err Two(_, _)").replace("E.Two(8", "Two(8");
    assert_eq!(only(&wrong), want);
    prints(&wrong.replace("Two(_, _)", "Two"), "9\n");
    let twice = wrong.replace("\tcase err e:", "\tcase err Two(_, _):");
    let hints = check_source(&twice).into_iter().filter_map(|d| d.hint);
    let cases: Vec<_> = hints.filter(|h| h.starts_with("case ")).collect();
    assert_eq!(cases, ["case err Two:"; 2]);

    let optional = |pattern: &str| {
        let cases = case(pattern, "print(9)") + "\tdefault:\n\t\tprint(2)\n";
        switch("?E", "Two(1, \"t\")", &cases)
    };
    let wrong = optional("some Two(_, _)");
    assert_eq!(
        only(&wrong),
        want.replace("14:11", "12:12").replace("err", "some")
    );
    prints(&wrong.replace("Two(_, _)", "Two"), "9\n");
}

#[test]
fn test_a_missing_variant_inside_a_pattern_is_named() {
    let cases = case("ok(v)", "print(v)") + &case("err(E.Zero)", "print(0)");
    let want = "R10.switch_missing 11:2: switch does not handle err E.Two (add case err E.Two: …, or default:)";
    assert_eq!(only(&switch("int!E", "1", &cases)), want);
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
