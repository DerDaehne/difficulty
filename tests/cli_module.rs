//! `std.cli` (spec §4.6g) beyond what `tests/ok/cli_options.dif` prints: the help, how a program
//! ends, where the text of the help comes from, and the messages for fields without a form.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

mod dif_command;

const FOLDERS: &str = r#"use std.cli

enum Order {
	Size
	DateModified
}

// Finds the files below a folder that take the most room and lists them for a person to read, größte zuerst.
//
//   folders ~/Downloads --limit 5
struct Options {
	// where to look
	?str folder
	[]str more
	// how many files to show
	int limit = 10
	// what comes first
	Order order_by = DateModified
	// leave out the files with this ending, for instance what a compiler or an editor leaves behind
	[]str without = [".o", ".bak"]
	// color the sizes
	bool color = true
	bool json = false
	// ask before "each" \{file}
	?bool careful = none
	str an_option_with_quite_a_long_name = ""
}

void main() {
	Options options = cli.options()
	print(options)
}
"#;

const FOLDERS_HELP: &str = r#"Usage: folders [options] [folder] [more...]

Finds the files below a folder that take the most room and lists them for a
person to read, größte zuerst.

  folders ~/Downloads --limit 5

Arguments:
  [folder]                      where to look
  [more...]

Options:
  --limit <number>              how many files to show (default 10)
  --order-by <word>             what comes first (size or date-modified; default
                                date-modified)
  --without <text>              leave out the files with this ending, for
                                instance what a compiler or an editor leaves
                                behind (may be given several times; default .o,
                                .bak)
  --no-color                    color the sizes (on by default, this turns it
                                off)
  --json
  --careful, --no-careful       ask before "each" \{file}
  --an-option-with-quite-a-long-name <text>
  -h, --help                    show this help
"#;

fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("cli-{name}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn program(name: &str, src: &str) -> PathBuf {
    let path = folder(name).join("folders.dif");
    std::fs::write(&path, src).unwrap();
    path
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// (stdout, stderr, exit code)
fn result(out: Output) -> (String, String, Option<i32>) {
    (text(&out.stdout), text(&out.stderr), out.status.code())
}

fn run<S: AsRef<OsStr>>(path: &Path, args: &[S]) -> (String, String, Option<i32>) {
    let mut dif = dif_command::dif();
    result(dif.arg("run").arg(path).args(args).output().unwrap())
}

fn help_of(name: &str, src: &str) -> String {
    let (out, err, code) = run(&program(name, src), &["--help"]);
    assert_eq!((err.as_str(), code), ("", Some(0)));
    out
}

#[test]
fn the_help_goes_to_stdout_and_ends_with_0() {
    assert_eq!(help_of("help", FOLDERS), FOLDERS_HELP);
    let short = run(&program("help", FOLDERS), &["--json", "-h", "--nonsense"]);
    assert_eq!(short, (FOLDERS_HELP.into(), String::new(), Some(0)));
    assert!(FOLDERS_HELP.lines().all(|l| l.chars().count() <= 80));
}

#[test]
fn a_built_program_calls_itself_by_the_name_of_its_file() {
    let source = program("built", FOLDERS);
    let built = source.with_file_name("größe");
    let mut dif = dif_command::dif();
    let out = dif.arg("build").arg(&source).arg("-o").arg(&built).output();
    assert_eq!(out.unwrap().status.code(), Some(0));
    let (out, err, code) = result(Command::new(&built).arg("--help").output().unwrap());
    assert_eq!((err.as_str(), code), ("", Some(0)));
    let want = FOLDERS_HELP.replace("Usage: folders", "Usage: größe");
    assert_eq!(out, want);
}

#[test]
fn a_wrong_call_ends_with_2_and_one_line_on_stderr() {
    let path = program("wrong", FOLDERS);
    let wrong = |args: &[&str], message: &str| {
        let want = (String::new(), format!("folders: {message}\n"), Some(2));
        assert_eq!(run(&path, args), want);
    };
    wrong(
        &["--lmit", "5"],
        "there is no option `--lmit`; did you mean `--limit`?",
    );
    wrong(
        &["--quiet"],
        "there is no option `--quiet`; `folders --help` shows all options",
    );
    wrong(
        &["--limit", "a\nb\u{1b}[2J"],
        "`--limit` needs a whole number, not `\"a\\nb\\u{1b}[2J\"`",
    );
    wrong(
        &["--color"],
        "`--color` is on by default; `--no-color` turns it off",
    );
}

#[test]
fn an_argument_that_is_not_utf8_aborts() {
    let path = program("utf8", FOLDERS);
    let (out, err, code) = run(&path, &[OsStr::from_bytes(b"\xff")]);
    assert_eq!((out.as_str(), code), ("", Some(2)));
    assert!(
        err.starts_with("panic: invalid UTF-8 in argument 0 "),
        "{err}"
    );
}

/// The help of a program whose `Options` is `declaration`, from its description on.
fn description(name: &str, declaration: &str) -> String {
    let main = "void main() {\n\tOptions options = cli.options()\n\tprint(options)\n}\n";
    let help = help_of(name, &format!("use std.cli\n{declaration}\n\n{main}"));
    help.split_once('\n').unwrap().1.to_string()
}

#[test]
fn only_the_comment_lines_directly_above_a_field_are_its_help() {
    let declaration = "
// not this one

struct Options {
	int a = 1 // nor this
	int b = 2
	// nor this

	int c = 3
	//two
	//   lines
	// with a tail   
	//
	// and more
	int d = 4
}";
    let want = "
Options:
  --a <number>  (default 1)
  --b <number>  (default 2)
  --c <number>  (default 3)
  --d <number>  two
                  lines
                with a tail

                and more (default 4)
  -h, --help    show this help
";
    assert_eq!(description("above", declaration), want);
    let windows = declaration.replace('\n', "\r\n");
    assert_eq!(description("windows", &windows), want);
}

#[test]
fn a_new_comment_is_in_the_help_of_the_next_run() {
    let store = folder("edited").join("store");
    let help = |src: &str| {
        let path = program("edited", src);
        let mut dif = dif_command::dif();
        let dif = dif.env("XDG_CACHE_HOME", &store).arg("run");
        result(dif.arg(path).arg("--help").output().unwrap()).0
    };
    assert_eq!(help(FOLDERS), FOLDERS_HELP);
    let changed = FOLDERS_HELP.replace("where to look", "where to start");
    let new = help(&FOLDERS.replace("where to look", "where to start"));
    assert_eq!(new, changed);
}

#[test]
fn a_program_without_the_module_does_not_hold_its_comments() {
    let c_of = |comment: &str| {
        let src = format!(
            "struct Point {{\n\t{comment}\n\tint x = 0\n}}\n\nvoid main() {{\n\tprint(Point{{}})\n}}\n"
        );
        dif::compile("main.dif", src.as_bytes()).unwrap()
    };
    let c = c_of("// how far to the right");
    assert_eq!(c, c_of("// something else entirely"));
    assert!(!c.contains("how far"));
}

#[test]
fn fmt_leaves_the_comments_at_their_fields() {
    let start = dif::Start::single("main.dif", FOLDERS.as_bytes());
    let tidy = dif::format_program(&start, &dif::Memory::default()).unwrap();
    assert_eq!(tidy, FOLDERS);
}

#[test]
fn a_program_can_test_its_options() {
    let src = FOLDERS.to_string()
        + r#"
test "a limit" {
	Options options = try cli.parse(["--limit", "3"])
	expect(options.limit == 3)
	Options!cli.Err wrong = cli.parse(["--limit"])
	expect(wrong == err Wrong("`--limit` needs a whole number behind it: `--limit=…`"))
}

test "an unknown option" {
	Options options = try cli.parse(["--colour"])
	expect(options.color)
}
"#;
    let path = program("tests", &src);
    let out = dif_command::dif().arg("test").arg(&path).output().unwrap();
    let (out, _, code) = result(out);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("1 passed, 1 failed"), "{out}");
    let reason = "there is no option `--colour`; `folders --help` shows all options";
    assert!(out.contains(reason), "{out}");
}

#[test]
fn a_field_without_a_form_is_named_with_the_reason() {
    let message = |fields: &str| {
        let src = format!(
            "use std.cli\n\nstruct O {{\n{fields}\n}}\n\nvoid main() {{\n\tO o = cli.options()\n\tprint(o)\n}}\n"
        );
        let diags = dif::check_source(&src);
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].id, "R28.no_cli_form");
        diags[0].msg.clone()
    };
    assert_eq!(
        message("\tmap[str]int m = {}"),
        "`m` is `map[str]int`, and a command line has no form for it"
    );
    assert_eq!(
        message("\t[][]int m = []"),
        "`m` is `[][]int`, and a command line has no form for it"
    );
    assert_eq!(
        message("\tbool all"),
        "`all` has no default, so it would be an argument, but a bool is an option: `--all`"
    );
    assert_eq!(
        message("\t?str a\n\tint b"),
        "the argument `b` is needed, but `a` in front of it may be missing"
    );
    assert_eq!(
        message("\t[]str a\n\t?int b"),
        "the argument `b` never gets a value: `a` in front of it takes all that are left"
    );
    assert_eq!(
        message("\tbool a = true\n\tint no_a = 1"),
        "`no_a` and `a` are both the option `--no-a`"
    );
    assert_eq!(
        message("\tint help"),
        "`help` has the name of the option that shows the help"
    );
}

#[test]
fn the_example_keeps_a_list_with_its_commands() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/tasks.dif");
    let dir = folder("tasks");
    let _ = std::fs::remove_file(dir.join("tasks.txt"));
    let tasks = |args: &[&str]| {
        let mut dif = dif_command::dif();
        let dif = dif.arg("run").arg(&example).args(args);
        result(dif.current_dir(&dir).output().unwrap())
    };
    let prints = |text: &str| (text.to_string(), String::new(), Some(0));
    let fails = |text: &str, code| (String::new(), text.to_string(), Some(code));
    assert_eq!(tasks(&["add", "buy milk"]), prints(""));
    assert_eq!(tasks(&["add", "--urgent", "sleep"]), prints(""));
    assert_eq!(tasks(&["list"]), prints("1 buy milk\n2 ! sleep\n"));
    assert_eq!(tasks(&["done", "1"]), prints("done: buy milk\n"));
    assert_eq!(tasks(&["list", "milk"]), prints(""));
    assert_eq!(tasks(&["done", "2"]), fails("there is no task 2\n", 1));
    let missing = "tasks: a command is missing: add, list or done\n";
    assert_eq!(tasks(&[]), fails(missing, 2));
    let usage = "tasks: the argument `text` is missing; usage: tasks add [options] <text>\n";
    assert_eq!(tasks(&["add"]), fails(usage, 2));
}

#[test]
fn the_help_of_an_enum_on_one_line_is_not_that_of_its_first_command() {
    let declaration = "\n// Opens and closes.\nenum Options { Open, Close }";
    let help = description("one-line", declaration);
    assert!(
        help.starts_with("\nOpens and closes.\n\nCommands:\n  open\n  close\n"),
        "{help}"
    );
}

#[test]
fn a_line_of_the_help_holds_80_characters_and_not_81() {
    let (full, long) = ("ä".repeat(39) + " " + &"b".repeat(40), "c".repeat(41));
    let comment = format!(
        "\n// {full} {} {long}\nstruct Options {{\n}}",
        "d".repeat(39)
    );
    let help = description("width", &comment);
    let want = format!("\n{full}\n{}\n{long}\n\nOptions:\n", "d".repeat(39));
    assert!(help.starts_with(&want), "{help}");
}

#[test]
fn values_from_the_command_line_replace_the_default_of_a_list() {
    let (out, err, code) = run(
        &program("list", FOLDERS),
        &["--without", "a", "--without=b"],
    );
    assert_eq!((err.as_str(), code), ("", Some(0)));
    assert!(out.contains("without: [\"a\", \"b\"]"), "{out}");
}
