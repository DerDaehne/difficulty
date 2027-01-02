//! `std.process` (spec §4.6e): programs as a built program starts them, the example, and the
//! messages about the module. What the system rarely answers is in `tests/rt/process.c`.
//!
//! No test signals a process it did not start itself. A grandchild that outlives its parent reads
//! from a named pipe of the test and ends when the test lets go of it, also when the test fails.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::thread::sleep;
use std::time::{Duration, Instant};

mod dif_command;

/// `p run <args…>` is `process.run`; `p for <ms> <args…>` has a limit and no input, `p run-for` the same with `process.run`; `p input
/// <args…>` passes its own input on and prints the sizes, `p same <args…>` whether both outputs are
/// the input; `p status <file>` compares its own signals before and after a call.
const PROGRAM: &str = r#"use std.io
use std.os
use std.process
use std.time

str|io.IoErr own_signals() {
	[]str lines = try io.read_lines("/proc/self/status")
	return lines.filter(str line: line.starts_with("SigIgn") || line.starts_with("SigCgt")).join(" ")
}

str|io.IoErr own_input() {
	str text = ""
	for str line in try io.lines(): text += line + "\n"
	return text
}

void|io.IoErr main() {
	[]str args = os.args().slice(1)
	switch os.args()[0] {
	case "run":
		print("before")
		print(process.run(args))
	case "for":
		int limit = (args[0].parse_int() ?? 0) * 1ms
		print(process.output(args.slice(1), limit: limit))
	case "run-for": print(process.run(args.slice(1), limit: (args[0].parse_int() ?? 0) * 1ms))
	case "run-input": print(process.run(args, input: try own_input()))
	case "input":
		switch process.output(args, input: try own_input()) {
		case ok output: print("{output.stdout.len()} {output.stderr.len()}")
		case err e: print(e)
		}
	case "same":
		str input = try own_input()
		process.Output both = process.Output{stdout: input, stderr: input}
		print((process.output(args, input: input) ?? process.Output{stdout: "", stderr: ""}) == both)
	case "file":
		process.Output|process.Err result = process.output(args.slice(1), input: "in")
		try io.write_file(args[0], "{result}")
	case "nul": print(process.run(["printf", "a\0b"]))
	case "none": print(process.run([]))
	case "signals":
		str before = try own_signals()
		print(process.output(["true"], input: "x"))
		print(before == try own_signals())
	default: print(process.run(["cat"]))
	}
}
"#;

/// With `DIF_SAN=1` under AddressSanitizer and UBSan, a leak included.
fn built() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("process-module-program");
        fs::create_dir_all(&dir).unwrap();
        let c = dif::compile("main.dif", PROGRAM.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}"));
        fs::write(dir.join("p.c"), c).unwrap();
        let san: &[&str] = match std::env::var_os("DIF_SAN") {
            Some(_) => &[
                "-fno-wrapv",
                "-fsanitize=address,undefined",
                "-fno-sanitize-recover=undefined",
            ],
            None => &["-Werror"],
        };
        let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
        let mut cc = Command::new(cc);
        cc.args(["-std=c11", "-O2", "-Wall", "-Wextra"]).args(san);
        let out = cc.args(["-o", "p", "p.c", "-lm"]).current_dir(&dir);
        let out = out.output().unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        dir.join("p")
    })
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Ends a call that hangs: what the program started ends with it.
fn limited(program: &Path) -> Command {
    let mut command = Command::new("timeout");
    command.args(["-s", "KILL", "60"]).arg(program);
    command
}

type Ended = (String, String, Option<i32>);

fn ended(command: &mut Command, input: &[u8]) -> Ended {
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = command.stderr(Stdio::piped()).spawn().unwrap();
    let _ = child.stdin.take().unwrap().write_all(input);
    let out = child.wait_with_output().unwrap();
    (text(&out.stdout), text(&out.stderr), out.status.code())
}

fn run_in(dir: &Path, args: &[&str]) -> Ended {
    ended(limited(built()).args(args).current_dir(dir), b"own input\n")
}

fn run(args: &[&str]) -> Ended {
    run_in(Path::new("/"), args)
}

fn printed(text: &str) -> Ended {
    (format!("{text}\n"), String::new(), Some(0))
}

#[test]
fn run_gives_the_output_or_an_error_of_its_own_for_every_end() {
    for (args, want) in [
        (&["echo", "hi"][..], r#"ok("hi\n")"#),
        (
            &["sh", "-c", "echo out; echo why >&2; exit 3"],
            r#"err(Err.Failed("sh", 3, Output{stdout: "out\n", stderr: "why\n"}))"#,
        ),
        (
            &["sh", "-c", "exit 127"],
            r#"err(Err.Failed("sh", 127, Output{stdout: "", stderr: ""}))"#,
        ),
        (
            &["sh", "-c", "echo out; kill -TERM $$"],
            r#"err(Err.Killed("sh", 15, Output{stdout: "out\n", stderr: ""}))"#,
        ),
        (
            &["no-such-program"],
            r#"err(Err.NotFound("no-such-program"))"#,
        ),
        (
            &["/no/such/program"],
            r#"err(Err.NotFound("/no/such/program"))"#,
        ),
        (&[""], r#"err(Err.NotFound(""))"#),
        (&["/"], r#"err(Err.NoPermission("/"))"#),
        (&["printf", r"a\377"], r#"err(Err.InvalidUtf8("printf"))"#),
        (&["printf", r"a\303"], r#"err(Err.InvalidUtf8("printf"))"#),
        (
            &["sh", "-c", r"printf '\377' >&2"],
            r#"err(Err.InvalidUtf8("sh"))"#,
        ),
    ] {
        let want = printed(&format!("before\n{want}"));
        assert_eq!(run(&[&["run"], args].concat()), want, "{args:?}");
    }
}

#[test]
fn an_argument_reaches_the_program_as_it_is_or_not_at_all() {
    let args = [
        "run",
        "printf",
        "[%s]",
        "a b",
        "$HOME;'\"*",
        "",
        "ü\n",
        "-n",
    ];
    let want = r#"ok("[a b][$HOME;'\"*][][ü\n][-n]")"#;
    assert_eq!(run(&args), printed(&format!("before\n{want}")));
    let nul = r#"err(Err.Other("printf", "an argument holds a NUL character"))"#;
    assert_eq!(run(&["nul"]), printed(nul));
    let none = r#"err(Err.Other("", "the list of arguments is empty"))"#;
    assert_eq!(run(&["none"]), printed(none));
}

#[test]
fn a_file_that_cannot_run_is_told_from_a_missing_one() {
    let dir = dif_command::new_cache_folder();
    for (name, text, mode) in [
        ("plain", "#!/bin/sh\n", 0o644),
        ("no-interpreter", "#!/no/such/interpreter\n", 0o755),
        ("no-first-line", "echo a shell ran this\n", 0o755),
    ] {
        fs::write(dir.join(name), text).unwrap();
        fs::set_permissions(dir.join(name), PermissionsExt::from_mode(mode)).unwrap();
    }
    let path = format!("{}:/usr/bin:/bin", dir.display());
    for (program, want) in [
        ("./plain", r#"NoPermission("./plain")"#),
        ("plain", r#"NoPermission("plain")"#),
        (
            "no-interpreter",
            r#"Other("no-interpreter", "the program that its first line names, or its loader, was not found")"#,
        ),
        (
            "./no-first-line",
            r#"Other("./no-first-line", "Exec format error")"#,
        ),
    ] {
        let mut command = Command::new(built());
        command.args(["run", program]).current_dir(&dir);
        let out = ended(command.env("PATH", &path), b"");
        assert_eq!(
            out,
            printed(&format!("before\nerr(Err.{want})")),
            "{program}"
        );
    }
}

#[test]
fn without_input_the_program_reads_nothing_and_ours_stays() {
    let want = printed("ok(\"\")");
    assert_eq!(run(&["default"]), want);
    let mut shell = Command::new("timeout");
    shell.args(["-s", "KILL", "60", "sh", "-c"]);
    shell.arg("\"$0\" default && cat").arg(built());
    let want = ("ok(\"\")\nours\n".into(), String::new(), Some(0));
    assert_eq!(ended(&mut shell, b"ours\n"), want);
}

fn two_megabytes() -> Vec<u8> {
    b"0123456789abcde\n".repeat(131_072)
}

#[test]
fn much_input_and_much_on_both_outputs_at_once_do_not_hang() {
    let tee = &["same", "tee", "/dev/stderr"];
    let out = ended(limited(built()).args(tee), &two_megabytes());
    assert_eq!(out, printed("true"));
}

#[test]
fn a_program_may_leave_its_input_unread() {
    for (args, want) in [(&["true"][..], "0 0"), (&["head", "-c", "3"], "3 0")] {
        let args = [&["input"], args].concat();
        let out = ended(limited(built()).args(&args), &two_megabytes());
        assert_eq!(out, printed(want), "{args:?}");
    }
    let closed = ["input", "sh", "-c", "exec <&-; sleep 0.2; echo done"];
    let out = ended(limited(built()).args(closed), &two_megabytes());
    assert_eq!(out, printed("5 0"));
}

#[test]
fn run_shows_what_a_program_that_worked_wrote_to_stderr() {
    for end in ["", r"\n"] {
        let script = format!("printf 'careful{end}' >&2; echo result");
        let want = "before\nok(\"result\\n\")\n".to_string();
        let want = (want, "careful\n".to_string(), Some(0));
        assert_eq!(run(&["run", "sh", "-c", &script]), want);
    }
}

#[test]
fn what_was_printed_is_written_before_the_program_starts() {
    let dir = dif_command::new_cache_folder();
    let file = dir.join("out.txt");
    let mut command = limited(built());
    command.args(["run", "cat", "out.txt"]).current_dir(&dir);
    let status = command.stdout(File::create(&file).unwrap()).status();
    assert!(status.unwrap().success());
    let want = "before\nok(\"before\\n\")\n";
    assert_eq!(fs::read_to_string(&file).unwrap(), want);
}

/// Limits in milliseconds. A busy machine may need the longer ones until the program has begun.
const LIMITS: [&str; 3] = ["500", "3000", "12000"];

/// What `args` print with the first limit that leaves them the time for `enough`, or the last.
fn run_out_of_time(args: &[&str], enough: impl Fn(&str) -> bool) -> Ended {
    let mut out = printed("");
    for limit in LIMITS {
        out = run(&[&["for", limit], args].concat());
        if enough(&out.0) {
            break;
        }
    }
    out
}

#[test]
fn a_limit_ends_the_program_and_keeps_what_it_wrote() {
    // the last character came only in part
    let script = r"printf 'so far \303'; echo note >&2; exec sleep 30";
    let want = r#"err(Err.TimedOut("sh", Output{stdout: "so far ", stderr: "note\n"}))"#;
    let out = run_out_of_time(&["sh", "-c", script], |out| out.contains("note"));
    assert_eq!(out, printed(want));
    let start = Instant::now();
    let stopped = ["for", "500", "sh", "-c", "kill -STOP $$; exec sleep 30"];
    let want = r#"err(Err.TimedOut("sh", Output{stdout: "", stderr: ""}))"#;
    assert_eq!(run(&stopped), printed(want));
    let took = start.elapsed();
    assert!(took >= Duration::from_millis(500), "{took:?}");
    assert!(took < Duration::from_secs(15), "{took:?}");
    // output without end, while the limit passes; `yes` would fill the memory
    let endless = ["sh", "-c", "while :; do echo no end; done"];
    let (out, err, code) = run_out_of_time(&endless, |out| out.contains("no end"));
    assert!(out.starts_with("err(Err.TimedOut(\"sh\", Output{stdout: \"no end\\n"));
    assert_eq!((err.as_str(), code), ("", Some(0)));
    let want = r#"ok(Output{stdout: "quick\n", stderr: ""})"#;
    assert_eq!(run(&["for", "20000", "echo", "quick"]), printed(want));
}

#[test]
fn a_limit_of_zero_or_less_stops_the_program_at_the_call() {
    for (function, limit, want) in [
        ("for", "-1", "output: a limit of -1000000 nanoseconds"),
        ("for", "0", "output: a limit of 0 nanoseconds"),
        ("run-for", "0", "run: a limit of 0 nanoseconds"),
    ] {
        let (out, err, code) = run(&[function, limit, "true"]);
        let want = format!("panic: {want} is not more than 0 (main.dif:");
        assert!(err.starts_with(&want), "{err}");
        assert_eq!((out.as_str(), code), ("", Some(2)));
    }
}

#[test]
fn run_takes_the_same_options_as_output() {
    let limited = run(&["run-for", "500", "sleep", "30"]);
    let want = r#"err(Err.TimedOut("sleep", Output{stdout: "", stderr: ""}))"#;
    assert_eq!(limited, printed(want));
    let quick = run(&["run-for", "20000", "echo", "quick"]);
    assert_eq!(quick, printed(r#"ok("quick\n")"#));
    let (out, err, code) = run(&["run-input", "sh", "-c", "cat; echo note >&2"]);
    assert_eq!(out, "ok(\"own input\\n\")\n");
    assert_eq!((err.as_str(), code), ("note\n", Some(0)));
}

/// A named pipe: whoever reads from it lives as long as the test holds it, and no longer.
struct Leash(PathBuf);

impl Leash {
    fn new() -> Self {
        let path = dif_command::new_cache_folder().join("leash");
        let made = Command::new("mkfifo").arg(&path).status();
        assert!(made.unwrap().success());
        Leash(path)
    }

    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }

    fn end(&self) -> std::io::Result<File> {
        const O_NONBLOCK: i32 = 0o4000;
        let mut options = OpenOptions::new();
        options.write(true).custom_flags(O_NONBLOCK).open(&self.0)
    }

    /// Our end of the pipe, as soon as somebody reads from it.
    fn taken(&self) -> File {
        within_ten_seconds("nobody reads", || self.end().ok())
    }
}

impl Drop for Leash {
    fn drop(&mut self) {
        // one that waits for a writer gets one, and then the end of the text
        drop(self.end());
    }
}

fn within_ten_seconds<T>(otherwise: &str, mut found: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        if let Some(value) = found() {
            return value;
        }
        sleep(Duration::from_millis(5));
    }
    panic!("{otherwise}");
}

fn assert_no_reader_is_left(mut leash: File) {
    within_ten_seconds("the reader still lives", || leash.write(b"x").err());
}

#[test]
fn a_grandchild_that_holds_the_output_open_does_not_hold_the_call() {
    for (mode, want) in [
        (&["run"][..], "before\nok(\"done\\n\")"),
        (
            &["for", "20000"],
            r#"ok(Output{stdout: "done\n", stderr: ""})"#,
        ),
    ] {
        let leash = Leash::new();
        let start = Instant::now();
        let script = format!("cat '{}' & echo done", leash.path());
        let out = run(&[mode, &["sh", "-c", &script]].concat());
        assert!(start.elapsed() < Duration::from_secs(15));
        assert_eq!(out, printed(want));
        let mut alive = leash.taken();
        assert!(alive.write(b"x").is_ok(), "{mode:?}");
    }
}

#[test]
fn a_limit_ends_the_whole_group() {
    let leash = Leash::new();
    let script = format!("cat '{}' >/dev/null & wait", leash.path());
    let mut held = None;
    for limit in LIMITS {
        let mut command = Command::new(built());
        command.args(["for", limit, "sh", "-c", &script]);
        let mut child = command.stdout(Stdio::piped()).spawn().unwrap();
        while held.is_none() && child.try_wait().unwrap().is_none() {
            held = leash.end().ok();
            sleep(Duration::from_millis(2));
        }
        let out = child.wait_with_output().unwrap();
        let want = "err(Err.TimedOut(\"sh\", Output{stdout: \"\", stderr: \"\"}))\n";
        assert_eq!(text(&out.stdout), want);
        if held.is_some() {
            break;
        }
    }
    assert_no_reader_is_left(held.expect("the program did not begin in time"));
}

/// Only so do Ctrl+C and a question for a password reach it.
#[test]
fn without_a_limit_the_program_stays_in_our_group() {
    for (mode, leads) in [(&["run"][..], false), (&["for", "20000"], true)] {
        let fields = ["cut", "-d ", "-f1,5", "/proc/self/stat"];
        let (out, err, code) = run(&[mode, &fields].concat());
        assert_eq!((err.as_str(), code), ("", Some(0)));
        let numbers = out
            .split(['"', '\\'])
            .find(|part| part.contains(' ') && !part.contains('('));
        let (own, group) = numbers.unwrap().split_once(' ').unwrap();
        assert_eq!(own == group, leads, "{out}");
    }
}

#[test]
fn the_started_program_ends_with_ours() {
    for mode in [&["run"][..], &["for", "20000"]] {
        let leash = Leash::new();
        // without output: a closed pipe would end it too
        let script = format!("exec cat '{}' >/dev/null", leash.path());
        let mut command = Command::new(built());
        command.args(mode).args(["sh", "-c", &script]);
        let mut child = command.stdout(Stdio::null()).spawn().unwrap();
        let held = leash.taken();
        child.kill().unwrap();
        child.wait().unwrap();
        assert_no_reader_is_left(held);
    }
}

/// `p` started by a shell that first does `setup`.
fn after(setup: &str, args: &[&str], dir: &Path) -> Ended {
    let mut shell = Command::new("timeout");
    let script = format!("{setup}; exec \"$0\" \"$@\"");
    shell.args(["-s", "KILL", "60", "sh", "-c", &script]);
    ended(shell.arg(built()).args(args).current_dir(dir), b"")
}

#[test]
fn only_the_standard_streams_reach_the_program() {
    let open = "exec 5</dev/null 8</dev/null";
    let list = "ls /proc/self/fd | tr '\\n' ' '";
    let mut shell = Command::new("sh");
    shell.args(["-c", &format!("{open}; {list}")]);
    let (seen, ..) = ended(&mut shell, b"");
    assert!(seen.contains("5 ") && seen.contains("8 "), "{seen}");
    // number 3 is the folder that `ls` reads
    let want = printed("before\nok(\"0\\n1\\n2\\n3\\n\")");
    let out = after(open, &["run", "ls", "/proc/self/fd"], Path::new("/"));
    assert_eq!(out, want);
}

#[test]
fn a_program_without_standard_streams_of_its_own_can_start_others() {
    let dir = dif_command::new_cache_folder();
    let want = r#"ok(Output{stdout: "in", stderr: "in"})"#;
    for closed in ["<&-", ">&-", "2>&-", "<&- >&-", ">&- 2>&-", "<&- >&- 2>&-"] {
        let setup = format!("exec {closed}");
        let args = ["file", "result.txt", "tee", "/dev/stderr"];
        let (_, _, code) = after(&setup, &args, &dir);
        assert_eq!(code, Some(0), "{closed}");
        let result = fs::read_to_string(dir.join("result.txt")).unwrap();
        assert_eq!(result, want, "{closed}");
        fs::remove_file(dir.join("result.txt")).unwrap();
    }
}

#[test]
fn a_program_starts_with_the_usual_signals_and_ours_stay() {
    const SIGPIPE: u64 = 1 << 12;
    let ignored = |setup: &str| {
        let args = ["run", "grep", "-o", "SigIgn.*", "/proc/self/status"];
        let (out, err, code) = after(setup, &args, Path::new("/"));
        assert_eq!((err.as_str(), code), ("", Some(0)));
        let digits = out.split("\\t").nth(1).unwrap().split("\\n").next();
        u64::from_str_radix(digits.unwrap(), 16).unwrap()
    };
    assert_eq!(ignored("trap '' PIPE") & SIGPIPE, 0);
    // what `nohup` does still holds
    assert_eq!(ignored("trap '' HUP") & 1, 1);
    for setup in [":", "trap '' PIPE"] {
        let out = after(setup, &["signals"], Path::new("/"));
        let want = "ok(Output{stdout: \"\", stderr: \"\"})\ntrue";
        assert_eq!(out, printed(want), "{setup}");
    }
}

fn diags(uses: &str, body: &str) -> Vec<String> {
    let src = format!("{uses}\n\nvoid main() {{\n\t{body}\n}}\n");
    let line = |d: &dif::diag::Diag| {
        let hint = d.hint.as_ref().map_or(String::new(), |h| format!(" | {h}"));
        format!("{}:{} {} {}{hint}", d.pos.line, d.pos.col, d.code, d.msg)
    };
    dif::check_source(&src).iter().map(line).collect()
}

#[test]
fn messages_about_the_module_are_those_of_any_module() {
    let missing = "4:6 R16 `process` is not imported | add use std.process at the top of the file";
    assert_eq!(diags("use std.io", "_ = process.run([\"a\"])"), [missing]);
    let unused = "4:2 R13 result of `process.run([\"a\"])` is never used | use it with try, ?? or switch, or discard it explicitly with `_ = process.run([\"a\"])`";
    assert_eq!(diags("use std.process", "process.run([\"a\"])"), [unused]);
    let inner = "4:6 R4 `os` has no function `process_run`";
    let call = "_ = os.process_run([\"a\"], \"\", 0)";
    assert_eq!(diags("use std.os", call), [inner]);
    let inner = "4:6 R4 `process` has no function `not_run`";
    assert_eq!(diags("use std.process", "_ = process.not_run(1)"), [inner]);
}

/// A program as it was written with the struct `process.Command`, and what it printed then.
const OLD: &str = r#"use std.process as sh

const int WAIT = 5s

str text(): "b\na\n"

void|sh.Err main() {
	[]str args = ["sort"]
	str input = "d\nc\n"
	print(try sh.Command{args: ["sort", "-r"], input: text(), limit: WAIT}.run())
	print(sh.Command{args}.run() ?? sh.Output{stdout: "none", stderr: ""})
	print(sh.Command{args, input}.run())
	print(sh.Command{input, args}.run())
	print(sh.Command{limit: 2min, input: "x", args: ["cat"]}.run())
	print(sh.Command{input: "y", args: ["cat"], limit: 0}.run())
	switch (sh.Command{args, input: text()}).run() {
	case ok o: print(o.stdout.len())
	case err e: print(e)
	}
	sh.Output sorted = try sh.Command{
		args: ["sort", "-r"], // down
		// what it sorts
		input,
		limit: 20s,
	}.run()
	print(sorted.stdout)
	print(sh.Command{args: ["sh", "-c", "exit 3"]}.run())
}
"#;

const OLD_PRINTED: &str = r#"Output{stdout: "b\na\n", stderr: ""}
Output{stdout: "", stderr: ""}
ok(Output{stdout: "c\nd\n", stderr: ""})
ok(Output{stdout: "c\nd\n", stderr: ""})
ok(Output{stdout: "x", stderr: ""})
ok(Output{stdout: "y", stderr: ""})
4
d
c

err(Err.Failed("sh", 3, Output{stdout: "", stderr: ""}))
"#;

/// The fixed program runs as before, with its comments and lines.
#[test]
fn the_fix_turns_each_old_command_into_a_call_that_does_the_same() {
    let (fixed, diags, _) = dif::fix_source("main.dif", OLD, false);
    assert_eq!(diags, [], "{fixed}");
    assert!(!fixed.contains("Command"), "{fixed}");
    let call = "try sh.output(\n\t\t[\"sort\", \"-r\"], // down\n\t\t// what it sorts\n\t\tinput: input,\n\t\tlimit: 20s,\n\t)";
    assert!(fixed.contains(call), "{fixed}");
    let file = dif_command::new_cache_folder().join("main.dif");
    fs::write(&file, fixed).unwrap();
    let out = ended(dif_command::dif().arg("run").arg(&file), b"");
    assert_eq!(out, (OLD_PRINTED.into(), String::new(), Some(0)));
}

/// The fix alone is right: `dif fix` would hide a missing name, as another fix adds it.
#[test]
fn the_fix_writes_the_name_of_a_field_from_a_variable() {
    let src = "use std.process\n\nvoid main() {\n\t[]str args = [\"cat\"]\n\tstr input = \"x\"\n\tprint(process.Command{args, input}.run())\n}\n";
    let diags = dif::check_source(src);
    let fix = diags[0].fix.as_ref().unwrap();
    assert_eq!(fix.text, "process.output(args, input: input)");
}

/// What the fix would change or lose: only the message.
#[test]
fn an_old_command_that_the_fix_would_change_keeps_its_form() {
    let pattern =
        "write process.output(args, input: text, limit: 5s); both options can be left out";
    for (literal, hint) in [
        // the values are computed in another order
        (
            "{input: text(), args}",
            "process.output(args, input: text())",
        ),
        (
            "{input, args: args.slice(0)}",
            "process.output(args.slice(0), input: input)",
        ),
        // 0 was no limit
        (
            "{args, limit}",
            "process.output(args, limit: limit); a `limit` of 0 aborts, leave it out for no limit",
        ),
        // a comment or a line would be lost
        (
            "{\n\t\tinput, // why\n\t\targs,\n\t}",
            "process.output(args, input: input)",
        ),
        (
            "{\n\t\tinput,\n\t\targs,\n\t}",
            "process.output(args, input: input)",
        ),
        ("{\n\t\targs,\n\t\tlimit: 0,\n\t}", "process.output(args)"),
        // it never compiled
        ("{input}", pattern),
        ("{args, folder: \"/\"}", pattern),
        ("{args, args}", pattern),
    ] {
        let src = format!("use std.process\n\nstr text(): \"x\"\n\nvoid main() {{\n\t[]str args = [\"cat\"]\n\tstr input = \"\"\n\tint limit = 5s\n\tprint(process.Command{literal}.run())\n\tprint(\"{{input}}{{limit}}{{args}}\")\n}}\n");
        let found = dif::check_source(&src);
        let found: Vec<_> = (found.iter())
            .map(|d| (d.id, d.hint.as_deref(), d.fix.is_some()))
            .collect();
        assert_eq!(found, [("R4.process_command", Some(hint), false)], "{src}");
    }
}

/// A struct of that name in the program, also in a module `process`, is its own.
#[test]
fn a_command_of_the_program_is_not_the_old_one() {
    let src = "use std.process\n\nstruct Command {\n\t[]str args\n}\n\nint Command.run(): self.args.len()\n\nvoid main() {\n\tprint(Command{args: [\"a\"]}.run())\n\tprint(process.run([\"true\"]))\n}\n";
    assert_eq!(dif::check_source(src), []);
}

/// Starting a program is an effect (R13): a function that only does that may be called alone.
#[test]
fn a_function_that_starts_a_program_has_an_effect() {
    let src = "use std.process\n\nvoid one() {\n\t_ = process.run([\"true\"])\n}\n\nvoid two() {\n\t_ = process.output([\"true\"])\n}\n\nvoid main() {\n\tone()\n\ttwo()\n}\n";
    assert_eq!(dif::check_source(src), []);
}

fn how_long(args: &[&str]) -> Ended {
    let path = format!("{}/examples/howlong.dif", env!("CARGO_MANIFEST_DIR"));
    let mut dif = dif_command::dif();
    ended(dif.args(["run", &path]).args(args), b"")
}

#[test]
fn the_example_measures_a_program_or_says_why_not() {
    let (out, err, code) = how_long(&["3", "sleep", "0.05"]);
    assert_eq!((err.as_str(), code), ("", Some(0)));
    let value = |line: &str| {
        let number = line[8..].strip_suffix(" ms").unwrap();
        number.parse::<f64>().unwrap()
    };
    let names: Vec<&str> = out.lines().map(|line| line[..8].trim_end()).collect();
    assert_eq!(names, ["fastest", "middle", "slowest"]);
    let times: Vec<f64> = out.lines().map(value).collect();
    assert!(times[0] >= 50.0 && times.is_sorted(), "{times:?}");
    for (args, want) in [
        (
            &["no-such-program"][..],
            "error: no-such-program was not found: no such program",
        ),
        (
            &["2", "sh", "-c", "echo no >&2; exit 4"],
            "error: sh ended with exit code 4: no",
        ),
        (&[], "usage: howlong [times] <program> [arguments…]"),
    ] {
        let want = (String::new(), format!("{want}\n"), Some(1));
        assert_eq!(how_long(args), want, "{args:?}");
    }
}
