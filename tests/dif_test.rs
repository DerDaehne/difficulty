//! `dif test` (R18): selection, one process per test, exit codes, `--json`, and the
//! error exit of `void|E main` (R12). The spec examples are in tests/golden.rs.

use std::path::PathBuf;
use std::process::Command;

mod dif_command;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("dif-cli-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    fn file(&self, path: &str, text: &str) {
        let p = self.0.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    /// Runs `dif <args>` in the directory: (stdout, stderr, exit code).
    fn dif(&self, args: &[&str]) -> (String, String, i32) {
        let r = dif_command::dif()
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        (
            text(&r.stdout),
            text(&r.stderr),
            r.status.code().unwrap_or(-1),
        )
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const ADD: &str = "int add(int a, int b) {
    return a + b
}

test \"addition\" {
    assert(add(2, 3) == 5)
}

test \"subtraction\" {
    assert(add(5, -3) == 2)
}
";

#[test]
fn passing_tests_exit_zero() {
    let d = Dir::new("pass");
    d.file("add.dif", ADD);
    let (out, err, code) = d.dif(&["test", "add.dif"]);
    assert_eq!(
        (out.as_str(), err.as_str(), code),
        ("test result: 2 passed, 0 failed\n", "", 0)
    );
    let (out, err, code) = d.dif(&["test", "add.dif", "--all"]);
    let want = "ok   add.dif:5 test \"addition\"\nok   add.dif:9 test \"subtraction\"\ntest result: 2 passed, 0 failed\n";
    assert_eq!((out.as_str(), err.as_str(), code), (want, "", 0));
}

#[test]
fn filter_selects_by_name_and_needs_a_path() {
    let d = Dir::new("filter");
    d.file("add.dif", ADD);
    let (out, _, code) = d.dif(&["test", ".", "sub"]);
    assert_eq!(
        (out.as_str(), code),
        ("test result: 1 passed, 0 failed\n", 0)
    );
    let (out, _, code) = d.dif(&["test", "--all", ".", "sub"]);
    let want = "ok   add.dif:9 test \"subtraction\"\ntest result: 1 passed, 0 failed\n";
    assert_eq!((out.as_str(), code), (want, 0));
    // case counts
    let (out, err, code) = d.dif(&["test", ".", "Sub"]);
    assert_eq!(
        (out.as_str(), err.as_str(), code),
        ("", "error: no test matches \"Sub\"\n", 1)
    );
}

#[test]
fn no_tests_is_an_error() {
    let d = Dir::new("none");
    d.file("a.dif", "void main() {\n    print(1)\n}\n");
    let (out, err, code) = d.dif(&["test"]);
    assert_eq!(
        (out.as_str(), err.as_str(), code),
        ("", "error: no tests found\n", 1)
    );
}

#[test]
fn files_that_do_not_compile_stop_the_run() {
    let d = Dir::new("broken");
    d.file("a_good.dif", ADD);
    d.file("b_bad.dif", "test \"x\" {\n    assert(y == 1)\n}\n");
    let (out, err, code) = d.dif(&["test", "."]);
    assert_eq!((out.as_str(), code), ("", 2));
    assert!(err.starts_with("b_bad.dif:2:12: error[R4]"), "{err}");
    // a wrong call is exit 2 as well
    assert_eq!(d.dif(&["test", "--bogus"]).2, 2);
    assert_eq!(d.dif(&["test", "a", "b", "c"]).2, 2);
    assert_eq!(d.dif(&["test", "missing.dif"]).2, 2);
}

#[test]
fn directories_are_searched_in_path_order() {
    let d = Dir::new("tree");
    d.file("z.dif", "test \"z\" {\n    assert(true)\n}\n");
    d.file("sub/m.dif", "test \"m\" {\n    assert(true)\n}\n");
    d.file("a.dif", "test \"a\" {\n    assert(true)\n}\n");
    d.file("notes.txt", "ignored");
    let (out, _, code) = d.dif(&["test", "--all"]);
    let want = "ok   a.dif:1 test \"a\"\nok   sub/m.dif:1 test \"m\"\nok   z.dif:1 test \"z\"\ntest result: 3 passed, 0 failed\n";
    assert_eq!((out.as_str(), code), (want, 0));
}

#[test]
fn only_failed_tests_are_listed_and_all_adds_the_passed_ones() {
    let d = Dir::new("only-failed");
    d.file("a.dif", "test \"one\" {\n\tassert(true)\n}\n");
    d.file(
        "sub/b.dif",
        "test \"two\" {\n\tassert(1 == 2)\n}\n\ntest \"three\" {\n\tassert(true)\n}\n",
    );
    let failure = "FAIL sub/b.dif:1 test \"two\"\n    sub/b.dif:2:2: assertion failed: 1 == 2\n";
    let result = "test result: 2 passed, 1 failed\n";
    let (out, err, code) = d.dif(&["test"]);
    assert_eq!(
        (out, err, code),
        (format!("{failure}{result}"), String::new(), 1)
    );
    let (out, _, code) = d.dif(&["test", "--all"]);
    let all =
        format!("ok   a.dif:1 test \"one\"\n{failure}ok   sub/b.dif:5 test \"three\"\n{result}");
    assert_eq!((out, code), (all, 1));
    // `--json` names every test anyway
    let json = d.dif(&["test", "--json"]);
    assert_eq!(d.dif(&["test", "--all", "--json"]), json);
    assert!(json.0.contains("\"name\":\"three\""), "{}", json.0);
}

#[test]
fn a_crash_or_timeout_hits_only_its_test() {
    let d = Dir::new("crash");
    d.file(
        "c.dif",
        "int down(int n) {
    return down(n + 1) + 1
}

int spin() {
    while true {
    }
}

test \"fine\" {
    assert(1 == 1)
}

test \"stack\" {
    print(\"before\")
    print(down(0))
}

test \"spins\" {
    print(spin())
}

test \"overflow\" {
    int big = 9223372036854775807
    assert_panic(\"integer overflow\", () {
        print(big + 1)
    })
}
",
    );
    let (out, _, code) = d.dif(&["test", "c.dif", "--all"]);
    let want = "ok   c.dif:10 test \"fine\"
FAIL c.dif:14 test \"stack\"
    stack overflow
    output:
        before
FAIL c.dif:19 test \"spins\"
    timed out after 10 s
ok   c.dif:23 test \"overflow\"
test result: 2 passed, 2 failed
";
    assert_eq!((out.as_str(), code), (want, 1));
    let (json, _, _) = d.dif(&["test", "c.dif", "stack", "--json"]);
    assert!(
        json.contains("\"failure\":{\"kind\":\"crash\",\"line\":null,\"column\":null,\"offset\":null,\"message\":\"stack overflow\",\"values\":[],\"output\":\"before\\n\"}"),
        "{json}"
    );
}

#[test]
fn failures_show_values_text_and_position() {
    let d = Dir::new("values");
    d.file(
        "v.dif",
        "struct P {
    int x
    str s
}

?int none_of() {
    return none
}

test \"shown\" {
    P p = P{x: 1, s: \"a\\nb\"}
    assert(p.x == 1 && p.s == \"a\"
        && none_of() != none)
}

test \"try none\" {
    int v = try none_of()
    assert(v == 1)
}

test \"assert inside a loop\" {
    for int i in range(3) {
        assert(i < 2)
    }
}

test \"wrong panic\" {
    int z = 0
    assert_panic(\"zzz\", () {
        print(1 / z)
    })
}

test \"no panic\" {
    assert_panic(\"zzz\", () {
        assert(true)
    })
}
",
    );
    let (out, _, code) = d.dif(&["test", "v.dif"]);
    let want = "FAIL v.dif:10 test \"shown\"
    v.dif:12:5: assertion failed: p.x == 1 && p.s == \"a\" && none_of() != none
        p.x = 1
        p.s = \"a\\nb\"
FAIL v.dif:16 test \"try none\"
    v.dif:17:13: try failed: none
FAIL v.dif:21 test \"assert inside a loop\"
    v.dif:23:9: assertion failed: i < 2
        i = 2
FAIL v.dif:27 test \"wrong panic\"
    v.dif:29:5: expected a panic containing \"zzz\", got \"division by zero\"
FAIL v.dif:34 test \"no panic\"
    v.dif:35:5: expected a panic containing \"zzz\", but the block finished
test result: 0 passed, 5 failed
";
    assert_eq!((out.as_str(), code), (want, 1));
}

#[test]
fn a_loop_in_a_test_ends_the_test_if_its_source_failed() {
    let d = Dir::new("loop");
    d.file(
        "t.dif",
        "[]str|str names(int n) {
    if n < 0 { return err(\"no names\") }
    return [\"a{n}\", \"b{n}\"]
}

test \"names\" {
    str all = \"\"
    for int i, str s in try names(1) { all += \"{i}{s}\" }
    assert(all == \"0a11b1\")
}

test \"no names\" {
    for str s in try names(-1) { print(s) }
}
",
    );
    let (out, _, code) = d.dif(&["test", "t.dif"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("no names\n"), "{out}");
    assert!(out.contains("t.dif:13:18"), "{out}");
    assert!(out.contains("1 passed, 1 failed"), "{out}");
}

#[test]
fn run_and_build_leave_tests_out_and_main_errors_exit_one() {
    let d = Dir::new("run");
    d.file(
        "m.dif",
        "enum E {
    Bad(str why)
}

void|E fail() {
    return err(E.Bad(\"no \\\"way\\\"\"))
}

void|E main() {
    print(\"before\")
    try fail()
    print(\"after\")
}

test \"never runs\" {
    assert(false)
}
",
    );
    let (out, err, code) = d.dif(&["run", "m.dif"]);
    assert_eq!(
        (out.as_str(), err.as_str(), code),
        ("before\n", "error: E.Bad(\"no \\\"way\\\"\")\n", 1)
    );
    d.file(
        "s.dif",
        "void|str main() {\n    return err(\"plain text\")\n}\n",
    );
    let (out, err, code) = d.dif(&["run", "s.dif"]);
    assert_eq!(
        (out.as_str(), err.as_str(), code),
        ("", "error: plain text\n", 1)
    );
    // a test file without main still checks
    assert_eq!(d.dif(&["check", "m.dif"]).2, 0);
}

#[test]
fn ledger_example_runs_and_tests() {
    let d = Dir::new("ledger");
    let ledger = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/ledger.dif");
    let (out, err, code) = d.dif(&["run", ledger]);
    let want = "100\nerr(TxErr.Frozen)\nerr(TxErr.Empty)\nAccount{owner: \"nobody\", balance: 0, frozen: false}\n";
    assert_eq!(
        (out.as_str(), err.as_str(), code),
        (want, "error: TxErr.Insufficient(380)\n", 1)
    );
    let (out, _, code) = d.dif(&["test", ledger]);
    assert!(out.ends_with("test result: 6 passed, 0 failed\n"), "{out}");
    assert_eq!(code, 0);
}

#[test]
fn names_are_escaped_blank_output_lines_are_bare_and_build_cleans_up() {
    let d = Dir::new("polish");
    d.file(
        "p.dif",
        "test \"a\\nb \\\"q\\\"\" {
    print(\"x\\n\\ny\")
    assert(false)
}
",
    );
    let (out, _, _) = d.dif(&["test", "p.dif"]);
    assert!(out.contains("test \"a\\nb \\\"q\\\"\"\n"), "{out}");
    assert!(
        out.contains("    output:\n        x\n\n        y\n"),
        "{out}"
    );
    // a C compiler that always fails still leaves nothing behind
    d.file("m.dif", "void main() {\n}\n");
    let tmp = d.0.join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    for cc in ["true", "false"] {
        let r = dif_command::dif()
            .current_dir(&d.0)
            .env("TMPDIR", &tmp)
            .env("CC", cc)
            .args(["build", "m.dif"])
            .output()
            .unwrap();
        let _ = r;
        assert_eq!(std::fs::read_dir(&tmp).unwrap().count(), 0, "CC={cc}");
    }
}

#[test]
fn example_programs_pass_their_tests() {
    let d = Dir::new("examples-test");
    let counts = [
        ("wordcount", 4, "2 examples"),
        ("textparser", 5, "2 examples"),
        ("lager", 2, "1 example"),
    ];
    for (name, n, examples) in counts {
        let path = format!("{}/examples/{name}.dif", env!("CARGO_MANIFEST_DIR"));
        let (out, _, code) = d.dif(&["test", &path]);
        assert!(
            out.ends_with(&format!("test result: {n} passed, 0 failed ({examples})\n")),
            "{out}"
        );
        assert_eq!(code, 0);
    }
}

/// `assert_panic` (R18): lines are counted by the tests below.
const ASSERT_PANIC: &str = "int div(int a, int b) {
\treturn a / b
}

int deep(int n) {
\tif n == 0 {
\t\treturn div(1, n)
\t}
\treturn deep(n - 1) + 1
}

test \"contains\" {
\tint big = 9223372036854775807
\tassert_panic(\"integer overflow\", () {
\t\tprint(big + 1)
\t})
\tassert(big > 0)
\tassert_panic(\"overflow in +\", () {
\t\tprint(big + 1)
\t})
\tassert(big == 9223372036854775807)
}

test \"nested call\" {
\tassert_panic(\"division by zero\", () {
\t\tprint(deep(3))
\t})
}

test \"wrong panic\" {
\tassert_panic(\"zzz\", () {
\t\tprint(\"before\")
\t\tprint(deep(1))
\t})
\tprint(\"not reached\")
}

test \"no panic\" {
\tassert_panic(\"zzz\", () {
\t\tprint(\"fine\")
\t})
\tassert(true)
}

test \"assert inside\" {
\tassert_panic(\"zzz\", () {
\t\tassert(1 == 2)
\t})
}

test \"panic after\" {
\tassert_panic(\"division by zero\", () {
\t\tprint(deep(0))
\t})
\tprint(deep(0))
}
";

/// Line and byte offset of the first `needle` in `src`.
fn at(src: &str, needle: &str) -> (usize, usize) {
    let off = src.find(needle).unwrap();
    (src[..off].matches('\n').count() + 1, off)
}

#[test]
fn assert_panic_checks_the_message_and_the_test_goes_on() {
    let d = Dir::new("assert-panic");
    d.file("p.dif", ASSERT_PANIC);
    let (out, err, code) = d.dif(&["test", "p.dif", "--all"]);
    let want = "ok   p.dif:12 test \"contains\"
ok   p.dif:24 test \"nested call\"
FAIL p.dif:30 test \"wrong panic\"
    p.dif:31:2: expected a panic containing \"zzz\", got \"division by zero\"
    output:
        before
FAIL p.dif:38 test \"no panic\"
    p.dif:39:2: expected a panic containing \"zzz\", but the block finished
    output:
        fine
FAIL p.dif:45 test \"assert inside\"
    p.dif:46:2: expected a panic containing \"zzz\", got \"assertion failed: 1 == 2\"
FAIL p.dif:51 test \"panic after\"
    p.dif:2:11: panic: division by zero
test result: 2 passed, 4 failed
";
    assert_eq!((out.as_str(), err.as_str(), code), (want, "", 1));
}

#[test]
fn assert_panic_failures_in_json() {
    let d = Dir::new("assert-panic-json");
    d.file("p.dif", ASSERT_PANIC);
    let (json, _, _) = d.dif(&["test", "p.dif", "--json"]);
    let at = |needle: &str| at(ASSERT_PANIC, needle);
    // a wrong panic and a block without panic fail with kind `panics` at the call
    let (l, o) = at("assert_panic(\"zzz\", () {\n\t\tprint(\"before\")");
    let want = format!("\"failure\":{{\"kind\":\"panics\",\"line\":{l},\"column\":2,\"offset\":{o},\"message\":\"expected a panic containing \\\"zzz\\\", got \\\"division by zero\\\"\",\"values\":[],\"output\":\"before\\n\"}}");
    assert!(json.contains(&want), "{json}");
    let (l, o) = at("assert_panic(\"zzz\", () {\n\t\tprint(\"fine\")");
    let want = format!("\"failure\":{{\"kind\":\"panics\",\"line\":{l},\"column\":2,\"offset\":{o},\"message\":\"expected a panic containing \\\"zzz\\\", but the block finished\",\"values\":[],\"output\":\"fine\\n\"}}");
    assert!(json.contains(&want), "{json}");
    // a failed `assert` in the block is a panic too
    let (l, o) = at("assert_panic(\"zzz\", () {\n\t\tassert(1 == 2)");
    let want =
        format!("\"failure\":{{\"kind\":\"panics\",\"line\":{l},\"column\":2,\"offset\":{o},");
    assert!(json.contains(&want), "{json}");
    assert!(
        json.ends_with("\"passed\":2,\"failed\":4,\"examples\":0}\n"),
        "{json}"
    );
}

/// The test binary of `src`, built as the gate builds programs (`DIF_SAN=1`: with AddressSanitizer
/// and UBSan, leaks included); runs test `k` and returns (stdout, stderr, exit code).
fn run_test_binary(name: &str, src: &str) -> Vec<(String, String, i32)> {
    let (c, tests) = dif::compile_tests("main.dif", src.as_bytes()).unwrap();
    let dir = Dir::new(name);
    dir.file("t.c", &c);
    let san: &[&str] = if std::env::var_os("DIF_SAN").is_some() {
        &[
            "-fno-wrapv",
            "-fsanitize=address,undefined",
            "-fno-sanitize-recover=undefined",
            "-g",
        ]
    } else {
        &["-Werror"]
    };
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let out = Command::new(cc)
        .args(["-std=c11", "-O2", "-ffp-contract=off", "-Wall", "-Wextra"])
        .args(san)
        .arg("-o")
        .arg(dir.0.join("t"))
        .arg(dir.0.join("t.c"))
        .arg("-lm")
        .output()
        .expect("a C compiler (cc) is needed for these tests");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    (0..tests.len())
        .map(|k| {
            let r = Command::new(dir.0.join("t"))
                .arg(k.to_string())
                .output()
                .unwrap();
            let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
            (
                text(&r.stdout),
                text(&r.stderr),
                r.status.code().unwrap_or(-1),
            )
        })
        .collect()
}

#[test]
fn assert_panic_leaks_nothing_and_reports_through_the_binary() {
    let src = "int div(int a, int b) {
\treturn a / b
}

test \"heap values in the block\" {
\t[]int xs = [1, 2, 3]
\tstr s = \"abc\" + \"def\"
\tassert_panic(\"division by zero\", () {
\t\tstr t = s + \"x\"
\t\t[]int ys = [1, 2]
\t\tys.push(xs[1])
\t\tprint(t.len() + ys.len())
\t\tprint(div(xs[0], xs[0] - 1))
\t})
\tassert(xs.len() == 3)
\tassert_panic(\"division\", () {
\t\tprint(div(1, 0))
\t})
\tassert(s == \"abcdef\")
}

test \"wrong text\" {
\tassert_panic(\"zzz\", () {
\t\tprint(div(1, 0))
\t})
}

test \"no panic\" {
\t[]int xs = [1]
\tassert_panic(\"zzz\", () {
\t\tprint(xs.len())
\t})
}

test \"assert fails in the block\" {
\tassert_panic(\"zzz\", () {
\t\tint z = 1
\t\tassert(z == 2)
\t})
}

test \"panic after\" {
\tassert_panic(\"division\", () {
\t\tprint(div(1, 0))
\t})
\tprint(div(1, 0))
}
";
    let r = run_test_binary("assert-panic-bin", src);
    let (l1, o1) = at(src, "assert_panic(\"zzz\", () {\n\t\tprint(div(1, 0))");
    let (l2, o2) = at(src, "assert_panic(\"zzz\", () {\n\t\tprint(xs.len())");
    let (l3, o3) = at(src, "assert_panic(\"zzz\", () {\n\t\tint z");
    let want = [
        ("10\n".to_string(), String::new(), 0),
        (
            String::new(),
            format!("dif-test-fail\tpanics\t{l1}\t2\t{o1}\tzzz\tdivision by zero\n"),
            3,
        ),
        (
            "1\n".to_string(),
            format!("dif-test-fail\tpanics\t{l2}\t2\t{o2}\tzzz\n"),
            3,
        ),
        (
            String::new(),
            format!("dif-test-fail\tpanics\t{l3}\t2\t{o3}\tzzz\tassertion failed: z == 2\t    z\x1f1\\n\n"),
            3,
        ),
        (
            String::new(),
            "panic: division by zero (main.dif:2:11)\n".to_string(),
            2,
        ),
    ];
    assert_eq!(r, want);
}

#[test]
fn a_panic_line_on_stderr_is_no_panic_unless_the_block_panics() {
    let d = Dir::new("assert-panic-forged");
    // the block ends normally after it wrote a line that looks like a panic; and a block that
    // panics after such a line is judged by its own panic
    d.file(
        "f.dif",
        "use std.io

test \"fake panic line\" {
\tassert_panic(\"overflow\", () {
\t\tio.eprint(\"panic: overflow\")
\t})
}

test \"fake line, real panic\" {
\tassert_panic(\"overflow\", () {
\t\tio.eprint(\"panic: overflow\")
\t\tint zero = 0
\t\tprint(1 / zero)
\t})
}
",
    );
    let (out, err, code) = d.dif(&["test", "f.dif"]);
    let want = "FAIL f.dif:3 test \"fake panic line\"
    f.dif:4:2: expected a panic containing \"overflow\", but the block finished
FAIL f.dif:9 test \"fake line, real panic\"
    f.dif:10:2: expected a panic containing \"overflow\", got \"division by zero\"
test result: 0 passed, 2 failed
";
    assert_eq!((out.as_str(), err.as_str(), code), (want, "", 1));
}

/// Any other death by signal is a crash, also after a forged panic line: here a pipe whose
/// reader is gone (SIGPIPE) ends the block.
#[test]
fn assert_panic_takes_no_other_signal_for_a_panic() {
    let d = Dir::new("assert-panic-other-signal");
    d.file(
        "x.dif",
        "use std.io\n\ntest \"killed\" {\n\tassert_panic(\"overflow\", () {\n\t\tio.eprint(\"panic: overflow (main.dif:1:1)\")\n\t\t_ = io.write_file(\"pipe\", \"0123456789abcdef\".repeat(500000))\n\t})\n}\n",
    );
    let r = Command::new("sh")
        .current_dir(&d.0)
        .args([
            "-c",
            "mkfifo pipe; timeout 60 head -c 1 pipe >/dev/null 2>&1 & exec \"$0\" test x.dif",
        ])
        .arg(dif_command::PATH)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&r.stdout);
    assert!(out.contains("killed by signal"), "{out}");
    assert_eq!(r.status.code(), Some(1), "{out}");
}

/// A panic whose line does not start its own line on stderr is no pass, but the report does not
/// claim that the block finished.
#[test]
fn a_panic_after_a_partial_stderr_line_is_not_reported_as_finished() {
    let d = Dir::new("assert-panic-partial");
    d.file(
        "p.dif",
        "use std.io\n\ntest \"partial\" {\n\tassert_panic(\"division\", () {\n\t\t_ = io.write_file(\"/dev/stderr\", \"partial \")\n\t\tint zero = 0\n\t\tprint(1 / zero)\n\t})\n}\n",
    );
    let (out, _, code) = d.dif(&["test", "p.dif"]);
    assert!(out.contains("without a panic message"), "{out}");
    assert!(!out.contains("the block finished"), "{out}");
    assert_eq!(code, 1, "{out}");
}

#[test]
fn a_block_that_never_ends_times_out_and_leaves_no_process() {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    use std::time::{Duration, Instant};
    let d = Dir::new("assert-panic-spin");
    d.file(
        "s.dif",
        "test \"spins\" {
\tassert_panic(\"never\", () {
\t\twhile true {
\t\t}
\t})
}
",
    );
    // The block's process shares the pipes of the test: `dif test` waits for it forever if it
    // outlives the test. So the run has a deadline; at its end the whole process group goes.
    let mut child = dif_command::dif()
        .current_dir(&d.0)
        .args(["test", "s.dif"])
        .stdout(std::fs::File::create(d.0.join("out")).unwrap())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .unwrap();
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break Some(s);
        }
        if start.elapsed() > Duration::from_secs(30) {
            let group = child.id().to_string();
            let _ = Command::new("sh")
                .args(["-c", "kill -KILL -- -$0", &group])
                .status();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(
        status.is_some(),
        "`dif test` still ran after 30 s: a process of the block outlived the test"
    );
    let out = std::fs::read_to_string(d.0.join("out")).unwrap();
    let want =
        "FAIL s.dif:1 test \"spins\"\n    timed out after 10 s\ntest result: 0 passed, 1 failed\n";
    assert_eq!((out.as_str(), status.unwrap().code()), (want, Some(1)));
}

/// An `assert` whose condition gcc knows at compile time is still warning-free in the test C, at
/// every optimisation level (gcc is named: `$CC` is clang under nix and does not warn).
#[test]
fn assert_with_a_constant_condition_is_warning_free() {
    // the second test has its own function: after a first failing `assert` the rest is dead code
    let src = "test \"t\" {\n\tassert(false)\n\tassert(1 > 2)\n\tassert(!true)\n\tassert_panic(\"x\", () {\n\t\tassert(false)\n\t})\n}\ntest \"u\" {\n\tint n = 1\n\tassert(false && n == 2)\n}\n";
    let (c, _) = dif::compile_tests("main.dif", src.as_bytes()).unwrap();
    let dir = Dir::new("assert-constant");
    dir.file("t.c", &c);
    for opt in ["-O0", "-Og", "-O1", "-O2", "-O3", "-Os"] {
        let out = Command::new("gcc")
            // nix adds _FORTIFY_SOURCE, which warns (#warning) at -O0: not what is tested here
            .args(["-std=c11", opt, "-Wall", "-Wextra", "-Wno-cpp", "-Werror"])
            .arg("-o")
            .arg(dir.0.join("t"))
            .arg(dir.0.join("t.c"))
            .arg("-lm")
            .output()
            .expect("gcc is needed for this test");
        assert!(
            out.status.success(),
            "{opt}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// Only a panic of the block passes `assert_panic`: a block that writes the panic line and ends
/// with `os.exit(2)` is a failure, every real panic (also a stack overflow, also in a nested
/// block) still passes, `os.exit` with another code never passes.
#[test]
fn assert_panic_cannot_be_forged() {
    let d = Dir::new("assert-panic-exit2");
    d.file(
        "f.dif",
        "use std.io
use std.os

int deep(int n) {
\treturn deep(n + 1) + 1
}

test \"forged\" {
\tassert_panic(\"overflow\", () {
\t\tio.eprint(\"panic: overflow (main.dif:1:1)\")
\t\tos.exit(2)
\t})
}

test \"forged line, real panic\" {
\tassert_panic(\"division\", () {
\t\tio.eprint(\"panic: overflow (main.dif:1:1)\")
\t\tint zero = 0
\t\tprint(1 / zero)
\t})
}

test \"exit 3\" {
\tassert_panic(\"x\", () {
\t\tos.exit(3)
\t})
}

test \"exit 0\" {
\tassert_panic(\"x\", () {
\t\tos.exit(0)
\t})
}

test \"stack overflow\" {
\tassert_panic(\"stack overflow\", () {
\t\tprint(deep(0))
\t})
}

test \"nested\" {
\tassert_panic(\"division\", () {
\t\tint zero = 0
\t\tassert_panic(\"division\", () {
\t\t\tprint(1 / zero)
\t\t})
\t\tprint(1 / zero)
\t})
}

test \"out of memory\" {
\tassert_panic(\"out of memory\", () {
\t\t[]int z = [0, 0]
\t\t[][]int big = repeat(z, 4000000000000)
\t\tprint(big.len())
\t})
}
",
    );
    let (out, err, code) = d.dif(&["test", "f.dif", "--all"]);
    // the verdict of every test; how the runner words a failure is not the point here
    let verdicts: Vec<&str> = out.lines().filter(|l| !l.starts_with("    ")).collect();
    let want = [
        "FAIL f.dif:8 test \"forged\"",
        "ok   f.dif:15 test \"forged line, real panic\"",
        "FAIL f.dif:23 test \"exit 3\"",
        "FAIL f.dif:29 test \"exit 0\"",
        "ok   f.dif:35 test \"stack overflow\"",
        "ok   f.dif:41 test \"nested\"",
        "ok   f.dif:51 test \"out of memory\"",
        "test result: 4 passed, 3 failed",
    ];
    assert_eq!(
        (verdicts, err.as_str(), code),
        (want.to_vec(), "", 1),
        "{out}"
    );
}

/// A test run that inherits a blocked SIGUSR1 still sees the panic of a block.
#[cfg(target_os = "linux")] // `env --block-signal` is GNU
#[test]
fn assert_panic_works_with_a_blocked_sigusr1() {
    let d = Dir::new("assert-panic-blocked");
    d.file(
        "b.dif",
        "test \"panics\" {\n\tassert_panic(\"division\", () {\n\t\tint zero = 0\n\t\tprint(1 / zero)\n\t})\n}\n",
    );
    let r = Command::new("env")
        .current_dir(&d.0)
        .args(["--block-signal=USR1", dif_command::PATH, "test", "b.dif"])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&r.stdout);
    assert_eq!(
        (&*out, r.status.code()),
        ("test result: 1 passed, 0 failed\n", Some(0))
    );
}

/// A test run that inherits an ignored SIGUSR1 (`trap '' USR1`) still sees the panic of a block.
#[test]
fn assert_panic_works_with_an_ignored_sigusr1() {
    let d = Dir::new("assert-panic-ignored");
    d.file(
        "i.dif",
        "test \"panics\" {\n\tassert_panic(\"division\", () {\n\t\tint zero = 0\n\t\tprint(1 / zero)\n\t})\n}\n",
    );
    let r = Command::new("sh")
        .current_dir(&d.0)
        .args(["-c", "trap '' USR1; exec \"$0\" test i.dif"])
        .arg(dif_command::PATH)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&r.stdout);
    assert_eq!(
        (&*out, r.status.code()),
        ("test result: 1 passed, 0 failed\n", Some(0))
    );
}

#[test]
fn an_assert_with_a_chain_stops_at_the_first_false_comparison_and_shows_what_it_read() {
    let d = Dir::new("chain");
    d.file(
        "c.dif",
        "int seen(mut []int calls, int n) {
	calls.push(n)
	return n
}

test \"stops\" {
	[]int xs = [1, 2]
	int n = 3
	assert(n < 2 < xs[7])
}

test \"reads on\" {
	[]int xs = [1, 2]
	int n = 3
	assert(1 < 0 + n < xs[0] < xs[9])
}

test \"calls\" {
	[]int calls = []
	assert(!(3 < seen(mut calls, 2) < seen(mut calls, 1)))
	assert(calls == [2])
}
",
    );
    let (out, err, code) = d.dif(&["test", "c.dif"]);
    let want = "FAIL c.dif:6 test \"stops\"
    c.dif:9:2: assertion failed: n < 2 < xs[7]
        n = 3
FAIL c.dif:12 test \"reads on\"
    c.dif:15:2: assertion failed: 1 < 0 + n < xs[0] < xs[9]
        0 + n = 3
        xs[0] = 1
test result: 1 passed, 2 failed
";
    assert_eq!((out.as_str(), err.as_str(), code), (want, "", 1));
}

#[test]
fn a_failed_assert_in_a_test_shows_its_values_whole() {
    let d = Dir::new("assert-values");
    d.file(
        "s.dif",
        "void check(str name, []int xs) {
    assert((name == \" = \" && xs.len() == 0) || xs == [7])
}

test \"in a program function\" {
    check(\" = \", [1, 2])
}

test \"whole\" {
    str long = \"é\".repeat(300)
    assert(long == \"\")
}

test \"the message is only the first line\" {
    assert_panic(\"assertion failed: xs == [7]\", () {
        []int xs = [4]
        assert(xs == [7])
    })
    assert_panic(\"xs = \", () {
        []int xs = [4]
        assert(xs == [7])
    })
}
",
    );
    let (out, err, code) = d.dif(&["test", "s.dif"]);
    let long = "é".repeat(300);
    let want = format!(
        "FAIL s.dif:5 test \"in a program function\"
    s.dif:2:5: assertion failed: (name == \" = \" && xs.len() == 0) || xs == [7]
        name = \" = \"
        xs.len() = 2
        xs = [1, 2]
        [7] = [7]
FAIL s.dif:9 test \"whole\"
    s.dif:11:5: assertion failed: long == \"\"
        long = \"{long}\"
FAIL s.dif:14 test \"the message is only the first line\"
    s.dif:19:5: expected a panic containing \"xs = \", got \"assertion failed: xs == [7]\"
        xs = [4]
        [7] = [7]
test result: 0 passed, 3 failed
"
    );
    assert_eq!((out.as_str(), err.as_str(), code), (want.as_str(), "", 1));
    let (json, _, _) = d.dif(&["test", "s.dif", "in a", "--json"]);
    let want = r#""kind":"assert","line":2,"column":5,"offset":37,"message":"assertion failed: (name == \" = \" && xs.len() == 0) || xs == [7]","values":[{"expr":"name","value":"\" = \""},{"expr":"xs.len()","value":"2"},{"expr":"xs","value":"[1, 2]"},{"expr":"[7]","value":"[7]"}]"#;
    assert!(json.contains(want), "{json}");
}

/// A condition longer than any buffer of the runtime, behind a helper that two tests share.
#[test]
fn an_assert_in_a_helper_fails_only_the_test_that_called_it() {
    let d = Dir::new("assert-helper");
    let long = "n != 1000000 && ".repeat(50);
    let src = format!("void check(int n): assert({long}n > 0)\n\ntest \"good\" {{\n\tcheck(1)\n}}\n\ntest \"bad\" {{\n\tcheck(-1)\n}}\n");
    d.file("h.dif", &src);
    let (out, err, code) = d.dif(&["test", "h.dif", "--all"]);
    let want = format!(
        "ok   h.dif:3 test \"good\"
FAIL h.dif:7 test \"bad\"
    h.dif:1:20: assertion failed: {long}n > 0
        n = -1
test result: 1 passed, 1 failed
"
    );
    assert_eq!((out.as_str(), err.as_str(), code), (want.as_str(), "", 1));
}

/// A text form has no raw control character, so a separator in the source text does no harm.
#[test]
fn an_operand_with_the_separator_in_its_text_is_split_from_its_value() {
    let d = Dir::new("assert-separator");
    d.file(
        "s.dif",
        "str id(str s) {
    return s
}

test \"x\" {
    assert(id(\"a = b\") == \"\")
}
",
    );
    let (json, _, _) = d.dif(&["test", "s.dif", "--json"]);
    let want = r#""values":[{"expr":"id(\"a = b\")","value":"\"a = b\""}]"#;
    assert!(json.contains(want), "{json}");
}

#[test]
fn an_assert_shows_the_character_of_a_str_operand() {
    let d = Dir::new("str-index-value");
    d.file(
        "c.dif",
        "test \"value\" {\n    str s = \"häß\"\n    assert(s[1] == 'b')\n}\n",
    );
    let (out, _, code) = d.dif(&["test", "c.dif"]);
    assert!(out.contains("s[1] = 'ä'"), "{out}");
    assert_eq!(code, 1);
}
