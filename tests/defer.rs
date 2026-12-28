//! `defer` (R23) where a program ends early: aborts, `os.exit`, `dif test`; its messages with
//! programs that follow their hints; many rounds of a loop; modules. The ways out of a block and
//! the counted values are in tests/ok/defer*.dif.

use std::path::PathBuf;
use std::process::Command;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("dif-defer-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    fn file(&self, path: &str, text: &str) -> &Dir {
        std::fs::write(self.0.join(path), text).unwrap();
        self
    }

    /// Runs `command` in the directory: (stdout, stderr, exit code).
    fn output(&self, command: &str, args: &[&str]) -> (String, String, Option<i32>) {
        let r = Command::new(command)
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        (text(&r.stdout), text(&r.stderr), r.status.code())
    }

    fn dif(&self, args: &[&str]) -> (String, String, Option<i32>) {
        self.output(env!("CARGO_BIN_EXE_dif"), args)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(name: &str, src: &str) -> (String, String, Option<i32>) {
    Dir::new(name)
        .file("main.dif", src)
        .dif(&["run", "main.dif"])
}

#[test]
fn an_abort_runs_no_defer() {
    let src = "void f([]int xs) {
	defer print(\"f ends\")
	print(xs[3])
}

void main() {
	defer print(\"main ends\")
	print(\"start\")
	f([1])
}
";
    let (out, err, code) = run("abort", src);
    assert_eq!((out.as_str(), code), ("start\n", Some(2)));
    assert!(
        err.starts_with("panic: index 3 out of bounds for length 1 (main.dif:3:10)"),
        "{err}"
    );
}

#[test]
fn os_exit_runs_no_defer() {
    let src = "use std.os

void f() {
	defer print(\"f ends\")
	os.exit(7)
}

void main() {
	defer print(\"main ends\")
	print(\"start\")
	f()
}
";
    assert_eq!(
        run("exit", src),
        ("start\n".to_string(), String::new(), Some(7))
    );
}

#[test]
fn the_error_of_main_is_printed_after_its_defers() {
    let src = "use std.io

int!str fail() { return err(\"no\") }

void!str main() {
	defer io.eprint(\"last\")
	defer print(\"main ends\")
	print(try fail())
}
";
    assert_eq!(
        run("main-error", src),
        (
            "main ends\n".to_string(),
            "last\nerror: no\n".to_string(),
            Some(1)
        )
    );
}

#[test]
fn an_abort_in_a_deferred_call_names_its_place_and_skips_the_others() {
    let src = "void main() {
	defer print(\"first\")
	int zero = 0
	defer assert(zero == 1)
	defer print(\"last\")
}
";
    let (out, err, code) = run("abort-in-call", src);
    assert_eq!((out.as_str(), code), ("last\n", Some(2)));
    assert_eq!(err, "panic: assertion failed: zero == 1 (main.dif:4:8)\n");

    let src = "void main() {
	defer print(\"first\")
	int big = 300
	defer _ = u8(big)
}
";
    let (out, err, code) = run("abort-in-conversion", src);
    assert_eq!((out.as_str(), code), ("", Some(2)));
    assert!(err.contains("(main.dif:4:12)"), "{err}");
}

#[test]
fn a_test_runs_its_defers_unless_it_fails() {
    let src = "int!str fail() { return err(\"no\") }

test \"passes\" {
	defer expect(1 + 1 == 2)
	void() f = void() { defer print(\"in the literal\") }
	f()
	defer print(\"passes ends\")
	print(\"body\")
}

test \"expect fails\" {
	defer print(\"never shown\")
	expect(1 + 1 == 3)
}

test \"try fails\" {
	defer print(\"never shown\")
	int n = try fail()
	print(n)
}

test \"deferred expect fails\" {
	int n = 1
	defer expect(n == 2)
	n = 2
	print(n)
}

test \"abort in a block\" {
	defer print(\"after the block\")
	expect_panic(\"index\", void() {
		defer print(\"never shown\")
		[]int xs = []
		print(xs[0])
	})
}

test \"shows it all\" {
	defer expect(false)
	defer print(\"deferred output\")
}
";
    let dir = Dir::new("tests");
    let (out, _, code) = dir
        .file("main.dif", src)
        .dif(&["test", "main.dif", "--all"]);
    assert_eq!(code, Some(1), "{out}");
    assert!(!out.contains("never shown"), "{out}");
    assert!(out.contains("ok   main.dif:3 test \"passes\""), "{out}");
    assert!(
        out.contains("ok   main.dif:29 test \"abort in a block\""),
        "{out}"
    );
    for want in [
        "main.dif:13:2: expect failed: 1 + 1 == 3",
        "main.dif:18:10: try failed: no",
        "main.dif:24:8: expect failed: n == 2",
        "main.dif:39:8: expect failed: false\n    output:\n        deferred output",
        "2 passed, 4 failed",
    ] {
        assert!(out.contains(want), "{want}\n---\n{out}");
    }
}

#[test]
fn many_rounds_of_a_loop_keep_the_memory_flat() {
    let src = "int none_left(str s, []str xs) { return s.len() + xs.len() }

void main() {
	int n = 0
	for int i in range(1000000) {
		str s = \"round {i} with a text that is long enough to need memory\"
		defer _ = none_left(\"{s}!\", [s, s])
		defer _ = s.upper().contains(\"{i}\")
		if i % 2 == 0 { continue }
		n += 1
	}
	print(n)
}
";
    let dir = Dir::new("rounds");
    dir.file("main.dif", src);
    let built = dir.dif(&["build", "main.dif", "-o", "main"]);
    assert_eq!(built.2, Some(0), "{}", built.1);
    // one text kept per round would be more than 60 MB
    let limited = dir.output("sh", &["-c", "ulimit -v 40000 && exec ./main"]);
    assert_eq!(limited, ("500000\n".to_string(), String::new(), Some(0)));
}

#[test]
fn a_module_defers_its_own_functions() {
    let dir = Dir::new("module");
    dir.file(
        "log.dif",
        "void close(str name) { print(\"close {name}\") }

pub struct Log {
	str name
}

pub Log open(str name) {
	defer close(\"nothing yet\")
	return Log{name: name}
}

void Log.end() { close(self.name) }

pub int with_log(str name, int(Log) f) {
	Log l = open(name)
	defer l.end()
	return f(l)
}
",
    );
    dir.file(
        "main.dif",
        "use log

void main() {
	defer log.open(\"a\").end()
	int n = log.with_log(\"b\", int(log.Log l) {
		defer l.end()
		return 3
	})
	print(n)
}
",
    );
    let want = "close nothing yet\nclose nothing yet\nclose b\nclose b\n3\nclose a\n";
    assert_eq!(
        dir.dif(&["run", "main.dif"]),
        (want.to_string(), String::new(), Some(0))
    );
}

/// The declarations the bodies below use.
const HEAD: &str = "int!str f(int n) { return err(\"no {n}\") }

void!str nothing() { return err(\"no\") }

void p(int n) { print(n) }

void bye() { print(\"bye\") }

void add(mut []int xs) { xs.push(1) }

int!str close(mut []int xs) {
	xs.push(1)
	return 1
}

int!str run(mut []int xs) {
";

fn body(text: &str) -> String {
    format!("{HEAD}\t{text}\n\txs.push(0)\n\treturn xs.len()\n}}\n")
}

/// Each wrong body gives exactly this message, id and hint, and the body that follows the hint
/// compiles.
#[test]
fn every_message_names_the_code_and_its_hint_gives_a_program_that_compiles() {
    let function = "put the statements in a function and defer its call";
    let without = "without defer, write it before each way out of the block";
    let too_late = "runs when the block ends and cannot leave the function there";
    #[rustfmt::skip]
    let cases = [
        ("defer try f(1)", "R23.try", 8, format!("defer cannot use `try`: `f(1)` {too_late}"), "defer _ = f(1)".to_string(), "defer _ = f(1)"),
        ("defer _ = (try f(1))", "R23.try", 13, format!("defer cannot use `try`: `f(1)` {too_late}"), "defer _ = f(1)".to_string(), "defer _ = f(1)"),
        ("defer try nothing()", "R23.try", 8, format!("defer cannot use `try`: `nothing()` {too_late}"), "defer _ = nothing()".to_string(), "defer _ = nothing()"),
        ("defer try p(1)", "R23.try", 8, format!("defer cannot use `try`: `p(1)` {too_late}"), "defer p(1)".to_string(), "defer p(1)"),
        ("defer f(1)", "R13.unused_result", 8, "result of `f(1)` is never used".to_string(), "discard it explicitly with `defer _ = f(1)`".to_string(), "defer _ = f(1)"),
        ("defer xs.len()", "R13.unused_result", 8, "result of `xs.len()` is never used".to_string(), "discard it explicitly with `defer _ = xs.len()`".to_string(), "defer _ = xs.len()"),
        ("defer _ = p(1)", "R8.discard_void", 12, "`p(1)` has no result to discard".to_string(), "call it without `_ =`".to_string(), "defer p(1)"),
        ("defer { print(\"bye\") }", "R23.not_a_call", 8, "defer takes a call, not a block".to_string(), function.to_string(), "defer bye()"),
        ("defer void() { print(\"bye\") }()", "R23.not_a_call", 8, "defer takes a call, not the call of a function literal".to_string(), function.to_string(), "defer bye()"),
        ("defer void() { print(\"bye\") }", "R23.not_a_call", 8, "defer takes a call, not a function literal".to_string(), function.to_string(), "defer bye()"),
        ("defer if true { print(\"bye\") }", "R23.not_a_call", 8, "defer takes a call, not `if`".to_string(), function.to_string(), "defer bye()"),
        ("defer xs[0] = 1", "R23.not_a_call", 8, "defer takes a call, not `xs[0] = 1`".to_string(), function.to_string(), "defer bye()"),
        ("defer int y = 1", "R23.not_a_call", 8, "defer takes a call, not `int y = 1`".to_string(), function.to_string(), "defer bye()"),
        ("defer return 1", "R23.not_a_call", 8, "defer takes a call, not `return`".to_string(), function.to_string(), "defer bye()"),
        ("defer xs = [\n\t\t1,\n\t]", "R23.not_a_call", 8, "defer takes a call, not `xs = [ 1, ]`".to_string(), function.to_string(), "defer bye()"),
        ("defer _ = xs[0]", "R23.not_a_call", 8, "defer takes a call, not `_ = xs[0]`".to_string(), function.to_string(), "defer bye()"),
        ("defer bye", "R23.not_a_call", 8, "defer takes a call, not `bye`".to_string(), "to call it, write defer bye(…)".to_string(), "defer bye()"),
        ("defer", "R23.not_a_call", 2, "defer takes a call, and none follows".to_string(), "write the call on the same line: defer f(…)".to_string(), "defer bye()"),
        ("defer add(mut xs)", "R23.changes", 8, "defer cannot change a variable yet: `add(mut xs)` changes `xs`".to_string(), format!("{without}: add(mut xs)"), "add(mut xs)"),
        ("defer xs.push(1)", "R23.changes", 8, "defer cannot change a variable yet: `xs.push(1)` changes `xs`".to_string(), format!("{without}: xs.push(1)"), "xs.push(1)"),
        ("defer xs.pop()", "R23.changes", 8, "defer cannot change a variable yet: `xs.pop()` changes `xs`".to_string(), format!("{without}: _ = xs.pop()"), "_ = xs.pop()"),
        ("defer _ = close(mut xs)", "R23.changes", 12, "defer cannot change a variable yet: `close(mut xs)` changes `xs`".to_string(), format!("{without}: _ = close(mut xs)"), "_ = close(mut xs)"),
        ("defer try close(mut xs)", "R23.changes", 12, "defer cannot change a variable yet: `close(mut xs)` changes `xs`".to_string(), format!("{without}: try close(mut xs)"), "_ = try close(mut xs)"),
    ];
    let line = HEAD.lines().count() as u32 + 1;
    for (wrong, id, col, msg, hint, right) in cases {
        let diags = dif::check_source(&body(wrong));
        let [d] = diags.as_slice() else {
            panic!("{wrong}: {diags:#?}")
        };
        let got = (d.id, d.pos.line, d.pos.col, &d.msg, d.hint.as_ref());
        assert_eq!(got, (id, line, col, &msg, Some(&hint)), "{wrong}");
        assert!(d.fix.is_none(), "{wrong}");
        let followed = dif::check_source(&body(right));
        assert!(followed.is_empty(), "{right}: {followed:#?}");
    }
}

#[test]
fn a_wrong_defer_in_a_generic_function_is_reported_once() {
    let src = "void f[T](mut []T xs, T x) {
	defer xs.push(x)
	print(xs)
}

void main() {
	[]int a = []
	f(mut a, 1)
	[]str b = []
	f(mut b, \"x\")
	print(\"{a} {b}\")
}
";
    let ids: Vec<&str> = dif::check_source(src).iter().map(|d| d.id).collect();
    assert_eq!(ids, ["R23.changes"]);
}

fn ids_of(text: &str) -> Vec<&'static str> {
    dif::check_source(&body(text))
        .iter()
        .map(|d| d.id)
        .collect()
}

#[test]
fn a_second_defer_on_the_line_needs_a_line_of_its_own() {
    assert_eq!(ids_of("defer p(1) defer p(2)"), ["R3.two_statements"]);
}

#[test]
fn a_deferred_change_that_nothing_reads_is_not_reported_as_lost_too() {
    let text = "[]int own = [1]\n\tprint(own)\n\tdefer own.push(2)";
    assert_eq!(ids_of(text), ["R23.changes"]);
}

#[test]
fn a_defer_at_the_end_of_a_branch_is_no_value() {
    let text = "p(if xs.is_empty() {\n\t\tdefer p(1)\n\t} else {\n\t\t2\n\t})";
    assert_eq!(ids_of(text), ["R15.branch_no_value"]);
}
