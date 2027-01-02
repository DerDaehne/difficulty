//! `defer` (R23) where a program ends early: aborts, `os.exit`, `dif test`; its messages with
//! programs that follow their hints; many rounds of a loop; modules. The ways out of a block and
//! the counted values are in tests/ok/defer*.dif. Changes that a deferred call makes: which are
//! lost (R6), and elements that are gone or the same when it runs.

use std::path::PathBuf;
use std::process::Command;

mod dif_command;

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
    fn output(&self, mut command: Command, args: &[&str]) -> (String, String, Option<i32>) {
        let r = command.current_dir(&self.0).args(args).output().unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        (text(&r.stdout), text(&r.stderr), r.status.code())
    }

    fn dif(&self, args: &[&str]) -> (String, String, Option<i32>) {
        self.output(dif_command::dif(), args)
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

int|str fail() { return err(\"no\") }

void|str main() {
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
    let src = "int|str fail() { return err(\"no\") }

test \"passes\" {
	defer assert(1 + 1 == 2)
	void() f = () { defer print(\"in the literal\") }
	f()
	defer print(\"passes ends\")
	print(\"body\")
}

test \"assert fails\" {
	defer print(\"never shown\")
	assert(1 + 1 == 3)
}

test \"try fails\" {
	defer print(\"never shown\")
	int n = try fail()
	print(n)
}

test \"deferred assert fails\" {
	int n = 1
	defer assert(n == 2)
	n = 2
	print(n)
}

test \"abort in a block\" {
	defer print(\"after the block\")
	assert_panic(\"index\", () {
		defer print(\"never shown\")
		[]int xs = []
		print(xs[0])
	})
}

test \"shows it all\" {
	defer assert(false)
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
        "main.dif:13:2: assertion failed: 1 + 1 == 3",
        "main.dif:18:10: try failed: no",
        "main.dif:24:8: assertion failed: n == 2",
        "main.dif:39:8: assertion failed: false\n    output:\n        deferred output",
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
    let limited = dir.output(
        Command::new("sh"),
        &["-c", "ulimit -v 40000 && exec ./main"],
    );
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
	int n = log.with_log(\"b\", log.Log l {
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
const HEAD: &str = "int|str f(int n) { return err(\"no {n}\") }

void|str nothing() { return err(\"no\") }

void p(int n) { print(n) }

void bye() { print(\"bye\") }

void add(mut []int xs) { xs.push(1) }

int|str close(mut []int xs) {
	xs.push(1)
	return 1
}

int|str run(mut []int xs) {
	[]int own = [1]
	print(own)
";

fn body(text: &str) -> String {
    format!("{HEAD}\t{text}\n\txs.push(0)\n\treturn xs.len()\n}}\n")
}

/// Each wrong body gives exactly this message, id and hint, and the body that follows the hint
/// compiles.
#[test]
fn every_message_names_the_code_and_its_hint_gives_a_program_that_compiles() {
    let function = "put the statements in a function and defer its call";
    let lost = "`own` is changed but never read afterwards";
    let after = |call: &str| {
        format!("`{call}` runs when the block ends, and nothing reads `own` after that: call it without defer before `own` is read, or read `own` after the block")
    };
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
        ("defer own.push(2)", "R6.dead_change", 8, lost.to_string(), after("own.push(2)"), "own.push(2)\n\txs.push(own.len())"),
        ("defer add(mut own)", "R6.dead_change", 12, lost.to_string(), after("add(mut own)"), "if own.is_empty() {\n\t\tdefer add(mut own)\n\t}\n\txs.push(own.len())"),
        ("defer _ = own.pop()", "R6.dead_change", 12, lost.to_string(), after("own.pop()"), "_ = own.pop()\n\txs.push(own.len())"),
        ("defer _ = close(mut own)", "R6.dead_change", 18, lost.to_string(), after("close(mut own)"), "_ = close(mut own)\n\txs.push(own.len())"),
        ("defer xs.pop()", "R13.unused_result", 8, "result of `xs.pop()` is never used".to_string(), "discard it explicitly with `defer _ = xs.pop()`".to_string(), "defer _ = xs.pop()"),
        ("defer try close(mut xs)", "R23.try", 8, format!("defer cannot use `try`: `close(mut xs)` {too_late}"), "defer _ = close(mut xs)".to_string(), "defer _ = close(mut xs)"),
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
	[]T own = [x]
	defer own.push(x)
	xs = own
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
    assert_eq!(ids, ["R6.dead_change"]);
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

/// The lines of the changes that are reported as lost in the body of a function with the `mut`
/// parameter `log`.
fn lost_in(text: &str) -> Vec<u32> {
    let head = "void add(mut []int xs, int n) { xs.push(n) }

void bump(mut int n) { n += 1 }

int|str half(int n) {
	if n % 2 == 1 { return err(\"odd\") }
	return n / 2
}

[]int|str halves(int n) { return [try half(n)] }

int|str run(mut []int log, bool b) {
";
    let diags = dif::check_source(&format!("{head}{text}\n\tlog.push(0)\n\treturn 0\n}}\n"));
    let first = head.lines().count() as u32;
    let lost = |d: &dif::diag::Diag| {
        assert!(d.code() == "R6", "{text}: {d:#?}");
        d.pos.line - first
    };
    diags.iter().map(lost).collect()
}

#[test]
fn a_deferred_change_counts_as_read_if_one_way_out_reads_it() {
    #[rustfmt::skip]
    let read = [
        "\tdefer log.push(1)",
        "\t[]int xs = []\n\tif b {\n\t\tdefer xs.push(1)\n\t}\n\tprint(xs)",
        "\t[]int xs = []\n\tif b {\n\t\tdefer xs.push(1)\n\t\tif log.is_empty() { return 1 }\n\t}\n\tprint(xs)",
        "\tint n = 0\n\tfor int i in range(3) {\n\t\tdefer bump(mut n)\n\t\tif i == 1 { break }\n\t\tif i == 2 { return 1 }\n\t\tcontinue\n\t}\n\tprint(n)",
        "\tint n = 0\n\twhile n < 3 {\n\t\tdefer bump(mut n)\n\t\tlog.push(1)\n\t}",
        "\tint n = 0\n\twhile true {\n\t\tdefer bump(mut n)\n\t\tbreak\n\t}\n\tprint(n)",
        "\tint n = 1\n\tint m = if b {\n\t\tdefer bump(mut n)\n\t\tn\n\t} else {\n\t\t2\n\t}\n\tprint(n + m)",
        "\tint n = 1\n\tswitch log.len() {\n\tcase 0:\n\t\tdefer bump(mut n)\n\t\tprint(1)\n\tdefault:\n\t\tprint(2)\n\t}\n\tprint(n)",
        // the change before the line is read by the call at the end
        "\t[]int xs = []\n\tif b {\n\t\tdefer xs.push(1)\n\t\txs.push(2)\n\t}\n\tprint(xs)",
        // the index is read at the line
        "\tint k = 0\n\tk = log.len() - 1\n\tdefer bump(mut log[k])",
        // each step of `for … in try` can leave the function
        "\tfor int x in try [half(2), half(3)] {\n\t\tlog = [x]\n\t}\n\tlog = []",
    ];
    for text in read {
        assert_eq!(lost_in(text), [], "{text}");
    }
}

#[test]
fn a_deferred_change_that_no_way_out_reads_is_lost_at_its_line() {
    #[rustfmt::skip]
    let lost = [
        // the last of them to run, and only that one
        ("\t[]int xs = []\n\tdefer add(mut xs, 1)\n\tdefer add(mut xs, 2)", 2),
        ("\tint n = 0\n\tif b {\n\t\tdefer bump(mut n)\n\t\treturn n\n\t}\n\tprint(n)", 3),
        ("\tint n = 0\n\tif b {\n\t\tdefer bump(mut n)\n\t\tprint(n)\n\t}\n\tn = 2\n\tprint(n)", 3),
        ("\tfor int i in range(3) {\n\t\tdefer bump(mut i)\n\t\tprint(i)\n\t}", 2),
        // the value is replaced before the call reads it
        ("\tint n = 0\n\tif b {\n\t\tn = 1\n\t\tdefer bump(mut n)\n\t\tn = 2\n\t}\n\tprint(n)", 3),
        // a way out before the line does not run the call
        ("\tint n = 0\n\tif b {\n\t\tn = 1\n\t\tif log.is_empty() { return 1 }\n\t\tn = 2\n\t\tdefer bump(mut n)\n\t}\n\tprint(n)", 3),
        // `break` runs the calls of the loop, not those around it
        ("\tdefer log.push(1)\n\tfor int i in range(3) {\n\t\tlog = [i]\n\t\tbreak\n\t}\n\tlog = []", 3),
        // `try` unpacks the list once, so no step can leave the function
        ("\tfor int x in try halves(4) {\n\t\tlog = [x]\n\t}\n\tlog = []", 2),
        // `return` in a literal runs the calls of the literal
        ("\tdefer log.push(1)\n\tlog = [1]\n\tint() f = () { return 1 }\n\tlog = []\n\tprint(f())", 2),
        // the value of a branch is settled before
        ("\tint m = if b {\n\t\tint n = 1\n\t\tdefer bump(mut n)\n\t\tn\n\t} else {\n\t\t2\n\t}\n\tprint(m)", 3),
        ("\tvoid() f = () {\n\t\t[]int xs = []\n\t\tdefer xs.push(1)\n\t\tprint(xs)\n\t}\n\tf()\n\tlog.push(1)", 3),
    ];
    for (text, line) in lost {
        assert_eq!(lost_in(text), [line], "{text}");
    }
}

#[test]
fn a_test_reports_a_lost_deferred_change() {
    let src = "test \"t\" {\n\t[]int xs = []\n\tdefer xs.push(1)\n\tassert(xs.is_empty())\n}\n";
    let found: Vec<_> = (dif::check_source(src).iter())
        .map(|d| (d.id, d.pos.line, d.pos.col))
        .collect();
    assert_eq!(found, [("R6.dead_change", 3, 8)]);
}

/// The element is looked up when the call runs, with the index of the `defer` line.
#[test]
fn an_element_that_is_gone_at_the_end_aborts_at_the_defer_line() {
    let src = "void add(mut []int xs, int n) { xs.push(n) }

void run(mut [][]int grid) {
	int last = grid.len() - 1
	defer print(\"never shown\")
	defer add(mut grid[last], 7)
	last = 0
	_ = grid.pop()
	print(\"{last} {grid}\")
}

void main() {
	[][]int grid = [[1], [2], [3]]
	run(mut grid)
	print(grid)
}
";
    let (out, err, code) = run("gone", src);
    assert_eq!((out.as_str(), code), ("0 [[1], [2]]\n", Some(2)));
    let want = "panic: index 2 out of bounds for length 2 (main.dif:6:20)";
    assert!(err.starts_with(want), "{err}");
}

#[test]
fn an_element_that_comes_after_the_defer_line_is_found() {
    let src = "void main() {
	[][]int grid = []
	if grid.is_empty() {
		defer grid[1].push(7)
		grid = [[1], [2]]
	}
	print(grid)
}
";
    let want = ("[[1], [2, 7]]\n".to_string(), String::new(), Some(0));
    assert_eq!(run("later", src), want);
}

#[test]
fn overlapping_elements_abort_when_the_call_runs() {
    let src = "void both(mut int a, mut int b) {
	a += b
	b += a
}

void run(mut []int xs, int i, int j) {
	int k = j
	defer both(mut xs[i], mut xs[k])
	k = i
	print(\"{xs} {k}\")
}

void main() {
	[]int xs = [1, 2]
	run(mut xs, 0, 1)
	run(mut xs, 1, 1)
	print(xs)
}
";
    let (out, err, code) = run("overlap", src);
    assert_eq!((out.as_str(), code), ("[1, 2] 0\n[3, 5] 1\n", Some(2)));
    assert_eq!(
        err,
        "panic: overlapping mut arguments: index 1 (main.dif:8:8)\n"
    );
}

#[test]
fn a_defer_at_the_end_of_a_branch_is_no_value() {
    let text = "p(if xs.is_empty() {\n\t\tdefer p(1)\n\t} else {\n\t\t2\n\t})";
    assert_eq!(ids_of(text), ["R15.branch_no_value"]);
}
