//! `io.write_file` and `io.write_lines` replace a file whole or not at all (spec §4.6): the built
//! program runs under a shell that sets limits, umask and redirections.

use std::fs;
use std::os::unix::fs::{symlink, FileTypeExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

/// `w <file|lines> <path> <text>`, then prints `after`.
const PROGRAM: &str = r#"use std.io
use std.os

void!io.IoErr main() {
	[]str args = os.args()
	if args[0] == "lines" {
		try io.write_lines(args[1], [args[2]])
	} else {
		try io.write_file(args[1], args[2])
	}
	print("after")
}
"#;

fn program() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let dir = fresh_dir("write-file-program");
        fs::write(dir.join("w.dif"), PROGRAM).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_dif"))
            .args(["build", "w.dif", "-o", "w"])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        dir.join("w")
    })
}

fn fresh_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if dir.exists() {
        set_mode(&dir, 0o755); // a failed run may have left it read-only
        fs::remove_dir_all(&dir).unwrap();
    }
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs `script` in `dir`; `$W` is the built program.
fn sh(dir: &Path, script: &str) -> Output {
    Command::new("sh")
        .args(["-c", script])
        .env("W", program())
        .current_dir(dir)
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn assert_ok(out: &Output) {
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
}

fn assert_io_error(out: &Output, error: &str) {
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert_eq!(text(&out.stderr), format!("error: IoErr.{error}\n"));
}

fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

/// Root ignores file modes; the tests about refused access mean nothing then.
fn ignores_modes(dir: &Path) -> bool {
    let probe = dir.join("probe");
    fs::write(&probe, "").unwrap();
    set_mode(&probe, 0o400);
    let ignored = fs::OpenOptions::new().write(true).open(&probe).is_ok();
    fs::remove_file(&probe).unwrap();
    if ignored {
        eprintln!("skipped: this user may write read-only files");
    }
    ignored
}

#[test]
fn test_write_past_the_size_limit_keeps_the_old_content_and_says_why() {
    let dir = fresh_dir("write-file-limit");
    fs::write(dir.join("l.txt"), "old\0content\n").unwrap();
    for trap in ["", "trap '' XFSZ;"] {
        for how in ["file", "lines"] {
            let out = sh(&dir, &format!("{trap} ulimit -f 0; \"$W\" {how} l.txt new"));
            assert_io_error(&out, "Other(\"l.txt\", \"File too large\")");
            assert_eq!(read(&dir.join("l.txt")), "old\0content\n");
            assert_eq!(names(&dir), ["l.txt"]);
        }
    }
    let out = sh(&dir, "ulimit -f 0; \"$W\" file new.txt new");
    assert_io_error(&out, "Other(\"new.txt\", \"File too large\")");
    assert_eq!(names(&dir), ["l.txt"]);
}

#[test]
fn test_full_device_is_reported_with_its_reason() {
    let dir = fresh_dir("write-file-full");
    let out = sh(&dir, "\"$W\" file /dev/full new");
    assert_io_error(&out, "Other(\"/dev/full\", \"No space left on device\")");
}

#[test]
fn test_size_limit_ends_later_output_as_before_the_write() {
    let dir = fresh_dir("write-file-signal");
    // the program inherits the default SIGXFSZ, so its own print past the limit must end it
    let out = sh(
        &dir,
        "printf 123456 > full; ulimit -f 0; \"$W\" file /dev/null x >> full; echo $?",
    );
    assert_eq!(
        text(&out.stdout),
        format!("{}\n", 128 + 25),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn test_replaced_file_keeps_its_mode_and_a_new_one_follows_the_umask() {
    let dir = fresh_dir("write-file-mode");
    for old in [0o600, 0o640, 0o664] {
        let file = dir.join(format!("f{old:o}"));
        fs::write(&file, "old").unwrap();
        set_mode(&file, old);
        assert_ok(&sh(&dir, &format!("umask 077; \"$W\" file f{old:o} new")));
        assert_eq!((mode(&file), read(&file).as_str()), (old, "new"));
    }
    assert_ok(&sh(&dir, "umask 027; \"$W\" file new new"));
    assert_eq!(mode(&dir.join("new")), 0o640);
}

#[test]
fn test_read_only_file_is_refused_and_kept() {
    let dir = fresh_dir("write-file-read-only");
    if ignores_modes(&dir) {
        return;
    }
    fs::write(dir.join("f"), "old").unwrap();
    set_mode(&dir.join("f"), 0o444);
    assert_io_error(&sh(&dir, "\"$W\" file f new"), "NoPermission(\"f\")");
    assert_eq!(read(&dir.join("f")), "old");
    assert_eq!(names(&dir), ["f"]);
}

#[test]
fn test_file_in_a_read_only_folder_is_refused_and_kept() {
    let dir = fresh_dir("write-file-read-only-dir");
    if ignores_modes(&dir) {
        return;
    }
    fs::write(dir.join("f"), "old").unwrap();
    set_mode(&dir, 0o555);
    let out = sh(&dir, "\"$W\" file f new");
    set_mode(&dir, 0o755);
    assert_io_error(&out, "NoPermission(\"f\")");
    assert_eq!(read(&dir.join("f")), "old");
    assert_eq!(names(&dir), ["f"]);
}

#[test]
fn test_name_of_255_bytes_can_be_written() {
    let dir = fresh_dir("write-file-long-name");
    let name = "n".repeat(255);
    assert_ok(&sh(
        &dir,
        &format!("\"$W\" file {name} new && \"$W\" file {name} newer"),
    ));
    assert_eq!(read(&dir.join(&name)), "newer");
    assert_eq!(names(&dir), [name]);
}

#[test]
fn test_existing_temporary_file_is_left_alone() {
    let dir = fresh_dir("write-file-taken-name");
    // exec keeps the pid, so this is the very name the program tries first
    let out = sh(&dir, "echo mine > .dif-tmp.$$.0; exec \"$W\" file f new");
    assert_ok(&out);
    let left = names(&dir);
    assert_eq!(left.len(), 2, "{left:?}");
    assert_eq!(read(&dir.join(&left[0])), "mine\n");
    assert_eq!(read(&dir.join("f")), "new");
}

#[test]
fn test_symbolic_links_stay_and_their_target_is_written() {
    let dir = fresh_dir("write-file-links");
    fs::create_dir(dir.join("sub")).unwrap();
    fs::write(dir.join("sub/target"), "old").unwrap();
    symlink("target", dir.join("sub/relative")).unwrap();
    symlink("sub/relative", dir.join("chain")).unwrap();
    symlink(dir.join("sub/missing"), dir.join("dangling")).unwrap();
    assert_ok(&sh(
        &dir,
        "\"$W\" file chain new && \"$W\" file dangling made",
    ));
    assert_eq!(read(&dir.join("sub/target")), "new");
    assert_eq!(read(&dir.join("sub/missing")), "made");
    for link in ["chain", "sub/relative", "dangling"] {
        assert!(
            fs::symlink_metadata(dir.join(link)).unwrap().is_symlink(),
            "{link}"
        );
    }
    assert_eq!(names(&dir.join("sub")), ["missing", "relative", "target"]);
}

#[test]
fn test_other_name_of_a_hard_link_keeps_the_old_content() {
    let dir = fresh_dir("write-file-hard-link");
    fs::write(dir.join("a"), "old").unwrap();
    fs::hard_link(dir.join("a"), dir.join("b")).unwrap();
    assert_ok(&sh(&dir, "\"$W\" file a new"));
    assert_eq!(
        (read(&dir.join("a")), read(&dir.join("b"))),
        ("new".into(), "old".into())
    );
}

#[test]
fn test_standard_output_is_written_directly_and_later_prints_arrive() {
    let dir = fresh_dir("write-file-stdout");
    let piped = sh(&dir, "\"$W\" file /dev/stdout first");
    assert_ok(&piped);
    assert_eq!(text(&piped.stdout), "firstafter\n");
    assert_ok(&sh(&dir, "\"$W\" file /dev/stdout x > out"));
    assert_eq!(read(&dir.join("out")), "after\n");
    assert_eq!(names(&dir), ["out"]);
}

#[test]
fn test_pipe_and_device_are_written_directly() {
    let dir = fresh_dir("write-file-special");
    let out = sh(&dir, "mkfifo pipe; timeout 20 cat pipe > got & timeout 20 \"$W\" file pipe through; s=$?; wait; exit $s");
    assert_ok(&out);
    assert_eq!(read(&dir.join("got")), "through");
    assert!(fs::symlink_metadata(dir.join("pipe"))
        .unwrap()
        .file_type()
        .is_fifo());
    assert_ok(&sh(&dir, "\"$W\" file /dev/null gone"));
    assert!(fs::metadata("/dev/null")
        .unwrap()
        .file_type()
        .is_char_device());
}

#[test]
fn test_folder_and_trailing_slash_are_refused_without_leftovers() {
    let dir = fresh_dir("write-file-folder");
    fs::create_dir(dir.join("d")).unwrap();
    for path in ["d", "d/", "f/"] {
        let out = sh(&dir, &format!("\"$W\" file {path} new"));
        assert_io_error(&out, &format!("Other(\"{path}\", \"Is a directory\")"));
    }
    assert_eq!(names(&dir), ["d"]);
}
