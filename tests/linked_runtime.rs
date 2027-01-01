//! `dif run` and `dif test` link the runtime that was compiled with `dif`, and compile it along
//! when that object does not fit. `tests/cc/record.sh` stands between `dif` and the C compiler and
//! shows which way was taken.

use std::path::{Path, PathBuf};
use std::process::Command;

mod dif_command;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

/// Two files; the program aborts in the runtime, called from the second one.
const MAIN: &str = "use lib.shelf\n\nvoid main() {\n\tprint(shelf.pick([4, 5], 1))\n\tprint(shelf.pick([4, 5], 2))\n}\n\ntest \"inside\" {\n\texpect(shelf.pick([4, 5], 0) == 4)\n\texpect_panic(\"out of bounds\", () {\n\t\tprint(shelf.pick([4, 5], 7))\n\t})\n}\n\ntest \"outside\" {\n\tprint(shelf.pick([4, 5], 2))\n}\n\ntest \"values\" {\n\t[]str names = [\"a\", \"b\"]\n\tassert(names.len() == 3)\n}\n";
const SHELF: &str = "pub int pick([]int xs, int i) {\n\treturn xs[i]\n}\n";

const RUN: (&str, &str, i32) = (
    "5\n",
    "panic: index 2 out of bounds for length 2 (lib/shelf.dif:2:11)\n",
    2,
);
const TEST: (&str, &str, i32) = (
    "FAIL main.dif:15 test \"outside\"\n    lib/shelf.dif:2:11: panic: index 2 out of bounds for length 2\nFAIL main.dif:19 test \"values\"\n    main.dif:21:2: panic: assertion failed: names.len() == 3\n        names.len() = 2\ntest result: 1 passed, 2 failed\n",
    "",
    1,
);

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Project {
        let dir = std::env::temp_dir().join(format!("dif-linked-{}-{name}", std::process::id()));
        std::fs::create_dir_all(dir.join("lib")).unwrap();
        std::fs::write(dir.join("main.dif"), MAIN).unwrap();
        std::fs::write(dir.join("lib/shelf.dif"), SHELF).unwrap();
        Project(dir)
    }

    /// Runs `dif <args>`; the result and one line per call of the C compiler.
    fn dif(&self, args: &[&str], cc: &str, bad: Option<&Path>) -> ((String, String, i32), String) {
        let log = self.0.join("calls");
        std::fs::write(&log, "").unwrap();
        let r = dif_command::dif()
            .current_dir(&self.0)
            .args(args)
            .env("CC", format!("{ROOT}/tests/cc/record.sh"))
            .env("REAL_CC", cc)
            .env("CC_LOG", &log)
            .env("DIF_PARTS", "1")
            .env("BAD_OBJECT", bad.unwrap_or(Path::new("")))
            .output()
            .unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        let result = (
            text(&r.stdout),
            text(&r.stderr),
            r.status.code().unwrap_or(-1),
        );
        (result, std::fs::read_to_string(log).unwrap())
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn owned(r: (&str, &str, i32)) -> (String, String, i32) {
    (r.0.into(), r.1.into(), r.2)
}

fn compilers() -> Vec<&'static str> {
    let works = |cc: &&str| Command::new(cc).arg("--version").output().is_ok();
    let (found, missing): (Vec<_>, Vec<_>) = ["gcc", "clang", "tcc"].into_iter().partition(works);
    eprintln!("not installed, skipped: {missing:?}");
    assert!(!found.is_empty(), "gcc or clang is needed for these tests");
    found
}

fn links_the_runtime(call: &str) -> bool {
    let (flag, object) = (call.contains(" -DDIF_RT_SHARED "), call.contains(".o "));
    assert_eq!(flag, object, "{call}");
    flag
}

#[test]
fn run_and_test_link_the_compiled_runtime_and_build_does_not() {
    let p = Project::new("ways");
    for cc in compilers() {
        for (command, want) in [("run", RUN), ("test", TEST)] {
            let (got, calls) = p.dif(&[command, "main.dif"], cc, None);
            assert_eq!(got, owned(want), "{cc} {command}");
            assert_eq!(calls.lines().count(), 1, "{cc} {command}: {calls}");
            assert!(links_the_runtime(&calls), "{cc} {command}: {calls}");
        }
        let (got, calls) = p.dif(&["build", "main.dif", "-o", "out"], cc, None);
        assert_eq!(got, owned(("", "", 0)), "{cc} build");
        assert_eq!(calls.lines().count(), 1, "{cc} build: {calls}");
        assert!(!links_the_runtime(&calls), "{cc} build: {calls}");
    }
}

/// An object file made of the C text `source`.
fn object(dir: &Path, name: &str, source: &str) -> PathBuf {
    let (c, o) = (
        dir.join(format!("{name}.c")),
        dir.join(format!("{name}.bad")),
    );
    std::fs::write(&c, source).unwrap();
    let r = Command::new(compilers()[0])
        .args(["-std=c11", "-fPIE", "-c", "-I"])
        .arg(format!("{ROOT}/rt"))
        .arg("-o")
        .arg(&o)
        .arg(&c)
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    o
}

#[test]
fn an_object_that_does_not_fit_is_replaced_without_a_word() {
    let p = Project::new("misfit");
    let garbage = p.0.join("garbage");
    std::fs::write(&garbage, "not an object file\n").unwrap();
    let mut bad = vec![garbage, object(&p.0, "without_functions", "int x;\n")];
    if cfg!(target_env = "gnu") {
        let other_libc = "#define dif_init_glibc dif_init_other\n#include \"dif_rt.c\"\n";
        bad.push(object(&p.0, "of_another_libc", other_libc));
    }
    for file in &bad {
        for (command, want) in [("run", RUN), ("test", TEST)] {
            let what = format!("{command} with {}", file.display());
            let (got, calls) = p.dif(&[command, "main.dif"], compilers()[0], Some(file));
            assert_eq!(got, owned(want), "{what}");
            let ways: Vec<bool> = calls.lines().map(links_the_runtime).collect();
            assert_eq!(ways, [true, false], "{what}: {calls}");
        }
    }
}

/// `show_args.sh` rejects every program and names the arguments of the call: the message shown is
/// the one of the attempt that has only the program to blame.
#[test]
fn the_error_of_the_program_itself_is_shown_not_the_one_of_linking() {
    let p = Project::new("rejected");
    for command in ["run", "test"] {
        let r = dif_command::dif()
            .current_dir(&p.0)
            .args([command, "main.dif"])
            .env("CC", format!("{ROOT}/tests/cc/show_args.sh"))
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&r.stderr);
        assert_eq!(r.status.code(), Some(3), "{command}: {err}");
        assert_eq!(err.matches("-std=c11 ").count(), 1, "{command}: {err}");
        assert!(!err.contains("DIF_RT_SHARED"), "{command}: {err}");
        assert!(
            err.contains("rejected the generated code"),
            "{command}: {err}"
        );
    }
}
