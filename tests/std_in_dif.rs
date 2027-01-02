//! Functions of the standard library that are written in difficulty (`std/*.dif`): a program sees no
//! difference to the built-in ones next to them.

use std::io::Result;
use std::path::{Path, PathBuf};
use std::process::Command;

use dif::{Disk, Memory, Source, Start};

mod dif_command;
mod in_parts;

/// A program whose `std.io` has the functions of `std`.
struct Library {
    std: &'static str,
    modules: Memory,
}

impl Source for Library {
    fn identity(&self, path: &Path) -> Result<PathBuf> {
        self.modules.identity(path)
    }

    fn read(&self, path: &Path) -> Result<Vec<u8>> {
        self.modules.read(path)
    }

    fn standard(&self, module: &str) -> Option<&str> {
        match module {
            "io" => Some(self.std),
            "os" => Some(STD_OS),
            _ => None,
        }
    }
}

const STD: &str = "use std.io

pub int fourth([]int xs) {
	return pick(xs, 3)
}

int pick([]int xs, int i) {
	return xs[i]
}

pub int fourth_of(int([]int) f, []int xs) {
	int n = f(xs)
	return n + pick(xs, 3)
}

pub int fourth_later([]int xs) {
	int() f = () { return xs[3] }
	return f()
}

pub int first([]int xs) {
	return xs[0]
}

pub int unused() {
	return only_for_unused()
}

int only_for_unused() {
	return 1
}
";

/// A file of the library that calls a function of another one.
const STD_OS: &str = "use std.io

pub int far([]int xs) {
	return 1 + io.fourth(xs)
}
";

const OWN: &str = "use std.io as sio

pub int fourth([]int xs) {
	return sio.fourth(xs)
}
";

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("dif-std-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn file(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// `dif <args>` in the folder: stdout, stderr and exit code.
    fn dif(&self, args: &[&str]) -> (String, String, Option<i32>) {
        let mut dif = dif_command::dif();
        output(dif.current_dir(&self.0).args(args))
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn output(command: &mut Command) -> (String, String, Option<i32>) {
    let r = command.output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (text(&r.stdout), text(&r.stderr), r.status.code())
}

fn library() -> Library {
    let mut modules = Memory::default();
    modules.0.insert("own.dif".into(), OWN.into());
    Library { std: STD, modules }
}

/// What a program prints on stderr when it is compiled as one file and in parts.
fn stderr_of(name: &str, src: &str) -> String {
    let start = Start::single("main.dif", src.as_bytes());
    let code = dif::program_code(&start, &library()).unwrap_or_else(|c| panic!("{name}: {c:#?}"));
    let dir = Dir::new(name);
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let runtime = in_parts::runtime(&cc, &["-O1"], &dir.0);
    let run = |parts: &[String]| {
        let program = in_parts::build(&cc, &["-O1"], parts, &runtime, &dir.0);
        let (_, err, exit) = output(&mut Command::new(program));
        assert_eq!(exit, Some(2), "{name}: {err}");
        err
    };
    let whole = run(&[code.whole()]);
    let parts = code.parts(16);
    assert!(parts.len() > 1, "{name}");
    assert_eq!(run(&parts), whole, "{name}");
    whole
}

#[test]
fn an_abort_in_the_library_names_the_line_of_the_caller() {
    let out_of_bounds = "panic: index 3 out of bounds for length 1";
    for (name, call, place) in [
        ("direct", "print(io.fourth([7]))", "main.dif:13:11"),
        (
            "second_call",
            "print(io.first([7]))\n\tprint(io.fourth([7]))",
            "main.dif:14:11",
        ),
        ("from_a_module", "print(own.fourth([7]))", "own.dif:4:13"),
        (
            "in_a_literal",
            "print(io.fourth_later([7]))",
            "main.dif:13:11",
        ),
        (
            "inner_of_two",
            "print(io.first([io.fourth([7])]))",
            "main.dif:13:21",
        ),
        (
            "outer_of_two",
            "print(io.fourth([io.first([7])]))",
            "main.dif:13:11",
        ),
        (
            "after_a_callback",
            "print(io.fourth_of(calls, [7]))",
            "main.dif:13:11",
        ),
        (
            "after_a_left_callback",
            "print(io.fourth_of(leaves, [7]))",
            "main.dif:13:11",
        ),
        ("through_two_files", "print(os.far([7]))", "main.dif:13:11"),
        (
            "in_the_program",
            "[]int ys = [7]\n\tprint(ys[io.first([3])])",
            "main.dif:14:10",
        ),
    ] {
        let src = format!(
            "use std.io\nuse std.os\nuse own\n\nint calls([]int xs) {{ return io.first(xs) }}\n\n?int leave([]int xs) {{\n\t_ = io.first([try xs.slice(0, 0).first()])\n\treturn 1\n}}\nint leaves([]int xs) {{ return leave(xs) ?? 0 }}\nvoid main() {{\n\t{call}\n\t_ = own.fourth([1, 2, 3, 4])\n}}\n"
        );
        let err = stderr_of(name, &src);
        assert_eq!(err, format!("{out_of_bounds} ({place})\n"), "{name}");
    }
}

#[test]
fn only_the_needed_functions_of_the_library_come_into_the_program() {
    let c = |src: &str| {
        let start = Start::single("main.dif", src.as_bytes());
        dif::program_code(&start, &library()).unwrap().whole()
    };
    let used = c("use std.io as sio\n\nvoid main() {\n\tprint(\"{sio.fourth([1])}\")\n}\n");
    assert!(used.contains("d3std2io_fourth(") && used.contains("d3std2io_pick("));
    assert!(!used.contains("d3std2io_first(") && !used.contains("unused("));
    let through_os = c("use std.os\n\nvoid main() {\n\tprint(os.far([1]))\n}\n");
    assert!(through_os.contains("_far(") && through_os.contains("_fourth("));
    // the name alone is no call: comment, text, a function and a field of the program
    let own = "use std.io\n\nstruct S {\n\tint fourth\n}\n\nstruct T {\n\tS io\n}\n\n// io.fourth\nint first() {\n\treturn T{io: S{fourth: 1}}.io.fourth\n}\n\nvoid main() {\n\tprint(\"io.fourth {first()}\")\n}\n";
    let start = Start::single("main.dif", own.as_bytes());
    let without = dif::compile_program(
        &start,
        &Library {
            std: "",
            ..library()
        },
    )
    .unwrap();
    assert_eq!(c(own), without);
    assert!(!without.contains("dif_caller"));
}

const PROGRAM: &str = "use std.io
use std.os
use own

void|io.Err main() {
	str path = os.args()[0]
	try io.write_lines(path, [\"a\", \"\", \"c\"])
	print(try io.read_lines(path))
	print(own.count(path))
	print(try io.read_lines(\"{path}.missing\"))
}
";
const COUNT: &str = "use std.io as sio

pub int count(str path) {
	[]str lines = sio.read_lines(path) ?? []
	return lines.len()
}

test \"no file\" {
	assert(count(\"missing.txt\") == 0)
}
";

#[test]
fn built_in_and_written_functions_of_one_module_work_side_by_side() {
    let dir = Dir::new("side_by_side");
    dir.file("main.dif", PROGRAM);
    dir.file("own.dif", COUNT);
    let expected = (
        "[\"a\", \"\", \"c\"]\n3\n".to_string(),
        "error: l.txt.missing was not found: no such file or folder\n".to_string(),
        Some(1),
    );
    assert_eq!(dir.dif(&["run", "main.dif", "l.txt"]), expected);
    // a file at the path of the library is never read
    dir.file("std/io.dif", "pub int read_lines() { return 1 }\n");
    assert_eq!(dir.dif(&["run", "main.dif", "l.txt"]), expected);
}

#[test]
fn folder_runs_never_name_or_write_the_library() {
    let dir = Dir::new("folder");
    dir.file("main.dif", PROGRAM);
    dir.file("own.dif", COUNT);
    let ok = |args: &[&str]| {
        let (out, err, exit) = dir.dif(args);
        assert_eq!(exit, Some(0), "{args:?}: {out}{err}");
        assert!(
            !format!("{out}{err}").contains("std"),
            "{args:?}: {out}{err}"
        );
        out + &err
    };
    assert!(ok(&["test", "."]).contains("1 passed"));
    ok(&["fix", "--hints", "."]);
    ok(&["fmt", "."]);
    let mut files: Vec<_> = std::fs::read_dir(&dir.0)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    files.sort();
    assert_eq!(files, ["main.dif", "own.dif"]);
    assert_eq!(
        std::fs::read_to_string(dir.0.join("main.dif")).unwrap(),
        PROGRAM
    );
}

#[test]
fn messages_at_a_call_are_those_of_a_built_in_function() {
    for (line, id, message, hint) in [
        ("io.read_lines(p)", "R13.unused_result", "result of `io.read_lines(p)` is never used", Some("use it with try, ?? or switch, or discard it explicitly with `_ = io.read_lines(p)`")),
        ("_ = io.read_lines(3)", "R8.type_mismatch", "expected str, found int", None),
        ("_ = io.read_lines()", "R8.arg_count", "`io.read_lines` takes 1 argument, found 0", None),
        ("[]str a = io.read_lines(p)", "R8.type_mismatch", "expected []str, found []str|io.Err", Some("a value may be missing: io.read_lines(p) ?? …, or switch")),
        ("_ = io.read_linez(p)", "R4.no_function", "`io` has no function `read_linez`", Some("did you mean read_line?")),
        ("_ = io.reed_lines(p)", "R4.no_function", "`io` has no function `reed_lines`", Some("did you mean read_lines?")),
    ] {
        let src = format!("use std.io\n\nvoid main() {{\n\tstr p = \"x\"\n\t{line}\n\tprint(io.read_lines(p) ?? [])\n}}\n");
        let diags = dif::check_source(&src);
        let [d] = diags.as_slice() else { panic!("{line}: {diags:#?}") };
        assert_eq!((d.id, d.msg.as_str(), d.hint.as_deref()), (id, message, hint), "{line}");
        assert_eq!((&*d.file, d.pos.line), ("main.dif", 5), "{line}");
    }
}

#[test]
fn what_a_function_of_the_library_does_decides_whether_a_call_may_stand_alone() {
    let std = "pub void say() {\n\tprint(1)\n}\n\npub int one() {\n\treturn hidden()\n}\n\npub void nothing() {\n}\n\nint hidden() {\n\treturn 1\n}\n";
    let library = Library { std, ..library() };
    let diags = |body: &str| {
        let src = format!(
            "use std.io\n\nvoid quiet() {{\n\t{body}\n}}\n\nvoid main() {{\n\tquiet()\n}}\n"
        );
        let start = Start::single("main.dif", src.as_bytes());
        let diags = dif::check_program(&start, &library, false).diags;
        diags.iter().map(|d| (d.id, d.pos.line)).collect::<Vec<_>>()
    };
    assert_eq!(diags("io.say()"), []);
    assert_eq!(
        diags("io.one()"),
        [("R13.unused_result", 4), ("R13.no_effect", 8)]
    );
    assert_eq!(
        diags("io.nothing()"),
        [("R13.no_effect", 4), ("R13.no_effect", 8)]
    );
    assert_eq!(
        diags("print(io.one() + io.hidden())"),
        [("R4.no_function", 4)]
    );
}

#[test]
fn a_hint_about_the_library_is_not_shown() {
    let std = "pub int size([]int xs) {\n\txs.push(0)\n\treturn xs.len()\n}\n";
    assert_eq!(dif::check_hints("std.dif", std.as_bytes()).len(), 1);
    let library = Library { std, ..library() };
    let src = "use std.io\n\nvoid main() {\n\tprint(io.size([1]))\n}\n";
    let start = Start::single("main.dif", src.as_bytes());
    assert_eq!(dif::check_program(&start, &library, true).diags, []);
}

/// The real library, with a function for a secret in `std.math` and `std.time`.
struct WithSecret(Memory, String);

impl Source for WithSecret {
    fn identity(&self, path: &Path) -> Result<PathBuf> {
        self.0.identity(path)
    }

    fn read(&self, path: &Path) -> Result<Vec<u8>> {
        self.0.read(path)
    }

    fn standard(&self, module: &str) -> Option<&str> {
        match module {
            "math" | "time" => Some(&self.1),
            _ => Disk.standard(module),
        }
    }
}

#[test]
fn a_secret_stays_hidden_inside_of_other_modules_of_the_library() {
    let text = "use std.secret\n\npub str send(secret.Text key) {\n\tassert(key.plain != \"stop\")\n\treturn \"{key} {[key]} {key.plain.len()}\"\n}\n";
    let source = WithSecret(Memory::default(), text.into());
    let main = "use std.math\nuse std.secret as s\nuse std.time\n\nvoid main() {\n\tprint(math.send(s.Text{plain: \"abcde\"}))\n\tprint(time.send(s.Text{plain: \"abc\"}))\n\tprint(math.send(s.Text{plain: \"stop\"}))\n}\n";
    let start = Start::single("main.dif", main.as_bytes());
    let code = dif::program_code(&start, &source).unwrap_or_else(|c| panic!("{c:#?}"));
    let dir = Dir::new("secret");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let runtime = in_parts::runtime(&cc, &["-O1"], &dir.0);
    let program = in_parts::build(&cc, &["-O1"], &[code.whole()], &runtime, &dir.0);
    let (out, err, code) = output(&mut Command::new(program));
    assert_eq!(
        (out.as_str(), code),
        ("*** [***] 5\n*** [***] 3\n", Some(2)),
        "{err}"
    );
    assert!(err.ends_with("    key.plain = ***\n"), "{err}");
}
