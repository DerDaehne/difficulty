//! `std.fs` (spec §4.6a): folders and files as a built program sees them, the examples that walk
//! a folder, and the messages about the module. The race of `rename` is in `tests/rt/fs.c`.

use std::ffi::OsStr;
use std::fs::{self, File, FileTimes};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

mod dif_command;

/// `f <function> <path> [path]`; `f nul` gives every function a path with a NUL.
const PROGRAM: &str = r#"use std.fs
use std.io
use std.os

void|io.Err act([]str args) {
	switch args[0] {
	case "list": print(try fs.list(args[1]))
	case "info": print(try fs.info(args[1]))
	case "make_dir": try fs.make_dir(args[1])
	case "remove": try fs.remove(args[1])
	case "real_path": print(try fs.real_path(args[1]))
	case "read_link": print(try fs.read_link(args[1]))
	case "rename": try fs.rename(args[1], args[2])
	default: nul("d\0x")
	}
}

void nul(str path) {
	print(fs.list(path))
	print(fs.info(path))
	print(fs.real_path(path))
	print(fs.read_link(path))
	print(fs.make_dir(path))
	print(fs.remove(path))
	print(fs.rename(path, "to"))
	print(fs.rename("d", path))
	print(fs.rename("gone", path))
	print(fs.rename(path, path))
}

void|io.Err main(): try act(os.args())
"#;

fn program() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let dir = fresh_dir("fs-module-program");
        fs::write(dir.join("f.dif"), PROGRAM).unwrap();
        let build = &["build", "f.dif", "-o", "f"];
        let out = dif_command::dif()
            .args(build)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        dir.join("f")
    })
}

fn fresh_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if dir.exists() {
        fs::remove_dir_all(&dir).unwrap();
    }
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn result(out: &Output) -> (String, String, Option<i32>) {
    (text(&out.stdout), text(&out.stderr), out.status.code())
}

fn run(dir: &Path, args: &[&str]) -> (String, String, Option<i32>) {
    let mut program = Command::new(program());
    result(&program.args(args).current_dir(dir).output().unwrap())
}

fn assert_prints(dir: &Path, args: &[&str], want: &str) {
    assert_eq!(
        run(dir, args),
        (want.into(), String::new(), Some(0)),
        "{args:?}"
    );
}

fn assert_fails(dir: &Path, args: &[&str], error: &str) {
    let want = (String::new(), dif_command::io_error_line(error), Some(1));
    assert_eq!(run(dir, args), want, "{args:?}");
}

/// Nanoseconds as the file system stored them: it may keep fewer digits than were set.
fn stored_nanos(path: &Path) -> i128 {
    let file = fs::symlink_metadata(path).unwrap();
    i128::from(file.mtime()) * 1_000_000_000 + i128::from(file.mtime_nsec())
}

fn set_mtime(path: &Path, time: SystemTime) {
    let times = FileTimes::new().set_modified(time);
    File::open(path).unwrap().set_times(times).unwrap();
}

#[test]
fn list_gives_the_names_sorted_by_bytes() {
    let dir = fresh_dir("fs-list");
    for name in ["b", "a", "B", "ä", "a b", ".hidden", "10", "9"] {
        fs::write(dir.join(name), "").unwrap();
    }
    fs::create_dir_all(dir.join("folder/inner")).unwrap();
    let names = r#"[".hidden", "10", "9", "B", "a", "a b", "b", "folder", "ä"]"#;
    assert_prints(&dir, &["list", "."], &format!("{names}\n"));
    assert_prints(&dir, &["list", "folder/inner"], "[]\n");
    assert_fails(&dir, &["list", "gone"], "NotFound(\"gone\")");
    assert_fails(&dir, &["list", ""], "NotFound(\"\")");
    assert_fails(&dir, &["list", "a"], "Other(\"a\", \"Not a directory\")");
}

#[test]
fn a_name_that_is_not_utf8_is_an_error_with_the_path() {
    let dir = fresh_dir("fs-utf8");
    fs::create_dir(dir.join("d")).unwrap();
    fs::write(dir.join("d/fine"), "").unwrap();
    fs::write(dir.join("d").join(OsStr::from_bytes(b"bad\xff")), "").unwrap();
    assert_fails(&dir, &["list", "d"], "InvalidUtf8(\"d\")");
}

#[test]
fn real_path_is_absolute_without_links_and_dots() {
    let dir = fs::canonicalize(fresh_dir("fs-real-path")).unwrap();
    fs::create_dir_all(dir.join("sub/deep")).unwrap();
    fs::write(dir.join("sub/fi le"), "").unwrap();
    symlink("sub/deep", dir.join("link")).unwrap();
    symlink("link", dir.join("chain")).unwrap();
    symlink("../fi le", dir.join("sub/deep/to-file")).unwrap();
    for (path, real) in [
        (".", ""),
        ("sub", "/sub"),
        ("./sub//deep/", "/sub/deep"),
        ("sub/deep/../fi le", "/sub/fi le"),
        // `..` is that of the folder behind the link, not the text before it
        ("chain/..", "/sub"),
        ("link/to-file", "/sub/fi le"),
    ] {
        let want = format!("{}{real}\n", dir.display());
        assert_prints(&dir, &["real_path", path], &want);
        let absolute = format!("{}/{path}", dir.display());
        assert_prints(&dir, &["real_path", &absolute], &want);
    }
    assert_prints(&dir, &["real_path", "/.."], "/\n");
}

#[test]
fn real_path_says_why_there_is_none() {
    let dir = fresh_dir("fs-real-path-errors");
    fs::write(dir.join("file"), "").unwrap();
    fs::create_dir(dir.join("closed")).unwrap();
    fs::write(dir.join("closed/inside"), "").unwrap();
    symlink("gone", dir.join("dangling")).unwrap();
    symlink("two", dir.join("one")).unwrap();
    symlink("one", dir.join("two")).unwrap();
    let odd = OsStr::from_bytes(b"bad\xff");
    fs::create_dir(dir.join(odd)).unwrap();
    symlink(odd, dir.join("odd")).unwrap();
    for (path, error) in [
        ("gone", "NotFound(\"gone\")"),
        ("gone/../file", "NotFound(\"gone/../file\")"),
        ("dangling", "NotFound(\"dangling\")"),
        ("", "NotFound(\"\")"),
        ("file/", "Other(\"file/\", \"Not a directory\")"),
        (
            "one",
            "Other(\"one\", \"Too many levels of symbolic links\")",
        ),
        ("odd", "InvalidUtf8(\"odd\")"),
    ] {
        assert_fails(&dir, &["real_path", path], error);
    }
    let closed = dir.join("closed");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
    // root may go through every folder
    let refused = fs::metadata(closed.join("inside")).is_err();
    let out = refused.then(|| run(&dir, &["real_path", "closed/inside"]));
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o755)).unwrap();
    if let Some((_, stderr, code)) = out {
        let want = dif_command::io_error_line("NoPermission(\"closed/inside\")");
        assert_eq!((stderr, code), (want, Some(1)));
    }
}

#[test]
fn read_link_gives_the_stored_target() {
    let dir = fresh_dir("fs-read-link");
    fs::create_dir(dir.join("folder")).unwrap();
    fs::write(dir.join("file"), "").unwrap();
    // around the sizes of a buffer that doubles, and the longest target Linux stores
    let long = [255, 256, 257, 511, 512, 513, 4095]
        .map(|n| "ä/".repeat(n)[..n / 3 * 3].to_string() + &"x".repeat(n % 3));
    let targets = [
        "file",
        "folder",
        "folder/",
        "gone",
        "../a/./b//c",
        "/",
        "/no/such file",
        "ü",
        "one",
    ];
    for target in targets.into_iter().chain(long.iter().map(String::as_str)) {
        symlink(target, dir.join("one")).unwrap();
        assert_prints(&dir, &["read_link", "one"], &format!("{target}\n"));
        fs::remove_file(dir.join("one")).unwrap();
    }
    symlink("file", dir.join("first")).unwrap();
    symlink("first", dir.join("folder/second")).unwrap();
    // one step only, and as written: not from the folder of the link
    assert_prints(&dir, &["read_link", "folder/second"], "first\n");
}

#[test]
fn read_link_says_why_there_is_no_target() {
    let dir = fresh_dir("fs-read-link-errors");
    fs::create_dir(dir.join("folder")).unwrap();
    fs::write(dir.join("file"), "").unwrap();
    symlink("folder", dir.join("link")).unwrap();
    symlink(OsStr::from_bytes(b"bad\xff"), dir.join("odd")).unwrap();
    for (path, error) in [
        ("file", "Other(\"file\", \"not a link\")"),
        ("folder", "Other(\"folder\", \"not a link\")"),
        // with the `/` it is the folder behind the link
        ("link/", "Other(\"link/\", \"not a link\")"),
        ("gone", "NotFound(\"gone\")"),
        ("gone/link", "NotFound(\"gone/link\")"),
        ("", "NotFound(\"\")"),
        ("file/link", "Other(\"file/link\", \"Not a directory\")"),
        ("odd", "InvalidUtf8(\"odd\")"),
    ] {
        assert_fails(&dir, &["read_link", path], error);
    }
}

#[test]
fn info_tells_kind_size_time_and_mode_and_follows_no_link() {
    let dir = fresh_dir("fs-info");
    fs::write(dir.join("file"), "1234567").unwrap();
    fs::create_dir(dir.join("folder")).unwrap();
    symlink("folder", dir.join("link")).unwrap();
    symlink("gone", dir.join("dangling")).unwrap();
    let made = Command::new("mkfifo").arg(dir.join("pipe")).status();
    assert!(made.unwrap().success());
    let after = SystemTime::UNIX_EPOCH + Duration::new(1_000_000_000, 123_456_789);
    let before = SystemTime::UNIX_EPOCH - Duration::new(1_000, 250_000_000);
    set_mtime(&dir.join("folder"), before);
    set_mtime(&dir.join("file"), after);
    assert!(stored_nanos(&dir.join("folder")) < 0);
    for (name, mode) in [("file", 0o4640), ("folder", 0o1750), ("pipe", 0o602)] {
        fs::set_permissions(dir.join(name), fs::Permissions::from_mode(mode)).unwrap();
    }
    for (name, kind, mode) in [
        ("file", "File", 0o4640),
        ("folder", "Folder", 0o1750),
        ("link", "Link", 0o777),
        ("dangling", "Link", 0o777),
        ("pipe", "Other", 0o602),
    ] {
        let path = dir.join(name);
        let size = fs::symlink_metadata(&path).unwrap().len();
        let mtime = stored_nanos(&path);
        let want =
            format!("Info{{kind: Kind.{kind}, size: {size}, mtime: {mtime}, mode: {mode}}}\n");
        assert_prints(&dir, &["info", name], &want);
    }
    assert_eq!(fs::metadata(dir.join("file")).unwrap().len(), 7);
    assert_fails(&dir, &["info", "gone"], "NotFound(\"gone\")");
    assert_fails(
        &dir,
        &["info", "file/x"],
        "Other(\"file/x\", \"Not a directory\")",
    );
}

#[test]
fn a_size_over_32_bits_is_right() {
    let dir = fresh_dir("fs-large");
    let large = 5_000_000_000;
    File::create(dir.join("sparse"))
        .unwrap()
        .set_len(large)
        .unwrap();
    let (out, _, _) = run(&dir, &["info", "sparse"]);
    fs::remove_file(dir.join("sparse")).unwrap();
    assert!(out.contains(&format!("size: {large},")), "{out}");
}

#[test]
fn a_time_that_does_not_fit_an_int_is_an_error() {
    let dir = fresh_dir("fs-far");
    fs::write(dir.join("f"), "x").unwrap();
    let year_2286 = SystemTime::UNIX_EPOCH + Duration::from_secs(10_000_000_000);
    set_mtime(&dir.join("f"), year_2286);
    if i64::try_from(stored_nanos(&dir.join("f"))).is_ok() {
        eprintln!("skipped: this file system does not store the year 2286");
        return;
    }
    let reason = "Value too large for defined data type";
    assert_fails(&dir, &["info", "f"], &format!("Other(\"f\", \"{reason}\")"));
}

#[test]
fn make_dir_creates_the_folders_above_and_accepts_existing_ones() {
    let dir = fresh_dir("fs-make-dir");
    let absolute = dir.join("abs/x");
    let paths = [
        "a/b/c",
        "a/b/c",
        "a",
        "d/",
        "./a/../e",
        absolute.to_str().unwrap(),
    ];
    for path in paths {
        assert_prints(&dir, &["make_dir", path], "");
        assert!(dir.join(path).is_dir(), "{path}");
    }
    symlink("a", dir.join("link")).unwrap();
    assert_prints(&dir, &["make_dir", "link/new"], "");
    assert!(dir.join("a/new").is_dir());
    assert_fails(&dir, &["make_dir", ""], "NotFound(\"\")");
}

/// Unlike a cache folder, which is for one user only.
#[test]
fn make_dir_leaves_the_rights_to_the_umask() {
    let dir = fresh_dir("fs-umask");
    let mut shell = Command::new("sh");
    shell.args(["-c", "umask 027; \"$F\" make_dir a/b"]);
    let out = shell
        .env("F", program())
        .current_dir(&dir)
        .output()
        .unwrap();
    assert_eq!(result(&out), (String::new(), String::new(), Some(0)));
    for made in ["a", "a/b"] {
        let mode = fs::metadata(dir.join(made)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o750, "{made}");
    }
}

#[test]
fn make_dir_names_the_file_in_its_way() {
    let dir = fresh_dir("fs-in-the-way");
    fs::create_dir(dir.join("a")).unwrap();
    fs::write(dir.join("a/file"), "old").unwrap();
    let error = "Other(\"a/file\", \"Not a directory\")";
    for path in ["a/file", "a/file/b", "a/file/b/c"] {
        assert_fails(&dir, &["make_dir", path], error);
    }
    assert_eq!(fs::read_to_string(dir.join("a/file")).unwrap(), "old");
}

#[test]
fn remove_takes_a_file_a_link_or_an_empty_folder() {
    let dir = fresh_dir("fs-remove");
    fs::create_dir_all(dir.join("full/empty")).unwrap();
    fs::write(dir.join("full/file"), "x").unwrap();
    symlink("full", dir.join("link")).unwrap();
    assert_prints(&dir, &["remove", "link"], "");
    assert!(dir.join("full/file").exists());
    let not_empty = "Other(\"full\", \"Directory not empty\")";
    assert_fails(&dir, &["remove", "full"], not_empty);
    for path in ["full/file", "full/empty", "full"] {
        assert_prints(&dir, &["remove", path], "");
        assert!(!dir.join(path).exists(), "{path}");
    }
    assert_fails(&dir, &["remove", "full"], "NotFound(\"full\")");
}

#[test]
fn rename_moves_files_links_and_folders() {
    let dir = fresh_dir("fs-rename");
    fs::create_dir_all(dir.join("folder/inner")).unwrap();
    fs::write(dir.join("file"), "x").unwrap();
    symlink("gone", dir.join("link")).unwrap();
    for (from, to) in [
        ("file", "folder/f"),
        ("link", "folder/l"),
        ("folder", "new"),
    ] {
        assert_prints(&dir, &["rename", from, to], "");
        assert!(fs::symlink_metadata(dir.join(from)).is_err(), "{from}");
    }
    assert_eq!(fs::read_to_string(dir.join("new/f")).unwrap(), "x");
    assert_eq!(fs::read_link(dir.join("new/l")).unwrap(), Path::new("gone"));
    assert!(dir.join("new/inner").is_dir());
}

#[test]
fn rename_overwrites_nothing() {
    let dir = fresh_dir("fs-rename-exists");
    fs::write(dir.join("from"), "from").unwrap();
    fs::write(dir.join("to"), "to").unwrap();
    fs::create_dir(dir.join("empty")).unwrap();
    fs::create_dir(dir.join("folder")).unwrap();
    symlink("gone", dir.join("dangling")).unwrap();
    for (from, to) in [
        ("from", "to"),
        ("from", "from"),
        ("from", "empty"),
        ("from", "dangling"),
        ("folder", "empty"),
    ] {
        let error = format!("Other(\"{to}\", \"File exists\")");
        assert_fails(&dir, &["rename", from, to], &error);
    }
    assert_eq!(fs::read_to_string(dir.join("from")).unwrap(), "from");
    assert_eq!(fs::read_to_string(dir.join("to")).unwrap(), "to");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 5);
}

#[test]
fn rename_names_the_path_that_failed() {
    let dir = fresh_dir("fs-rename-fails");
    fs::write(dir.join("from"), "x").unwrap();
    fs::create_dir(dir.join("folder")).unwrap();
    assert_fails(&dir, &["rename", "gone", "to"], "NotFound(\"gone\")");
    assert_fails(&dir, &["rename", "", "to"], "NotFound(\"\")");
    assert_fails(&dir, &["rename", "from", "no/to"], "NotFound(\"no/to\")");
    let (_, error, code) = run(&dir, &["rename", "folder", "folder/x"]);
    assert_eq!(code, Some(1));
    assert!(error.contains("would go into itself"), "{error}");
    assert!(dir.join("from").exists() && dir.join("folder").is_dir());
}

#[test]
fn a_path_with_a_nul_is_an_error_and_never_cut_off() {
    let dir = fresh_dir("fs-nul");
    fs::create_dir(dir.join("d")).unwrap();
    let error = "err(Err.Other(\"d\\0x\", \"Invalid argument\"))\n";
    assert_prints(&dir, &["nul"], &error.repeat(10));
    let left: Vec<_> = fs::read_dir(&dir).unwrap().collect();
    assert_eq!(left.len(), 1);
}

fn example(dir: &Path, name: &str, args: &[&str]) -> (String, String, Option<i32>) {
    let path = format!("{}/examples/files/{name}.dif", env!("CARGO_MANIFEST_DIR"));
    let mut dif = dif_command::dif();
    result(
        &dif.args(["run", &path])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap(),
    )
}

#[test]
fn the_example_shows_the_largest_files_first() {
    let dir = fresh_dir("fs-largest");
    fs::create_dir_all(dir.join("t/sub")).unwrap();
    for (name, size) in [("small", 1), ("sub/large", 300), ("middle", 20)] {
        fs::write(dir.join("t").join(name), vec![b'x'; size]).unwrap();
    }
    symlink("..", dir.join("t/sub/up")).unwrap();
    let want = "         300  t/sub/large\n          20  t/middle\n";
    let out = example(&dir, "largest", &["t", "--limit", "2"]);
    assert_eq!(out, (want.into(), String::new(), Some(0)));
    let gone = "error: gone was not found: no such file or folder\n";
    let out = example(&dir, "largest", &["gone"]);
    assert_eq!(out, (String::new(), gone.into(), Some(1)));
}

#[test]
fn the_example_finds_files_with_the_same_content() {
    let dir = fresh_dir("fs-duplicates");
    fs::create_dir_all(dir.join("t/sub")).unwrap();
    for (name, content) in [
        ("a", "same"),
        ("b", "also"),
        ("sub/c", "same"),
        ("d", "alone"),
    ] {
        fs::write(dir.join("t").join(name), content).unwrap();
    }
    for name in ["x", "y"] {
        fs::write(dir.join("t").join(name), b"\xff\xfe").unwrap();
    }
    let skipped = "skipped, not a text: t/x\nskipped, not a text: t/y\n";
    let out = example(&dir, "duplicates", &["t"]);
    let want = "4 bytes: t/a, t/sub/c\n";
    assert_eq!(out, (want.into(), skipped.into(), Some(0)));
}

fn diags(src: &str) -> Vec<String> {
    let line = |d: &dif::diag::Diag| {
        let hint = d.hint.as_ref().map_or(String::new(), |h| format!(" | {h}"));
        let place = format!("{}:{} {}", d.pos.line, d.pos.col, d.code());
        format!(
            "{place} {}{hint}{}",
            d.msg,
            if d.fix.is_some() { " (fix)" } else { "" }
        )
    };
    dif::check_source(src).iter().map(line).collect()
}

#[test]
fn os_mtime_points_to_fs_info() {
    for (call, path) in [("os.mtime(p)", "p"), ("os.mtime()", "path")] {
        let src = format!(
            "use std.os\n\nvoid main() {{\n\tstr p = \"a\"\n\tprint({call} ?? 0)\n\tprint(p)\n}}\n"
        );
        let want = format!("5:8 R4 `os` has no function `mtime`: `fs.info` says when a file was changed | with `use std.fs`, fs.info({path}) gives an fs.Info with the field mtime; it follows no link");
        assert_eq!(diags(&src), [want]);
    }
}

#[test]
fn messages_about_the_module_are_those_of_any_module() {
    let in_main =
        |uses: &str, body: &str| diags(&format!("{uses}\n\nvoid main() {{\n\t{body}\n}}\n"));
    let missing = "4:8 R16 `fs` is not imported | add use std.fs at the top of the file";
    assert_eq!(
        in_main("use std.io", "print(fs.join(\"a\", \"b\"))"),
        [missing]
    );
    let info = "?fs.Info i = none\n\tprint(i)";
    let missing = "4:2 R16 `fs` is not imported | add use std.fs at the top of the file";
    assert_eq!(in_main("use std.io", info)[0], missing);
    let near = "4:8 R4 `fs` has no function `joi` | did you mean join?";
    assert_eq!(in_main("use std.fs", "print(fs.joi(\"a\", \"b\"))"), [near]);
    let near = "4:2 R4 unknown type `f.Inf` | did you mean f.Info?";
    assert_eq!(
        in_main("use std.fs as f", "f.Inf i = 1\n\tprint(i)")[0],
        near
    );
    // what only the library itself can name does not exist for a program
    let inner = "4:6 R4 `fs` has no function `kind_of`";
    assert_eq!(in_main("use std.fs", "_ = fs.kind_of(1)"), [inner]);
    for name in [
        "fs_names",
        "fs_status",
        "fs_real_path",
        "fs_read_link",
        "fs_make_dir",
        "fs_remove",
        "fs_rename",
    ] {
        let want = format!("4:6 R4 `os` has no function `{name}`");
        let found = in_main("use std.os", &format!("_ = os.{name}(\"a\")"));
        assert_eq!(found, [want]);
    }
}

#[test]
fn a_module_of_the_program_may_be_called_fs_too() {
    let dir = fresh_dir("fs-two");
    fs::write(dir.join("fs.dif"), "pub str join(str a): \"own {a}\"\n").unwrap();
    let main = "use fs\nuse std.fs as sfs\n\nvoid main() {\n\tprint(fs.join(\"a\"))\n\tprint([\"a\", \"b\"].map(str n: sfs.join(\"d/\", n)))\n\tstr(str, str) f = sfs.join\n\tprint(f(\"/\", \"/x\"))\n\tprint([f(\"a//\", \"//b\"), f(\"\", \"b\"), f(\"a\", \"\"), f(\"/\", \"\"), f(\"\", \"\")])\n}\n";
    fs::write(dir.join("main.dif"), main).unwrap();
    let mut dif = dif_command::dif();
    let out = dif.args(["run", "main.dif"]).current_dir(&dir).output();
    let want = "own a\n[\"d/a\", \"d/b\"]\n/x\n[\"a/b\", \"b\", \"a\", \"/\", \"\"]\n";
    let want = (want.into(), String::new(), Some(0));
    assert_eq!(result(&out.unwrap()), want);
}
