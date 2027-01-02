//! `os.cache_dir` (spec §4.6). Every run has an environment of its own, so no test
//! reaches the cache folder of the user.

use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

mod dif_command;

/// `o cache <app>`, or `o nul`: an app name with a NUL.
const PROGRAM: &str = r#"use std.io
use std.os

void|io.IoErr main() {
	[]str args = os.args()
	if args[0] == "cache" {
		print(try os.cache_dir(args[1]))
	} else {
		print(try os.cache_dir("a\u{0}b"))
	}
}
"#;

fn program() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let dir = fresh_dir("os-files-program");
        fs::write(dir.join("o.dif"), PROGRAM).unwrap();
        let out = dif_command::dif()
            .args(["build", "o.dif", "-o", "o"])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        dir.join("o")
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

/// The program in `dir` with nothing in its environment.
fn command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(program());
    command.args(args).current_dir(dir).env_clear();
    command
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn assert_prints(out: &Output, line: &str) {
    assert_eq!(text(&out.stderr), "");
    assert_eq!(text(&out.stdout), format!("{line}\n"));
    assert_eq!(out.status.code(), Some(0));
}

fn assert_io_error(out: &Output, error: &str) {
    assert_eq!(text(&out.stderr), dif_command::io_error_line(error));
    assert_eq!(text(&out.stdout), "");
    assert_eq!(out.status.code(), Some(1));
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

fn is_empty(dir: &Path) -> bool {
    fs::read_dir(dir).unwrap().next().is_none()
}

#[test]
fn test_cache_dir_takes_an_absolute_xdg_folder_and_creates_what_is_missing() {
    let dir = fresh_dir("os-cache-xdg");
    let base = dir.join("new/base");
    let wanted = base.join("app");
    for slashes in ["", "/", "//"] {
        let out = command(&dir, &["cache", "app"])
            .env("XDG_CACHE_HOME", format!("{}{slashes}", base.display()))
            .env("HOME", dir.join("home"))
            .output()
            .unwrap();
        assert_prints(&out, wanted.to_str().unwrap());
        for made in ["new", "new/base", "new/base/app"] {
            assert_eq!(mode(&dir.join(made)), 0o700, "{made}");
        }
    }
    assert!(!dir.join("home").exists());
}

#[test]
fn test_cache_dir_falls_back_to_home_without_an_absolute_xdg_folder() {
    for (k, xdg) in [None, Some(""), Some("relative/cache")].iter().enumerate() {
        let dir = fresh_dir(&format!("os-cache-home-{k}"));
        let home = dir.join("home");
        fs::create_dir(&home).unwrap();
        let mut run = command(&dir, &["cache", "app"]);
        run.env("HOME", &home);
        if let Some(xdg) = xdg {
            run.env("XDG_CACHE_HOME", xdg);
        }
        let wanted = home.join(".cache/app");
        assert_prints(&run.output().unwrap(), wanted.to_str().unwrap());
        assert!(wanted.is_dir());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "{xdg:?}");
    }
}

#[test]
fn test_cache_dir_without_a_usable_home_says_which_variable_is_wrong() {
    let dir = fresh_dir("os-cache-no-home");
    let run = |home: Option<&[u8]>, xdg: Option<&[u8]>| {
        let mut run = command(&dir, &["cache", "app"]);
        for (name, value) in [("HOME", home), ("XDG_CACHE_HOME", xdg)] {
            if let Some(value) = value {
                run.env(name, std::ffi::OsStr::from_bytes(value));
            }
        }
        run.output().unwrap()
    };
    let unset = "Other(\"$HOME\", \"is not set\")";
    let relative = "Other(\"$HOME\", \"is not an absolute path\")";
    assert_io_error(&run(None, None), unset);
    assert_io_error(&run(None, Some(b"cache")), unset);
    assert_io_error(&run(Some(b""), None), relative);
    assert_io_error(&run(Some(b"home"), None), relative);
    assert_io_error(&run(Some(b"/\xff"), None), "InvalidUtf8(\"$HOME\")");
    let invalid = run(Some(b"/"), Some(b"/\xff"));
    assert_io_error(&invalid, "InvalidUtf8(\"$XDG_CACHE_HOME\")");
    assert!(is_empty(&dir));
}

#[test]
fn test_app_name_that_is_no_folder_of_its_own_is_refused() {
    let dir = fresh_dir("os-cache-app");
    let run = |args: &[&str]| {
        let mut run = command(&dir, args);
        run.env("XDG_CACHE_HOME", dir.join("base"))
            .output()
            .unwrap()
    };
    for (app, reason) in [
        ("", "is empty"),
        (".", "stands for another folder"),
        ("..", "stands for another folder"),
        ("a/b", "contains a slash"),
        ("/", "contains a slash"),
    ] {
        let error = format!("Other(\"{app}\", \"the app name {reason}\")");
        assert_io_error(&run(&["cache", app]), &error);
    }
    let nul = run(&["nul"]);
    assert!(text(&nul.stderr).contains("the app name contains a NUL character"));
    assert_eq!(nul.status.code(), Some(1));
    assert!(is_empty(&dir));
    let odd = run(&["cache", "...ä b"]);
    assert_prints(&odd, dir.join("base/...ä b").to_str().unwrap());
}

#[test]
fn test_cache_dir_keeps_an_existing_folder_and_refuses_a_file() {
    let dir = fresh_dir("os-cache-existing");
    fs::create_dir(dir.join("kept")).unwrap();
    fs::set_permissions(dir.join("kept"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(dir.join("kept/data"), "old").unwrap();
    symlink("kept", dir.join("link")).unwrap();
    fs::write(dir.join("file"), "x").unwrap();
    let run = |base: &Path, app: &str| {
        let mut run = command(&dir, &["cache", app]);
        run.env("XDG_CACHE_HOME", base).output().unwrap()
    };
    for app in ["kept", "link"] {
        assert_prints(&run(&dir, app), dir.join(app).to_str().unwrap());
    }
    assert_eq!(mode(&dir.join("kept")), 0o755);
    assert_eq!(fs::read_to_string(dir.join("kept/data")).unwrap(), "old");
    let file = dir.join("file");
    let error = format!("Other(\"{}\", \"Not a directory\")", file.display());
    assert_io_error(&run(&dir, "file"), &error);
    // the message names the folder that cannot be made, not the whole path
    assert_io_error(&run(&file, "app"), &error);
    assert_eq!(fs::read_to_string(&file).unwrap(), "x");
}

#[test]
fn test_programs_that_ask_at_the_same_time_all_get_the_folder() {
    let dir = fresh_dir("os-cache-race");
    // four loops side by side meet at many new folders
    let one = "for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25; do
        XDG_CACHE_HOME=$PWD/$i/a/b/c/d/e/f/g/h \"$O\" cache app || exit 1; done";
    let start = |_| {
        Command::new("sh")
            .args(["-c", one])
            .env("O", program())
            .current_dir(&dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let running: Vec<_> = (0..4).map(start).collect();
    let done: Vec<Output> = running
        .into_iter()
        .map(|child| child.wait_with_output().unwrap())
        .collect();
    for out in done {
        assert_eq!(text(&out.stderr), "");
        assert_eq!(text(&out.stdout).lines().count(), 25);
        assert_eq!(out.status.code(), Some(0));
    }
}

#[test]
fn test_error_of_os_is_the_io_error_in_every_file_of_the_program() {
    let folder = "pub str folder(str app) {\n\treturn os.cache_dir(app) ?? \"none\"\n}\n";
    let main = "\nstr|io.IoErr missing() {\n\treturn try os.cache_dir(\"\")\n}\n\nvoid main() {\n\tprint(folders.folder(\"\"))\n\tprint(missing())\n\tprint(missing() == os.cache_dir(\"\"))\n}\n";
    for (k, uses) in [
        "use folders\nuse std.io\nuse std.os\n",
        "use std.os\nuse std.io\nuse folders\n",
    ]
    .iter()
    .enumerate()
    {
        let dir = fresh_dir(&format!("os-modules-{k}"));
        fs::write(dir.join("folders.dif"), format!("use std.os\n\n{folder}")).unwrap();
        fs::write(dir.join("main.dif"), format!("{uses}{main}")).unwrap();
        let out = dif_command::dif()
            .args(["run", "main.dif"])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert_prints(
            &out,
            "none\nerr(IoErr.Other(\"\", \"the app name is empty\"))\ntrue",
        );
    }
}
