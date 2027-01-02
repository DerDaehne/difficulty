//! `io.write_file`, `io.write_lines` and `io.copy_file` replace a file whole or not at all (spec
//! §4.6): the built program runs under a shell that sets limits, umask and redirections.

use std::fs;
use std::os::unix::fs::{symlink, FileTypeExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

mod dif_command;

/// `w <file|lines> <path> <text> [mode]`, the mode as a decimal number, or `w <copy|replace> <from>
/// <to>`, then prints `after`.
const PROGRAM: &str = r#"use std.io
use std.os

void|io.IoErr main() {
	[]str args = os.args()
	?int mode = if args.len() == 4: args[3].parse_int() else: none
	if args[0] == "lines" {
		try io.write_lines(args[1], [args[2]], mode: mode)
	} else if args[0] == "copy" {
		try io.copy_file(args[1], args[2])
	} else if args[0] == "replace" {
		try io.copy_file(args[1], args[2], replace: true)
	} else {
		try io.write_file(args[1], args[2], mode: mode)
	}
	print("after")
}
"#;

fn program() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let dir = fresh_dir("write-file-program");
        fs::write(dir.join("w.dif"), PROGRAM).unwrap();
        let out = dif_command::dif()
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
    assert_eq!(text(&out.stderr), dif_command::io_error_line(error));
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
fn test_mode_is_exactly_the_given_one_whatever_the_umask_and_the_old_mode_are() {
    let dir = fresh_dir("write-file-mode-given");
    let content = [("file", "new"), ("lines", "new\n")];
    for (how, written) in content {
        for umask in ["000", "022", "077"] {
            for given in [0o600, 0o644, 0o666, 0o751, 0o4711, 0o1777, 0o7777, 0o200] {
                fs::write(dir.join("old"), "old").unwrap();
                set_mode(&dir.join("old"), 0o666);
                for name in ["new", "old"] {
                    let script = format!("umask {umask}; \"$W\" {how} {name} new {given}");
                    assert_ok(&sh(&dir, &script));
                    let file = dir.join(name);
                    assert_eq!(mode(&file), given, "{how} {umask} {name}");
                    set_mode(&file, 0o600);
                    assert_eq!(read(&file), written);
                }
                fs::remove_file(dir.join("new")).unwrap();
            }
        }
    }
    assert_eq!(names(&dir), ["old"]);
}

#[test]
fn test_mode_is_that_of_the_file_behind_a_link() {
    let dir = fresh_dir("write-file-mode-link");
    fs::write(dir.join("target"), "old").unwrap();
    symlink("target", dir.join("link")).unwrap();
    symlink("missing", dir.join("dangling")).unwrap();
    assert_ok(&sh(
        &dir,
        "\"$W\" file link new 384 && \"$W\" file dangling made 384",
    ));
    assert_eq!(read(&dir.join("target")), "new");
    for name in ["target", "missing"] {
        assert_eq!(mode(&dir.join(name)), 0o600, "{name}");
    }
    assert_eq!(names(&dir), ["dangling", "link", "missing", "target"]);
}

#[test]
fn test_failed_write_with_a_mode_changes_neither_content_nor_mode() {
    let dir = fresh_dir("write-file-mode-failure");
    fs::write(dir.join("f"), "old").unwrap();
    set_mode(&dir.join("f"), 0o640);
    let out = sh(&dir, "ulimit -f 0; \"$W\" file f new 384");
    assert_io_error(&out, "Other(\"f\", \"File too large\")");
    for (how, caller) in [("file", "write_file"), ("lines", "write_lines")] {
        for bad in ["-1", "4096", "9223372036854775807", "-9223372036854775808"] {
            let out = sh(&dir, &format!("\"$W\" {how} f new {bad}"));
            assert_eq!(out.status.code(), Some(2));
            let why = format!("panic: {caller}: the mode {bad} is not between 0 and 0o7777 (");
            let said = text(&out.stderr);
            assert!(said.starts_with(&why), "{said}");
        }
    }
    assert_eq!(read(&dir.join("f")), "old");
    assert_eq!(mode(&dir.join("f")), 0o640);
    assert_eq!(names(&dir), ["f"]);
}

#[test]
fn test_pipe_and_device_keep_their_mode() {
    let dir = fresh_dir("write-file-mode-special");
    let script = "mkfifo -m 622 pipe; timeout 20 cat pipe > got & timeout 20 \"$W\" file pipe through 384; s=$?; wait; exit $s";
    assert_ok(&sh(&dir, script));
    assert_eq!(read(&dir.join("got")), "through");
    assert_eq!(mode(&dir.join("pipe")), 0o622);
    assert_ok(&sh(&dir, "\"$W\" file /dev/null gone 384"));
}

/// `written` as the mode of both functions, in a program.
fn with_mode(written: &str) -> String {
    format!("use std.io\n\nconst int OPEN = 644\n\nvoid|io.IoErr main() {{\n\tint n = 644\n\ttry io.write_file(\"a\", \"b\", mode: {written})\n\ttry io.write_lines(\"a\", [], mode: {written})\n\tprint(n + OPEN)\n}}\n")
}

#[test]
fn test_decimal_digits_of_an_octal_mode_are_refused_and_fixed() {
    for (written, right) in [
        ("644", "0o644"),
        ("755", "0o755"),
        ("1777", "0o1777"),
        ("(600)", "(0o600)"),
        ("6_44", "0o644"),
        // also a valid way to say 0o644: nobody can tell, so the program says it
        ("420", "0o420"),
    ] {
        let found = dif::check_source(&with_mode(written));
        let ids: Vec<&str> = found.iter().map(|d| d.id).collect();
        assert_eq!(ids, ["R29.mode_decimal"; 2], "{written}");
        let fixed = dif::fix_source("main.dif", &with_mode(written), true);
        assert_eq!(fixed, (with_mode(right), vec![], 2));
    }
    for right in [
        "0", "7", "0o644", "0x1a4", "0b110", "384", "493", "n", "OPEN", "none", "600 + 0",
    ] {
        let found = dif::check_source(&with_mode(right));
        assert!(found.is_empty(), "{right}: {found:?}");
    }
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

/// A NUL, invalid UTF-8 and an odd size of several read blocks.
fn odd_bytes() -> Vec<u8> {
    let bytes = b"\0\xff\xc3line\r\n".iter().copied();
    bytes.cycle().take(50_021).collect()
}

#[test]
fn test_copy_has_every_byte_of_the_source() {
    let dir = fresh_dir("copy-file-bytes");
    fs::write(dir.join("a"), odd_bytes()).unwrap();
    fs::write(dir.join("empty"), "").unwrap();
    assert_ok(&sh(&dir, "\"$W\" replace a b && \"$W\" replace empty e"));
    assert!(fs::read(dir.join("b")).unwrap() == odd_bytes());
    assert!(fs::read(dir.join("a")).unwrap() == odd_bytes());
    assert_eq!(read(&dir.join("e")), "");
    assert_ok(&sh(&dir, "\"$W\" replace empty b"));
    assert_eq!(read(&dir.join("b")), "");
    assert_eq!(names(&dir), ["a", "b", "e", "empty"]);
}

#[test]
fn test_copy_of_100_mb_needs_less_memory_than_the_file() {
    let dir = fresh_dir("copy-file-large");
    let script = "printf start > a; truncate -s 100000000 a; printf end >> a;
        (ulimit -v 50000; \"$W\" replace a b) && cmp a b; s=$?; rm -f a b; exit $s";
    assert_ok(&sh(&dir, script));
}

/// What `io.copy_file` says about a path where something is already.
fn taken(path: &str) -> String {
    format!("Other(\"{path}\", \"File exists; replace: true overwrites it\")")
}

#[test]
fn test_copy_to_a_new_path_has_bytes_and_mode_of_the_source() {
    let dir = fresh_dir("copy-new");
    fs::create_dir(dir.join("d")).unwrap();
    fs::write(dir.join("a"), odd_bytes()).unwrap();
    set_mode(&dir.join("a"), 0o754);
    symlink("a", dir.join("link")).unwrap();
    let script = "umask 027; \"$W\" copy link b && printf piped | \"$W\" copy /dev/stdin d/p";
    assert_ok(&sh(&dir, script));
    assert!(fs::read(dir.join("b")).unwrap() == odd_bytes());
    assert_eq!(mode(&dir.join("b")), 0o750);
    assert!(!fs::symlink_metadata(dir.join("b")).unwrap().is_symlink());
    assert_eq!(read(&dir.join("d/p")), "piped");
    assert_eq!(names(&dir), ["a", "b", "d", "link"]);
    assert_eq!(names(&dir.join("d")), ["p"]);
}

#[test]
fn test_copy_leaves_whatever_is_at_the_target() {
    let dir = fresh_dir("copy-taken");
    fs::create_dir(dir.join("d")).unwrap();
    for (file, content) in [("a", "new"), ("old", "old"), ("empty", ""), ("same", "new")] {
        fs::write(dir.join(file), content).unwrap();
    }
    symlink("old", dir.join("link")).unwrap();
    symlink("missing", dir.join("dangling")).unwrap();
    symlink("loop", dir.join("loop")).unwrap();
    let before = names(&dir);
    for to in [
        "old",
        "./old",
        "d/../old",
        "empty",
        "same",
        "d",
        "d/",
        "link",
        "dangling",
        "loop",
        "/dev/null",
    ] {
        assert_io_error(&sh(&dir, &format!("\"$W\" copy a {to}")), &taken(to));
        assert_eq!(names(&dir), before, "{to}");
    }
    assert_eq!(read(&dir.join("old")), "old");
    assert_eq!(read(&dir.join("empty")), "");
    assert_eq!(names(&dir.join("d")), [] as [&str; 0]);
    for link in ["link", "dangling", "loop"] {
        let file = fs::symlink_metadata(dir.join(link)).unwrap();
        assert!(file.is_symlink(), "{link}");
    }
    let same = "Other(\"./a\", \"is the same file as the source a\")";
    assert_io_error(&sh(&dir, "\"$W\" copy a ./a"), same);
    assert_io_error(&sh(&dir, "\"$W\" copy gone old"), "NotFound(\"gone\")");
}

#[test]
fn test_copy_that_fails_leaves_nothing() {
    let dir = fresh_dir("copy-new-failure");
    fs::write(dir.join("a"), odd_bytes()).unwrap();
    fs::create_dir(dir.join("d")).unwrap();
    let out = sh(&dir, "ulimit -f 40; \"$W\" copy a new");
    assert_io_error(&out, "Other(\"new\", \"File too large\")");
    for to in ["no-dir/b", "b/", ""] {
        let out = sh(&dir, &format!("\"$W\" copy a '{to}'"));
        assert_io_error(&out, &format!("NotFound(\"{to}\")"));
    }
    assert_io_error(
        &sh(&dir, "\"$W\" copy d new"),
        "Other(\"d\", \"Is a directory\")",
    );
    assert_eq!(names(&dir), ["a", "d"]);
    if ignores_modes(&dir) {
        return;
    }
    set_mode(&dir.join("d"), 0o555);
    let out = sh(&dir, "\"$W\" copy a d/b");
    set_mode(&dir.join("d"), 0o755);
    assert_io_error(&out, "NoPermission(\"d/b\")");
    assert_eq!(names(&dir.join("d")), [] as [&str; 0]);
}

#[test]
fn test_of_two_copies_at_the_same_time_exactly_one_wins() {
    let dir = fresh_dir("copy-race");
    for (file, letter) in [("a", b'a'), ("b", b'b')] {
        fs::write(dir.join(file), vec![letter; 40_000]).unwrap();
    }
    for round in 0..150 {
        let script = "\"$W\" copy a to 2> said-a & one=$!; \"$W\" copy b to 2> said-b; two=$?; wait $one; echo $? $two";
        let codes = text(&sh(&dir, script).stdout).replace("after\n", "");
        let (winner, loser) = match codes.as_str() {
            "0 1\n" => ("a", "said-b"),
            "1 0\n" => ("b", "said-a"),
            _ => panic!("round {round}: {codes}"),
        };
        assert!(fs::read(dir.join("to")).unwrap() == fs::read(dir.join(winner)).unwrap());
        assert_eq!(
            read(&dir.join(loser)),
            dif_command::io_error_line(&taken("to"))
        );
        fs::remove_file(dir.join("to")).unwrap();
        assert_eq!(names(&dir), ["a", "b", "said-a", "said-b"]);
    }
}

#[test]
fn test_unreadable_source_is_named_and_the_target_is_kept() {
    let dir = fresh_dir("copy-file-source");
    fs::write(dir.join("b"), "old").unwrap();
    fs::create_dir(dir.join("d")).unwrap();
    for (from, error) in [
        ("missing", "NotFound(\"missing\")"),
        ("d", "Other(\"d\", \"Is a directory\")"),
        // it opens, and only reading it fails
        (
            "/proc/self/mem",
            "Other(\"/proc/self/mem\", \"Input/output error\")",
        ),
    ] {
        for to in ["b", "new", "/dev/null"] {
            assert_io_error(&sh(&dir, &format!("\"$W\" replace {from} {to}")), error);
            assert_eq!(names(&dir), ["b", "d"]);
        }
    }
    assert_io_error(
        &sh(&dir, "\"$W\" replace missing no-dir/b"),
        "NotFound(\"missing\")",
    );
    assert_eq!(read(&dir.join("b")), "old");
}

#[test]
fn test_source_without_read_access_is_refused() {
    let dir = fresh_dir("copy-file-no-access");
    if ignores_modes(&dir) {
        return;
    }
    fs::write(dir.join("a"), "secret").unwrap();
    set_mode(&dir.join("a"), 0o200);
    assert_io_error(&sh(&dir, "\"$W\" replace a b"), "NoPermission(\"a\")");
    assert_eq!(names(&dir), ["a"]);
}

#[test]
fn test_copy_onto_itself_is_refused_under_every_name() {
    let dir = fresh_dir("copy-file-same");
    fs::write(dir.join("a"), "content").unwrap();
    symlink("a", dir.join("soft")).unwrap();
    symlink("soft", dir.join("chain")).unwrap();
    fs::hard_link(dir.join("a"), dir.join("hard")).unwrap();
    for (from, to) in [
        ("a", "a"),
        ("a", "./a"),
        ("a", "chain"),
        ("soft", "a"),
        ("a", "hard"),
        ("hard", "soft"),
    ] {
        let out = sh(&dir, &format!("\"$W\" replace {from} {to}"));
        let reason = format!("is the same file as the source {from}");
        assert_io_error(&out, &format!("Other(\"{to}\", \"{reason}\")"));
        assert_eq!(read(&dir.join("a")), "content");
    }
    // a target that is written directly would be emptied first
    let out = sh(&dir, "\"$W\" replace a /dev/stdout >> a");
    let reason = "is the same file as the source a";
    assert_io_error(&out, &format!("Other(\"/dev/stdout\", \"{reason}\")"));
    assert_eq!(read(&dir.join("a")), "content");
    assert_eq!(names(&dir), ["a", "chain", "hard", "soft"]);
}

#[test]
fn test_failed_copy_names_the_target_and_leaves_nothing() {
    let dir = fresh_dir("copy-file-failure");
    fs::write(dir.join("a"), odd_bytes()).unwrap();
    fs::write(dir.join("b"), "old").unwrap();
    for to in ["b", "new"] {
        // some blocks fit, so the copy fails in the middle
        let out = sh(&dir, &format!("ulimit -f 40; \"$W\" replace a {to}"));
        assert_io_error(&out, &format!("Other(\"{to}\", \"File too large\")"));
        assert_eq!(names(&dir), ["a", "b"]);
    }
    assert_eq!(read(&dir.join("b")), "old");
    let out = sh(&dir, "\"$W\" replace a no-dir/b");
    assert_io_error(&out, "NotFound(\"no-dir/b\")");
    let out = sh(&dir, "\"$W\" replace a /dev/full");
    assert_io_error(&out, "Other(\"/dev/full\", \"No space left on device\")");
}

#[test]
fn test_copy_into_a_read_only_folder_is_refused_and_the_target_kept() {
    let dir = fresh_dir("copy-file-read-only-dir");
    if ignores_modes(&dir) {
        return;
    }
    fs::write(dir.join("a"), "new").unwrap();
    fs::write(dir.join("b"), "old").unwrap();
    set_mode(&dir, 0o555);
    let out = sh(&dir, "\"$W\" replace a b");
    set_mode(&dir, 0o755);
    assert_io_error(&out, "NoPermission(\"b\")");
    assert_eq!(read(&dir.join("b")), "old");
    assert_eq!(names(&dir), ["a", "b"]);
}

#[test]
fn test_new_copy_has_the_mode_of_the_source_and_an_old_target_keeps_its_own() {
    let dir = fresh_dir("copy-file-mode");
    fs::write(dir.join("b"), "old").unwrap();
    set_mode(&dir.join("b"), 0o604);
    // the system drops setuid when bytes are written, so that case copies none
    for (source, copy, content) in [
        (0o755, 0o750, "new"),
        (0o4711, 0o710, ""),
        (0o444, 0o440, "new"),
    ] {
        let from = format!("a{source:o}");
        fs::write(dir.join(&from), content).unwrap();
        set_mode(&dir.join(&from), source);
        let script = format!("umask 027; \"$W\" replace {from} n{from} && \"$W\" replace {from} b");
        assert_ok(&sh(&dir, &script));
        assert_eq!(mode(&dir.join(format!("n{from}"))), copy, "{from}");
        assert_eq!(mode(&dir.join("b")), 0o604);
        assert_eq!(read(&dir.join("b")), content);
    }
}

#[test]
fn test_copy_follows_links_and_reads_and_writes_pipes_and_devices() {
    let dir = fresh_dir("copy-file-special");
    fs::write(dir.join("a"), "new").unwrap();
    fs::write(dir.join("target"), "old").unwrap();
    symlink("a", dir.join("from")).unwrap();
    symlink("target", dir.join("to")).unwrap();
    symlink("missing", dir.join("dangling")).unwrap();
    assert_ok(&sh(
        &dir,
        "\"$W\" replace from to && \"$W\" replace from dangling",
    ));
    for link in ["from", "to", "dangling"] {
        let file = fs::symlink_metadata(dir.join(link)).unwrap();
        assert!(file.is_symlink(), "{link}");
        assert_eq!(read(&dir.join(link)), "new");
    }
    let out = sh(
        &dir,
        "printf piped | \"$W\" replace /dev/stdin got && \"$W\" replace a /dev/null",
    );
    assert_ok(&out);
    assert_eq!(read(&dir.join("got")), "piped");
    let out = sh(&dir, "\"$W\" replace a /dev/stdout | cat");
    assert_eq!(text(&out.stdout), "newafter\n");
    assert_ok(&sh(&dir, "\"$W\" replace /dev/null target"));
    assert_eq!(read(&dir.join("target")), "");
}
