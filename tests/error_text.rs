//! What stands behind `error: ` when `main` ends with an error (spec R12): the text of the method
//! `str E.text()` of its type, or its text form. With `DIF_SAN=1` a leak or a double release fails.

use std::path::Path;
use std::process::Command;

mod dif_command;

type Ended = (String, String, Option<i32>);

/// Builds `main.dif` with the modules next to it, all C warnings as errors, and runs it.
fn run(main: &str, modules: &[(&str, &str)]) -> Ended {
    let mut memory = dif::Memory::default();
    for (path, text) in modules {
        memory.0.insert(path.to_string(), text.as_bytes().to_vec());
    }
    let start = dif::Start::single("main.dif", main.as_bytes());
    let c = dif::compile_program(&start, &memory).unwrap_or_else(|d| panic!("{d:#?}\n{main}"));
    let folder = dif_command::new_cache_folder();
    std::fs::write(folder.join("p.c"), c).unwrap();
    build(&folder);
    let program = Command::new(folder.join("p")).current_dir(&folder).output();
    let out = program.unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (text(&out.stdout), text(&out.stderr), out.status.code())
}

fn build(folder: &Path) {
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
    cc.args(["-std=c11", "-O1", "-Wall", "-Wextra"]).args(san);
    let out = cc.args(["-o", "p", "p.c", "-lm"]).current_dir(folder);
    let out = out.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[track_caller]
fn ends_with(main: &str, modules: &[(&str, &str)], text: &str) {
    let want = (String::new(), format!("error: {text}\n"), Some(1));
    assert_eq!(run(main, modules), want, "{main}");
}

const TEXT: &str = "str E.text(): \"row {self.row} is full\"\n\n";

/// A `struct E` with these methods that ends `main`.
fn full_row(methods: &str) -> String {
    format!("struct E {{\n\tint row\n}}\n\n{methods}void!E main(): err E{{row: 3}}\n")
}

#[test]
fn the_text_of_the_method_stands_there_and_without_one_the_text_form() {
    ends_with(&full_row(TEXT), &[], "row 3 is full");
    ends_with(&full_row(""), &[], "E{row: 3}");
}

#[test]
fn only_a_method_of_exactly_this_form_counts() {
    for method in [
        "str E.text(mut self) {\n\tself.row += 1\n\treturn \"no\"\n}\n\n",
        "str E.text(int width): \"no {width}\"\n\n",
        "int E.text(): 1\n\n",
        "?str E.text(): \"no\"\n\n",
        "str!int E.text(): \"no\"\n\n",
        "str E.sentence(): \"no\"\n\n",
        "str text(E e): \"no {e}\"\n\n",
    ] {
        ends_with(&full_row(method), &[], "E{row: 3}");
    }
}

#[test]
fn every_kind_of_error_type_has_its_say() {
    let generic = "struct Fail[T] {\n\tT value\n\t[]str notes\n}\n\nstr Fail[T].text(): \"{self.value} {self.notes}\"\n\n";
    let value = "Fail{value: \"x\", notes: [\"a\"]}";
    for (main, text) in [
        (
            "void!str main(): err \"as it is\"\n".to_string(),
            "as it is",
        ),
        ("void!int main(): err 7\n".into(), "7"),
        ("void![]str main(): err [\"a\"]\n".into(), "[\"a\"]"),
        (
            format!("{generic}void!Fail[str] main(): err {value}\n"),
            "x [\"a\"]",
        ),
        (
            "use std.time\n\nvoid!time.Date main(): err time.utc(0)\n".into(),
            "1970-01-01T00:00:00Z",
        ),
        (
            "enum E {\n\tA\n}\n\nstr E.text(): \"a line\"\n\nvoid!E main(): err A\n".into(),
            "a line",
        ),
    ] {
        ends_with(&main, &[], text);
    }
}

#[test]
fn a_type_of_a_module_brings_its_method_along() {
    let hall = "pub enum Err {\n\tNoSeat(int n)\n}\n\nstr Err.text() {\n\tswitch self {\n\tcase NoSeat(n): return words(n)\n\t}\n}\n\nstr words(int n): \"no seat {n}\"\n";
    let main = "use hall\n\nvoid!hall.Err main(): err NoSeat(4)\n";
    ends_with(main, &[("hall.dif", hall)], "no seat 4");
    // the type of the program has the same name and no method
    let own = "use hall\n\nenum Err {\n\tNoSeat(int n)\n}\n\nvoid!Err main() {\n\thall.Err other = NoSeat(1)\n\tassert(other.text() == \"no seat 1\")\n\treturn err NoSeat(4)\n}\n";
    ends_with(own, &[("hall.dif", hall)], "Err.NoSeat(4)");
    // `io` is a module of the program here, not the standard one
    let io = "pub enum IoErr {\n\tGone\n}\n\nstr IoErr.text(): \"my own\"\n";
    let main = "use io\nuse std.fs\n\nvoid!io.IoErr main() {\n\tassert(!(fs.list(\"no-such\") ?? []).contains(\"a\"))\n\treturn err Gone\n}\n";
    ends_with(main, &[("io.dif", io)], "my own");
}

const NESTED: &str = "use std.io

enum AppErr {
	Io(io.IoErr cause)
	Many([]io.IoErr causes, map[str][]str notes)
}

str AppErr.text() {
	switch self {
	case Io(cause): return \"start: {cause.text()}\"
	case Many(causes, notes): return causes.map(io.IoErr e: e.text()).join(\"; \") + \" {notes}\"
	}
}

";

#[test]
fn an_error_that_holds_others_can_say_theirs() {
    let main = format!("{NESTED}void!AppErr main(): print(try io.read_file(\"no-such\") or Io)\n");
    let want = "start: no-such was not found: no such file or folder";
    ends_with(&main, &[], want);
    let many =
        "err Many([NotFound(\"a\" + \"b\"), Other(\"c\", \"d\")], {\"k\" + \"1\": [\"v\" + \"2\"]})";
    let main = format!("{NESTED}void!AppErr main(): {many}\n");
    let want = "ab was not found: no such file or folder; cannot use c: d {\"k1\": [\"v2\"]}";
    ends_with(&main, &[], want);
}

#[test]
fn only_the_end_of_main_uses_the_method() {
    let lines = "\tE e = E{row: 3}\n\tprint(e)\n\tprint(\"{e} {[e]}\")\n\tprint(e.text())\n";
    let main = format!(
        "struct E {{\n\tint row\n}}\n\n{TEXT}void!E fail(): err E{{row: 3}}\n\nvoid!E main() {{\n{lines}\tprint(fail())\n\ttry fail()\n}}\n"
    );
    let want = "E{row: 3}\nE{row: 3} [E{row: 3}]\nrow 3 is full\nerr(E{row: 3})\n";
    let ended = (want.into(), "error: row 3 is full\n".into(), Some(1));
    assert_eq!(run(&main, &[]), ended);
    let test = format!("{main}\ntest \"t\" {{\n\ttry fail()\n}}\n");
    let folder = dif_command::new_cache_folder();
    std::fs::write(folder.join("main.dif"), test).unwrap();
    let mut dif = dif_command::dif();
    let out = dif.current_dir(&folder).args(["test", "main.dif"]).output();
    let out = String::from_utf8(out.unwrap().stdout).unwrap();
    assert!(out.contains("try failed: E{row: 3}"), "{out}");
}

#[test]
fn a_method_that_aborts_ends_the_program_as_everywhere() {
    let method = "str E.text() {\n\t[]str names = [\"a\"]\n\treturn names[self.row]\n}\n\n";
    let (out, err, code) = run(&full_row(method), &[]);
    assert_eq!((out.as_str(), code), ("", Some(2)));
    let want = "panic: index 3 out of bounds for length 1 (main.dif:7:14)\n";
    assert_eq!(err, want);
}

#[test]
fn the_sentence_of_a_file_error_is_there_without_use_std_io() {
    let main = "use std.fs\n\nvoid main() {\n\tswitch fs.list(\"no-such\") {\n\tcase ok names: print(names)\n\tcase err e: print(e.text() + \"|\" + \"{e}\")\n\t}\n}\n";
    let want = "no-such was not found: no such file or folder|IoErr.NotFound(\"no-such\")\n";
    assert_eq!(run(main, &[]), (want.into(), String::new(), Some(0)));
}

#[test]
fn the_method_of_a_file_error_gives_the_sentence_that_ends_main() {
    let errors = [
        "NotFound(\"a b\")",
        "NoPermission(\"\")",
        "InvalidUtf8(\"a\\nb\")",
        "Other(\"ä\", \"a \\\"b\\\"\")",
    ];
    for error in errors {
        let main = format!("use std.io as files\n\nvoid!files.IoErr main() {{\n\tfiles.IoErr e = {error}\n\tprint(\"error: \" + e.text())\n\treturn err e\n}}\n");
        let (out, err, code) = run(&main, &[]);
        assert_eq!((&out, code), (&err, Some(1)), "{error}");
        assert!(err.len() > "error: \n".len(), "{error}");
    }
}

#[test]
fn messages_know_the_method_of_a_file_error() {
    let said = |line: &str| {
        let src =
            format!("use std.io\n\nvoid main() {{\n\tio.IoErr e = NotFound(\"a\")\n\t{line}\n}}\n");
        let said =
            |d: dif::diag::Diag| format!("{} {} | {}", d.id, d.msg, d.hint.unwrap_or_default());
        dif::check_source(&src)
            .into_iter()
            .map(said)
            .collect::<Vec<_>>()
    };
    let unused = "R13.unused_result result of `e.text()` is never used | use it, or discard it explicitly with `_ = e.text()`";
    assert_eq!(said("e.text()"), [unused]);
    assert_eq!(
        said("print(text(e))"),
        ["R4.unknown_name unknown name `text` | `text` is a method: e.text()"]
    );
    assert_eq!(
        said("print(e.texts())"),
        ["R4.no_method `io.IoErr` has no method `texts` | did you mean text?"]
    );
    assert_eq!(
        said("print(e.text(1))"),
        ["R8.arg_count `text` takes 0 arguments, found 1 | "]
    );
}

/// Ends `main` with the error, whose outputs are `o`.
fn process_error(error: &str, stderr: &str) -> String {
    let output = format!("process.Output{{stdout: \"out\", stderr: \"{stderr}\"}}");
    format!("use std.process\n\nvoid!process.Err main() {{\n\tprocess.Output o = {output}\n\tassert(o.stdout == \"out\")\n\treturn err {error}\n}}\n")
}

#[test]
fn every_error_of_a_started_program_is_a_sentence() {
    for (error, stderr, sentence) in [
        (
            "NotFound(\"gti\")",
            "",
            "gti was not found: no such program",
        ),
        ("NoPermission(\"a b\")", "", "no permission to run a b"),
        (
            "Failed(\"git\", 3, o)",
            "one\\n  no such branch \\n \\n\\n",
            "git ended with exit code 3: no such branch",
        ),
        ("Failed(\"git\", 3, o)", "", "git ended with exit code 3"),
        (
            "Failed(\"git\", 3, o)",
            " \\n\\n",
            "git ended with exit code 3",
        ),
        (
            "Failed(\"git\", 3, o)",
            "no \\\"x\\\" in C:\\\\",
            "git ended with exit code 3: no \"x\" in C:\\",
        ),
        (
            "Failed(\"git\", 3, o)",
            "a\\0b \\\"c\\\"",
            "git ended with exit code 3: \"a\\0b \\\"c\\\"\"",
        ),
        (
            "Killed(\"git\", 15, o)",
            "why",
            "git was ended by signal 15",
        ),
        (
            "TimedOut(\"git\", o)",
            "why",
            "git was stopped at its time limit",
        ),
        ("InvalidUtf8(\"git\")", "", "the output of git is not UTF-8"),
        (
            "Other(\"git\", \"too many\")",
            "",
            "cannot run git: too many",
        ),
        ("Other(\"\", \"a\\nb\")", "", "cannot run \"\": \"a\\nb\""),
        (
            "NotFound(\"a\\\"b\")",
            "",
            "\"a\\\"b\" was not found: no such program",
        ),
    ] {
        ends_with(&process_error(error, stderr), &[], sentence);
    }
}

#[test]
fn a_started_program_that_fails_ends_main_without_its_input_and_arguments() {
    let call = "process.output([\"sh\", \"-c\", \"cat >/dev/null; echo broken >&2; exit 3\", \"key1\"], input: \"key2\")";
    let main = format!("use std.process\n\nvoid!process.Err main(): print(try {call})\n");
    ends_with(&main, &[], "sh ended with exit code 3: broken");
}
