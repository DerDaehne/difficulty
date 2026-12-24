//! Programs of several files (R16). Each folder of `tests/modules` is one program with the
//! start file `main.dif` and either `main.out` (it runs and prints this) or `expect.txt`
//! (`<id> <path>:<line>:<column> | <hint>` per diagnostic).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use dif::diag::{Diag, Pos};
use dif::{Disk, Memory, Source, Start};

fn cases() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/modules");
    let mut all: Vec<_> = std::fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    all.sort();
    assert!(all.len() >= 30);
    all
}

/// Every file below `dir`, keyed by its path relative to `root`.
fn files_of(root: &Path, dir: &Path, out: &mut HashMap<String, Vec<u8>>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            files_of(root, &p, out);
        } else {
            let key = p.strip_prefix(root).unwrap().to_string_lossy().into_owned();
            out.insert(key, std::fs::read(&p).unwrap());
        }
    }
}

fn memory_of(case: &Path) -> Memory {
    let mut files = HashMap::new();
    files_of(case, case, &mut files);
    Memory(files)
}

fn lines(diags: &[Diag], folder: &str) -> Vec<String> {
    diags
        .iter()
        .map(|d| {
            let file = d.file.strip_prefix(folder).unwrap_or(&d.file);
            let hint = d.hint.as_deref().unwrap_or("").replace(folder, "");
            format!("{} {file}:{}:{} | {hint}", d.id, d.pos.line, d.pos.col)
        })
        .collect()
}

fn check(path: &str, source: &dyn Source) -> Vec<Diag> {
    let bytes = source.read(Path::new(path)).unwrap();
    dif::check_program(&Start::single(path, &bytes), source, false).diags
}

#[test]
fn fixtures_give_their_diagnostics_from_disk_and_from_memory() {
    for case in cases() {
        let want = std::fs::read_to_string(case.join("expect.txt")).unwrap_or_default();
        let want: Vec<&str> = want.lines().collect();
        let folder = format!("{}/", case.display());
        let on_disk = check(&format!("{folder}main.dif"), &Disk);
        assert_eq!(lines(&on_disk, &folder), want, "{} on disk", case.display());
        let in_memory = check("main.dif", &memory_of(&case));
        assert_eq!(lines(&in_memory, ""), want, "{} in memory", case.display());
    }
}

/// A fresh directory holding `files`; removed by the caller.
fn folder_with(files: &[(&str, &str)]) -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let k = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dif-modules-{}-{k}", std::process::id()));
    for (name, text) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

/// `dif <args>` in `cwd`; returns (stdout, stderr, exit code).
fn dif(cwd: &Path, args: &[&str]) -> (String, String, i32) {
    let r = Command::new(env!("CARGO_BIN_EXE_dif"))
        .current_dir(cwd)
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

#[test]
fn valid_fixtures_check_and_run_from_another_working_directory() {
    let elsewhere = folder_with(&[("geo.dif", "not dif"), ("util.dif", "not dif")]);
    let mut ran = 0;
    for case in cases() {
        let Ok(want) = std::fs::read_to_string(case.join("main.out")) else {
            continue;
        };
        ran += 1;
        let main = case.join("main.dif").display().to_string();
        let quiet = (String::new(), String::new(), 0);
        assert_eq!(dif(&elsewhere, &["check", &main]), quiet, "{main}");
        let (out, _, code) = dif(&elsewhere, &["run", &main]);
        assert_eq!((out, code), (want, 0), "{main}");
    }
    assert!(ran >= 4);
    std::fs::remove_dir_all(elsewhere).unwrap();
}

/// Memory that notes what is read.
struct Counting(Memory, Mutex<Vec<String>>);

impl Source for Counting {
    fn identity(&self, path: &Path) -> std::io::Result<PathBuf> {
        self.0.identity(path)
    }

    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        self.1.lock().unwrap().push(path.display().to_string());
        self.0.read(path)
    }
}

#[test]
fn a_module_named_by_several_files_is_read_once_in_load_order() {
    let case = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/modules/diamond");
    let source = Counting(memory_of(&case), Mutex::new(Vec::new()));
    let bytes = source.0.read(Path::new("main.dif")).unwrap();
    let checked = dif::check_program(&Start::single("main.dif", &bytes), &source, false);
    assert_eq!(checked.diags, vec![]);
    let read = source.1.lock().unwrap().clone();
    assert_eq!(read, ["a.dif", "c.dif", "b.dif", "net/http.dif", "log.dif"]);
}

fn memory(files: &[(&str, &str)]) -> Memory {
    let owned = |(k, v): &(&str, &str)| (k.to_string(), v.as_bytes().to_vec());
    Memory(files.iter().map(owned).collect())
}

/// A whole diagnostic without a fix, at `line`, `column` and byte `offset` of `file`.
fn diag(id: &'static str, file: &str, at: (u32, u32, u32), msg: &str, hint: Option<&str>) -> Diag {
    let (line, col, offset) = at;
    let mut d = Diag::new(id, Pos { line, col, offset }, msg);
    d.file = file.into();
    d.hint = hint.map(String::from);
    d
}

#[test]
fn broken_use_lines_are_syntax_errors_at_their_place() {
    let module = "a module name after `use`, found";
    let cases: &[(&str, &str, u32, String, Option<&str>)] = &[
        (
            "use",
            "S1.expected_use",
            4,
            format!("expected {module} end of line"),
            Some("use std.io"),
        ),
        (
            "use std",
            "S1.expected_use",
            5,
            format!("expected {module} `std`"),
            Some("use std.io"),
        ),
        (
            "use .http",
            "S1.expected_use",
            5,
            format!("expected {module} `.`"),
            Some("use std.io"),
        ),
        (
            "use \"x.h\"",
            "S1.expected_use",
            5,
            format!("expected {module} a string"),
            Some("use std.io"),
        ),
        (
            "use std.",
            "S1.expected_name",
            9,
            "expected a name, found end of line".into(),
            None,
        ),
        (
            "use net.",
            "S1.expected_name",
            9,
            "expected a name, found end of line".into(),
            None,
        ),
        (
            "use net..x",
            "S1.expected_name",
            9,
            "expected a name, found `.`".into(),
            None,
        ),
        (
            "use geo as",
            "S1.expected_name",
            11,
            "expected a name, found end of line".into(),
            None,
        ),
        (
            "use net.struct",
            "S1.reserved_name",
            9,
            "`struct` is a reserved word and cannot be a name".into(),
            Some("choose another name"),
        ),
        (
            "use std.io.x",
            "S1.unexpected_token",
            11,
            "unexpected `.`".into(),
            None,
        ),
    ];
    for (line, id, col, msg, hint) in cases {
        let got = dif::check_source(&format!("{line}\n"));
        let found: Vec<_> = got
            .iter()
            .map(|d| (d.id, d.pos.col, d.msg.as_str()))
            .collect();
        if *id == "S1.unexpected_token" {
            assert_eq!(
                (found.len(), found[0].0, found[0].1),
                (1, *id, *col),
                "{line}"
            );
            continue;
        }
        let want = diag(id, "main.dif", (1, *col, col - 1), msg, *hint);
        assert_eq!(got, vec![want], "{line}");
    }
}

#[test]
fn as_is_an_ordinary_name_outside_use() {
    let src = "int as(int as_) {\n\treturn as_\n}\n\nvoid main() {\n\tprint(as(1))\n}\n";
    assert_eq!(dif::check_source(src), vec![]);
    let src = "void main() {\n\tint as = 1\n\tprint(as)\n}\n";
    assert_eq!(dif::check_source(src), vec![]);
}

#[test]
fn load_messages_name_the_module_and_the_file_of_the_use() {
    let hint = |h: &'static str| Some(h);
    let source = memory(&[
        ("main.dif", "use net.a\n"),
        ("net/a.dif", "use net.b\n"),
        ("net/b.dif", "use net.a\nuse gone.x\nuse dir\n"),
        ("dir.dif/x", ""),
    ]);
    let want = vec![
        diag(
            "R16.use_cycle",
            "net/b.dif",
            (1, 5, 4),
            "`use` makes a cycle: main -> net.a -> net.b -> net.a",
            hint("move what both need into a third module"),
        ),
        diag(
            "R16.module_not_found",
            "net/b.dif",
            (2, 5, 14),
            "module `gone.x` not found",
            hint("create gone/x.dif next to main.dif"),
        ),
        diag(
            "R16.module_unreadable",
            "net/b.dif",
            (3, 5, 25),
            "cannot read module `dir`: Is a directory (os error 21)",
            None,
        ),
    ];
    assert_eq!(check("main.dif", &source), want);
}

#[test]
fn a_cycle_of_one_two_or_three_files_is_told_from_the_start_file() {
    let source = memory(&[
        ("a.dif", "use b\n"),
        ("b.dif", "use c\n"),
        ("c.dif", "use a\n"),
        ("s.dif", "use s\n"),
    ]);
    let told = |start: &str| {
        let ds = check(start, &source);
        assert_eq!(ds.len(), 1, "{ds:?}");
        (
            ds[0].file.clone(),
            ds[0].msg.replace("`use` makes a cycle: ", ""),
        )
    };
    assert_eq!(told("a.dif"), ("c.dif".into(), "a -> b -> c -> a".into()));
    assert_eq!(told("b.dif"), ("a.dif".into(), "b -> c -> a -> b".into()));
    assert_eq!(told("s.dif"), ("s.dif".into(), "s -> s".into()));
}

#[test]
fn name_clashes_name_the_earlier_declaration() {
    let source = memory(&[
        ("main.dif", "use geo\n\nint geo() {\n\treturn 1\n}\n"),
        ("geo.dif", ""),
    ]);
    let want = diag(
        "R4.already_declared",
        "main.dif",
        (1, 5, 4),
        "`geo` is already declared at main.dif:3:5",
        Some("give the module another name with `as`"),
    );
    assert_eq!(check("main.dif", &source), vec![want]);
    let source = memory(&[
        ("main.dif", "use net.http\nuse net.http as h\n"),
        ("net/http.dif", ""),
    ]);
    let want = diag(
        "R16.use_twice",
        "main.dif",
        (2, 1, 13),
        "`net.http` is already used",
        Some("remove this line"),
    );
    assert_eq!(check("main.dif", &source), vec![want]);
}

#[test]
fn hints_to_put_into_the_code_write_the_alias() {
    let src = "use std.io as sio\n\nvoid main() {\n\tstr s = sio.lines()\n\tprint(s)\n}\n";
    let got = dif::check_source(src);
    let hints: Vec<_> = got
        .iter()
        .map(|d| (d.id, d.hint.clone().unwrap_or_default()))
        .collect();
    let want = "for str line in try sio.lines() { … }".to_string();
    assert_eq!(hints, [("R11.io_lines_outside_for", want)]);
}

#[test]
fn errors_of_a_module_carry_its_path_in_text_and_json() {
    let dir = folder_with(&[
        ("p/main.dif", "use net.http\n\nvoid main() {\n}\n"),
        ("p/net/http.dif", "int one() {\n\treturn \"1\"\n}\n"),
    ]);
    let (out, err, code) = dif(&dir, &["check", "p/main.dif"]);
    assert_eq!((out.as_str(), code), ("", 1));
    assert_eq!(
        err,
        "p/net/http.dif:2:9: error[R8]: expected int, found str\n"
    );
    let (out, _, _) = dif(&dir, &["check", "--json", "./p/main.dif"]);
    assert!(
        out.contains("\"file\":\"./p/net/http.dif\",\"line\":2,\"col\":9,\"offset\":20,"),
        "{out}"
    );
    for (command, want) in [("run", 1), ("build", 1), ("test", 2), ("fix", 1)] {
        let (_, err, code) = dif(&dir, &[command, "p/main.dif"]);
        assert_eq!(code, want, "{command}: {err}");
        assert!(
            err.starts_with("p/net/http.dif:2:9: error[R8]"),
            "{command}: {err}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_invalid_utf8_module_is_reported_under_its_path() {
    let mut source = memory(&[("main.dif", "use m.bad\n")]);
    source.0.insert("m/bad.dif".into(), vec![b'x', 0xff]);
    let got = check("main.dif", &source);
    let found: Vec<_> = got.iter().map(|d| (d.id, &*d.file, d.pos.offset)).collect();
    assert_eq!(found, [("L1.invalid_utf8", "m/bad.dif", 1)]);
}

#[test]
fn hints_come_from_every_file_of_an_error_free_program() {
    let old = "enum E {\n\tA(int n)\n}\n\nint f(E e) {\n\tswitch e {\n\tcase E.A(int n):\n\t\treturn n\n\t}\n}\n";
    let source = memory(&[("main.dif", "use m\n"), ("m.dif", old)]);
    let bytes = b"use m\n";
    let got = dif::check_program(&Start::single("main.dif", bytes), &source, true).diags;
    let found: Vec<_> = got.iter().map(|d| (d.id, &*d.file, d.pos.line)).collect();
    assert_eq!(found, [("H2.pattern_type", "m.dif", 7)]);
}

#[test]
fn test_runs_only_the_tests_of_the_start_file() {
    let dir = folder_with(&[
        ("main.dif", "use m\n\ntest \"main\" {\n\texpect(true)\n}\n"),
        ("m.dif", "test \"module\" {\n\texpect(false)\n}\n"),
    ]);
    let (out, err, code) = dif(&dir, &["test", "main.dif", "--all"]);
    let want = "ok   main.dif:3 test \"main\"\ntest result: 1 passed, 0 failed\n";
    assert_eq!((out.as_str(), err.as_str(), code), (want, "", 0));
    std::fs::remove_dir_all(dir).unwrap();
}

const HTTP: &str = "use log\n\ntest \"http\" {\n\texpect(true)\n}\n";
const LOG: &str = "test \"log\" {\n\texpect(true)\n}\n";

#[test]
fn folder_runs_resolve_from_the_folder_given() {
    let dir = folder_with(&[("proj/net/http.dif", HTTP), ("proj/log.dif", LOG)]);
    let proj = dir.join("proj");
    // `log.dif` is a start file and a module of `net/http.dif`: its test runs once
    for (cwd, args, prefix) in [
        (&proj, vec!["test"], ""),
        (&proj, vec!["test", "."], ""),
        (&dir, vec!["test", "proj"], "proj/"),
        (&dir, vec!["test", "./proj/"], "proj/"),
    ] {
        let (out, err, code) = dif(cwd, &[&args[..], &["--all"]].concat());
        let want = format!(
            "ok   {prefix}log.dif:1 test \"log\"\nok   {prefix}net/http.dif:3 test \"http\"\n\
             test result: 2 passed, 0 failed\n"
        );
        assert_eq!((out, err, code), (want, String::new(), 0), "{args:?}");
    }
    let quiet = (String::new(), String::new(), 0);
    assert_eq!(dif(&proj, &["fix", "."]), quiet);
    assert_eq!(dif(&dir, &["fix", "proj"]), quiet);
    // a single file is its own base
    let (_, err, code) = dif(&proj, &["test", "net/http.dif"]);
    let want = "net/http.dif:1:5: error[R16]: module `log` not found\n  hint: create log.dif next to http.dif\n";
    assert_eq!((err.as_str(), code), (want, 2));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_cycle_through_the_start_file_of_a_folder_run_is_said_once() {
    let dir = folder_with(&[
        ("proj/net/a.dif", "use net.b\n"),
        ("proj/net/b.dif", "use net.a\n"),
    ]);
    let (_, err, code) = dif(&dir, &["test", "proj"]);
    let want = "proj/net/b.dif:1:5: error[R16]: `use` makes a cycle: net.a -> net.b -> net.a\n\
                \x20 hint: move what both need into a third module\n";
    assert_eq!((err.as_str(), code), (want, 2));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_folder_run_says_each_message_and_each_cycle_once() {
    let dir = folder_with(&[
        ("main.dif", "use net.a\nuse broken\n"),
        ("other.dif", "use broken\nuse gone\n"),
        ("broken.dif", "int f() {\n\treturn 1;\n}\nvar\n"),
        ("net/a.dif", "use net.b\n"),
        ("net/b.dif", "use net.a\nuse gone\n"),
    ]);
    for command in ["test", "fix"] {
        let (_, err, code) = dif(&dir, &[command, "."]);
        assert_eq!(
            code,
            if command == "test" { 2 } else { 1 },
            "{command}: {err}"
        );
        let heads: Vec<&str> = err.lines().filter(|l| !l.starts_with("  ")).collect();
        let mut unique = heads.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(heads.len(), unique.len(), "{command}: {err}");
        assert_eq!(err.matches("makes a cycle").count(), 1, "{command}: {err}");
        assert!(
            err.contains("makes a cycle: main -> net.a -> net.b -> net.a"),
            "{command}: {err}"
        );
        assert!(err.contains("hint: create gone.dif\n"), "{command}: {err}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn fix_writes_only_the_file_named_and_never_moves_a_fix_to_another() {
    // the same text in both, so a fix of the module would fit the start file at the same place
    let dir = folder_with(&[
        ("main.dif", "use m\n\nvoid main() {\n}\n"),
        ("m.dif", "use x\n\nint f() {\n\treturn 1;\n}\n"),
        ("x.dif", ""),
    ]);
    let (out, err, code) = dif(&dir, &["fix", "main.dif"]);
    assert_eq!((out.as_str(), code), ("", 1), "{err}");
    assert!(err.starts_with("m.dif:4:10: error[L3]"), "{err}");
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
    assert_eq!(read("main.dif"), "use m\n\nvoid main() {\n}\n");
    assert_eq!(read("m.dif"), "use x\n\nint f() {\n\treturn 1;\n}\n");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn fix_of_a_folder_writes_every_file_and_then_reports_the_end_state() {
    // `a.dif` comes first and its second fix needs `z.dif` without syntax errors: `a.dif` is
    // written twice and shown once, against its first content
    let dir = folder_with(&[
        (
            "a.dif",
            "use z\n\nbool more[T](T a, T b) {\n\treturn a > b;\n}\n\nvoid main() {\n\tprint(more(2, 1))\n}\n",
        ),
        ("z.dif", "int f() {\n\treturn 1;\n}\n"),
    ]);
    let (out, err, code) = dif(&dir, &["fix", "."]);
    assert_eq!((err.as_str(), code), ("", 0), "{out}");
    let shown = "a.dif:3
  - bool more[T](T a, T b) {
  - \treturn a > b;
  + bool more[ordered T](T a, T b) {
  + \treturn a > b
fixed 2 in a.dif
z.dif:2
  - \treturn 1;
  + \treturn 1
fixed 1 in z.dif
";
    assert_eq!(out, shown);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn two_paths_to_one_file_are_one_module() {
    let dir = folder_with(&[
        ("main.dif", "use a\nuse b\n"),
        ("two.dif", "use a\nuse c\n"),
        ("c.dif", "use b\n"),
        ("a.dif", "int f() {\n\treturn \"\"\n}\n"),
    ]);
    std::os::unix::fs::symlink("a.dif", dir.join("b.dif")).unwrap();
    let (_, err, _) = dif(&dir, &["check", "main.dif"]);
    let twice = "main.dif:2:1: error[R16]: `b` is already used\n  hint: `b` is the same file as `a`: remove this line\n";
    assert!(err.starts_with(twice), "{err}");
    let (_, err, _) = dif(&dir, &["check", "two.dif"]);
    assert_eq!(err, "a.dif:2:9: error[R8]: expected int, found str\n");
    // the start file under another name is still the start file
    std::os::unix::fs::symlink("s.dif", dir.join("again.dif")).unwrap();
    std::fs::write(dir.join("s.dif"), "use again\n").unwrap();
    let (_, err, code) = dif(&dir, &["check", "s.dif"]);
    assert!(err.contains("makes a cycle: s -> s"), "{code} {err}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn odd_files_end_in_a_message() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder_with(&[
        ("main.dif", "use locked\nuse pipe\nuse loop\n"),
        ("locked.dif", ""),
    ]);
    let locked = dir.join("locked.dif");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    let made = Command::new("mkfifo")
        .arg(dir.join("pipe.dif"))
        .status()
        .unwrap();
    assert!(made.success());
    std::os::unix::fs::symlink("loop.dif", dir.join("loop.dif")).unwrap();
    let got = check(&dir.join("main.dif").display().to_string(), &Disk);
    let found: Vec<_> = got.iter().map(|d| (d.id, d.pos.line)).collect();
    let unreadable = "R16.module_unreadable";
    let mut want = vec![(unreadable, 2), (unreadable, 3)];
    if std::fs::read(&locked).is_err() {
        want.insert(0, (unreadable, 1));
    }
    assert_eq!(found, want, "{got:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_long_chain_of_modules_loads() {
    let mut files: HashMap<String, Vec<u8>> = (0..5000)
        .map(|i| {
            (
                format!("m{i}.dif"),
                format!("use m{}\n", i + 1).into_bytes(),
            )
        })
        .collect();
    files.insert("m5000.dif".into(), Vec::new());
    assert_eq!(check("m0.dif", &Memory(files)), vec![]);
}

#[test]
fn a_variant_of_a_module_without_payload_is_the_value_behind_or() {
    let dir = folder_with(&[
        ("util.dif", "pub enum Bad {\n\tMissing\n}\n"),
        (
            "main.dif",
            "use util\n\nint!util.Bad f(?int x) {\n\treturn try x or util.Bad.Missing\n}\n\n\
             void main() {\n\tprint(f(none))\n}\n",
        ),
    ]);
    let (out, err, code) = dif(&dir, &["run", "main.dif"]);
    assert_eq!((out.as_str(), code), ("err(Bad.Missing)\n", 0), "{err}");
}
