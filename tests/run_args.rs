//! `dif run <file> [args]` hands everything behind the file to the program (spec §0.4, §4.6).

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

mod dif_command;

const PROGRAM: &str = "use std.os\n\nvoid main() {\n\tprint(os.args())\n}\n";

/// A folder with `main.dif` and its built program `built`.
fn built(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.dif"), PROGRAM).unwrap();
    let out = run(
        dif_command::dif(),
        &dir,
        &["build", "main.dif", "-o", "built"],
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    dir
}

fn run<S: AsRef<OsStr>>(mut command: Command, dir: &Path, args: &[S]) -> Output {
    command.args(args).current_dir(dir).output().unwrap()
}

/// Runs both ways with `args`, expects the same outcome and returns it.
fn same_as_built(dir: &Path, args: &[&[u8]]) -> Output {
    let args: Vec<&OsStr> = args.iter().map(|a| OsStr::from_bytes(a)).collect();
    let direct = run(Command::new(dir.join("built")), dir, &args);
    let through_dif = [&[OsStr::new("run"), OsStr::new("main.dif")], &args[..]].concat();
    let out = run(dif_command::dif(), dir, &through_dif);
    assert_eq!(
        (out.status.code(), &out.stdout, &out.stderr),
        (direct.status.code(), &direct.stdout, &direct.stderr)
    );
    out
}

#[test]
fn run_passes_every_argument_unchanged_and_in_order() {
    let dir = built("run-args-plain");
    let out = same_as_built(&dir, &[b"a", b"b c", b""]);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "[\"a\", \"b c\", \"\"]\n"
    );
    let out = same_as_built(&dir, &[b"-x", b"--json", b"--", b"--x", b"main.dif"]);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "[\"-x\", \"--json\", \"--\", \"--x\", \"main.dif\"]\n"
    );
}

#[test]
fn run_leaves_invalid_utf8_to_the_program() {
    let dir = built("run-args-utf8");
    let out = same_as_built(&dir, &[b"ok", b"\xff"]);
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.starts_with("panic: invalid UTF-8 in argument 1 "),
        "{err}"
    );
}

#[test]
fn an_option_before_the_file_is_still_rejected() {
    let dir = built("run-args-option");
    let out = run(dif_command::dif(), &dir, &["run", "--x", "main.dif"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.starts_with("dif: unknown option --x\n"), "{err}");
    assert!(err.contains("dif run <file.dif> [args]"), "{err}");
}
