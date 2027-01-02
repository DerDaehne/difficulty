//! What `dif` shows in a terminal, and that a pipe still gets plain text. The terminals are real
//! pseudo-terminals. No test needs a fast machine: a C compiler that stands still until the test
//! lets it go makes a step as long as needed.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

mod dif_command;

mod c {
    use std::ffi::{c_char, c_ulong, c_void};
    #[cfg(target_os = "linux")]
    pub const TIOCSCTTY: c_ulong = 0x540e;
    #[cfg(not(target_os = "linux"))]
    pub const TIOCSCTTY: c_ulong = 0x2000_7461;

    extern "C" {
        pub fn openpty(
            master: *mut i32,
            slave: *mut i32,
            name: *mut c_char,
            settings: *const c_void,
            size: *const [u16; 4],
        ) -> i32;
        pub fn setsid() -> i32;
        pub fn ioctl(fd: i32, request: c_ulong, ...) -> i32;
    }
}

/// Far more than any step takes, on a loaded machine too.
const PATIENCE: Duration = Duration::from_secs(120);
const ERASE: &str = "\r\x1b[K";

/// Stands still until the file `go` exists, then compiles.
const HELD: &str = r#"echo x >>started
n=0
while [ ! -e go ] && [ $n -lt 12000 ]; do sleep 0.01; n=$((n + 1)); done
exec "$REAL_CC" "$@""#;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("dif-term-{}-{name}", std::process::id()));
        std::fs::create_dir_all(dir.join("tmp")).unwrap();
        Dir(dir)
    }

    fn file(&self, name: &str, text: &str) -> &Dir {
        std::fs::write(self.0.join(name), text).unwrap();
        self
    }

    fn script(&self, name: &str, text: &str) -> PathBuf {
        self.file(
            name,
            &format!("#!/bin/sh\n[ \"$1\" = --version ] && exit 0\n{text}\n"),
        );
        let path = self.0.join(name);
        std::fs::set_permissions(&path, PermissionsExt::from_mode(0o755)).unwrap();
        path
    }

    /// `dif <args>` in this folder, for a UTF-8 terminal that knows colours.
    fn dif(&self, args: &[&str]) -> Command {
        let mut command = dif_command::dif();
        for name in ["NO_COLOR", "LC_ALL", "LC_CTYPE", "COLUMNS"] {
            command.env_remove(name);
        }
        command
            .current_dir(&self.0)
            .args(args)
            .env("TERM", "xterm")
            .env("LANG", "C.UTF-8")
            .env("REAL_CC", std::env::var("CC").unwrap_or("cc".into()))
            .env("TMPDIR", self.0.join("tmp"));
        command
    }

    fn held(&self, args: &[&str]) -> Command {
        let cc = self.script("held-cc", HELD);
        let mut command = self.dif(args);
        command.env("CC", cc);
        command
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Which streams of a command are the terminal; the others are pipes.
#[derive(Clone, Copy, PartialEq)]
enum Shown {
    Both,
    OnlyOut,
    OnlyErr,
}

struct Terminal {
    master: File,
    child: Child,
    seen: Vec<u8>,
}

impl Terminal {
    fn start(command: &mut Command, columns: u16, shown: Shown) -> Terminal {
        // a terminal of another test must not leak into this child
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
        let _lock = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let (mut master, mut slave) = (-1, -1);
        let size = [30, columns, 0, 0];
        let null = std::ptr::null_mut();
        let made = unsafe { c::openpty(&mut master, &mut slave, null, null.cast(), &size) };
        assert_eq!(made, 0, "a pseudo-terminal is needed for these tests");
        let (master, slave) = unsafe { (File::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        let stream = |is_shown: bool| match is_shown {
            true => Stdio::from(slave.try_clone().unwrap()),
            false => Stdio::piped(),
        };
        command
            .stdin(stream(true))
            .stdout(stream(shown != Shown::OnlyErr))
            .stderr(stream(shown != Shown::OnlyOut));
        // Ctrl-C reaches only the foreground group of a controlling terminal
        let own_terminal = || {
            unsafe {
                c::setsid();
                c::ioctl(0, c::TIOCSCTTY, 0);
            }
            Ok(())
        };
        let child = unsafe { command.pre_exec(own_terminal) }.spawn().unwrap();
        // the command holds copies of the terminal: the end is seen only without them
        command.stdin(Stdio::null()).stdout(Stdio::null());
        command.stderr(Stdio::null());
        Terminal {
            master,
            child,
            seen: Vec::new(),
        }
    }

    /// Reads one piece; `false` at the end.
    fn read(&mut self) -> bool {
        let mut piece = [0; 4096];
        // Linux reports the end of a pseudo-terminal as an error
        let n = self.master.read(&mut piece).unwrap_or(0);
        self.seen.extend(&piece[..n]);
        n > 0
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.seen).replace("\r\n", "\n")
    }

    /// Reads until the text has `wanted`. A status line is drawn again and again, so that a
    /// missing one is found too late, but found.
    fn wait_for(&mut self, wanted: &str) {
        let start = Instant::now();
        while !self.text().contains(wanted) {
            let goes_on = self.read() && start.elapsed() < PATIENCE;
            assert!(goes_on, "no {wanted:?} in {:?}", self.text());
        }
    }

    fn finish(mut self) -> (String, ExitStatus) {
        while self.read() {}
        let status = self.child.wait().unwrap();
        (self.text(), status)
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn run(command: &mut Command) -> (String, i32) {
    let (text, status) = Terminal::start(command, 100, Shown::Both).finish();
    (text, status.code().unwrap_or(-1))
}

/// The text without colours, and without a status line a slow machine may have drawn.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('\x1b') {
        out += &rest[..at];
        let end = at
            + 1
            + rest[at + 1..]
                .find(|c: char| c.is_ascii_alphabetic())
                .unwrap();
        if rest[at..=end].ends_with('K') {
            out.truncate(out.rfind('\n').map_or(0, |k| k + 1));
        }
        rest = &rest[end + 1..];
    }
    out + rest
}

/// The states of the status line, in order.
fn frames(text: &str) -> Vec<String> {
    let drawn = text
        .split(ERASE)
        .skip(1)
        .map(|frame| plain(frame.split('\r').next().unwrap()));
    drawn.filter(|frame| frame.starts_with(spins)).collect()
}

/// The text without a status line a slow machine may have drawn, with its colours.
fn settled(text: &str) -> String {
    let is_frame = |part: &&str| plain(part).starts_with(spins);
    text.split(ERASE).filter(|part| !is_frame(part)).collect()
}

fn spins(c: char) -> bool {
    "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏".contains(c)
}

fn is_erased(text: &str) -> bool {
    let after = text.rsplit(ERASE).next().unwrap();
    text.contains(ERASE) && !plain(after).contains(spins)
}

const TWO_ERRORS: &str = "void main() {\n\tint n = \"größe\"\n\tint x = \"ß\"\n\tprint(n + x)\n}\n";
const FAILING: &str = "test \"good\" {\n\tassert(1 == 1)\n}\n\ntest \"bad\" {\n\tprint(\"out\")\n\tint n = 2\n\tassert(n == 3)\n}\n";
const HELLO: &str = "void main() {\n\tprint(\"hello\")\n}\n";

#[test]
fn check_shows_the_source_line_with_the_marked_part() {
    let d = Dir::new("check");
    d.file(
        "kino.dif",
        "void main() {\n\tint n = 1\n\tvar x = 5\n\tprint(x)\n}\n",
    );
    let (text, code) = run(&mut d.dif(&["check", "kino.dif"]));
    let text = settled(&text);
    assert_eq!(code, 1);
    assert!(
        text.starts_with("\x1b[1;31merror[R2]\x1b[0m\x1b[1m: "),
        "{text:?}"
    );
    assert!(
        text.contains("\n  \x1b[1;34mkino.dif:3:2\x1b[0m\n"),
        "{text:?}"
    );
    let excerpt = "\n  3 |     var x = 5\n    |     ^^^^^^^\n  hint: ";
    assert!(plain(&text).contains(excerpt), "{text}");
    let closing = "\n\n\x1b[1;31m✗\x1b[0m \x1b[1;31m1 error\x1b[0m\x1b[2m · \x1b[0m1 can be fixed with dif fix kino.dif\n";
    assert!(text.ends_with(closing), "{text:?}");
}

#[test]
fn the_whole_call_that_the_message_quotes_is_marked() {
    let d = Dir::new("quoted");
    d.file(
        "kino.dif",
        "int half(int n) {\n\treturn n / 2\n}\n\nvoid main() {\n\thalf(4 + 4)\n}\n",
    );
    let (text, _) = run(&mut d.dif(&["check", "kino.dif"]));
    let excerpt = "\n  6 |     half(4 + 4)\n    |     ^^^^^^^^^^^\n  hint: ";
    assert!(plain(&text).contains(excerpt), "{text}");
}

#[test]
fn check_says_that_there_are_no_errors() {
    let d = Dir::new("check-good");
    d.file(
        "a b.dif",
        "int first([]int xs) {\n\treturn xs[0]\n}\n\nvoid main() {\n\tprint(first([1]))\n}\n",
    );
    let (text, code) = run(&mut d.dif(&["check", "a b.dif"]));
    assert_eq!(
        (plain(&text).as_str(), code),
        ("✓ a b.dif · no errors\n", 0)
    );
}

#[test]
fn an_error_in_another_module_shows_the_line_of_that_module() {
    let d = Dir::new("module");
    d.file(
        "main.dif",
        "use helper\n\nvoid main() {\n\tprint(helper.one())\n}\n",
    );
    d.file("helper.dif", "pub int one() {\n\treturn 1;\n}\n");
    let (text, _) = run(&mut d.dif(&["check", "main.dif"]));
    let text = plain(&text);
    assert!(
        text.contains("  helper.dif:2:10\n  2 |     return 1;\n    |             ^\n"),
        "{text}"
    );
    // `dif fix main.dif` would not touch the module
    assert!(text.ends_with("\n✗ 1 error\n"), "{text}");
}

#[test]
fn fix_shows_old_and_new_lines_and_what_is_left() {
    let d = Dir::new("fix");
    d.file("kino.dif", "void main() {\n\tint x = 5;\n\tprint(y)\n}\n");
    let (text, code) = run(&mut d.dif(&["fix", "kino.dif"]));
    let text = settled(&text);
    assert_eq!(code, 1);
    let change = "\x1b[1;34mkino.dif:2\x1b[0m\n\x1b[1;31m  - \x1b[0m\x1b[1;31m    int x = 5;\x1b[0m\n\x1b[32m  + \x1b[0m\x1b[32m    int x = 5\x1b[0m\n\n";
    assert!(text.starts_with(change), "{text:?}");
    // the last line says it
    assert!(!text.contains("fixed 1 in"), "{text:?}");
    assert!(
        plain(&text).ends_with("\n✗ 1 fixed · 1 error left\n"),
        "{text}"
    );
    let (text, code) = run(d
        .file("kino.dif", HELLO)
        .dif(&["fix", "kino.dif"])
        .env("X", ""));
    assert_eq!(
        (plain(&text).as_str(), code),
        ("✓ nothing to fix · no errors\n", 0)
    );
}

#[test]
fn test_shows_a_failure_with_its_line_values_and_output() {
    let d = Dir::new("test");
    let (text, code) = run(&mut d.file("math.dif", FAILING).dif(&["test", "math.dif"]));
    assert_eq!(code, 1);
    let expected = "✗ \"bad\"  math.dif:5\n  assertion failed: n == 3\n  math.dif:8:2\n  8 |     assert(n == 3)\n    |            ^^^^^^\n  n = 2\n  output:\n    out\n\n✗ 1 failed · 1 passed · ";
    let shown = plain(&text);
    assert!(
        shown.starts_with(expected) && shown.ends_with(" s\n"),
        "{shown}"
    );
    let (text, code) = run(&mut d.dif(&["test", "math.dif", "good", "--all"]));
    assert_eq!(code, 0);
    let shown = plain(&text);
    assert!(
        shown.starts_with("✓ \"good\"  math.dif:1\n✓ 1 passed · "),
        "{shown}"
    );
}

#[test]
fn a_wrong_example_is_shown_as_code_and_counted() {
    let d = Dir::new("example");
    let src = "// one() == 2\n// one() == 1\nint one(): 1\n";
    let (text, code) = run(&mut d.file("one.dif", src).dif(&["test", "one.dif"]));
    assert_eq!(code, 1);
    let expected = "✗ `one() == 2`  one.dif:1\n  assertion failed: one() == 2\n  one.dif:1:4\n  1 | // one() == 2\n    |    ^^^^^^^^^^\n  one() = 1\n\n✗ 1 failed · 1 passed · 2 examples · ";
    let shown = plain(&text);
    assert!(shown.starts_with(expected), "{shown}");
}

#[test]
fn a_wrong_call_shows_the_example_below_the_hint() {
    let d = Dir::new("wrong-call");
    let src = "// one(1) == 1\nint one(int n): n\n\nvoid main() { print(one(2.5)) }\n";
    let (text, code) = run(&mut d.file("one.dif", src).dif(&["check", "one.dif"]));
    assert_eq!(code, 1);
    let shown = plain(&text);
    let want = "  hint: int(2.5)\n  example: one(1) == 1\n\n";
    assert!(shown.contains(want), "{shown}");
}

#[test]
fn build_names_the_program_its_size_and_the_time() {
    let d = Dir::new("build");
    let (text, code) = run(&mut d.file("kino.dif", HELLO).dif(&["build", "kino.dif"]));
    assert_eq!(code, 0);
    let bytes = std::fs::metadata(d.0.join("kino")).unwrap().len();
    let size = format!("{} KB", (bytes + 500) / 1000);
    let shown = plain(&text);
    assert!(shown.starts_with(&format!("✓ kino · {size} · ")), "{shown}");
    assert!(
        shown.ends_with(" s\n") && shown.lines().count() == 1,
        "{shown}"
    );
}

#[test]
fn fmt_says_what_it_did() {
    let d = Dir::new("fmt");
    d.file("a.dif", "void main() {\nprint( 1 )\n}\n");
    let shown = |args: &[&str]| {
        let (text, code) = run(&mut d.dif(args));
        (plain(&text), code)
    };
    let line = |text: &str, code: i32| (text.to_string(), code);
    assert_eq!(
        shown(&["fmt", "--check", "a.dif"]),
        line("✗ a.dif · not formatted\n", 1)
    );
    assert_eq!(shown(&["fmt", "a.dif"]), line("✓ a.dif · formatted\n", 0));
    assert_eq!(
        shown(&["fmt", "a.dif"]),
        line("✓ a.dif · already formatted\n", 0)
    );
    d.file("b.dif", "void main() {\nprint( 1 )\n}\n");
    let both = "formatted b.dif\n✓ 2 files · 1 formatted\n";
    assert_eq!(shown(&["fmt", "."]), line(both, 0));
    assert_eq!(
        shown(&["fmt", "."]),
        line("✓ 2 files · all formatted already\n", 0)
    );
}

#[test]
fn usage_and_failures_are_styled() {
    let d = Dir::new("usage");
    let (text, code) = run(&mut d.dif(&["check", "--what"]));
    assert_eq!(code, 2);
    assert!(
        text.starts_with(
            "\x1b[1;31m✗\x1b[0m \x1b[1munknown option --what\x1b[0m\n\x1b[1musage:\x1b[0m\n"
        ),
        "{text:?}"
    );
    assert!(
        plain(&text).contains("  dif build   <file.dif> [-o <output>]"),
        "{text}"
    );
    let (text, code) = run(&mut d.dif(&["check", "none.dif"]));
    assert_eq!(code, 2);
    assert!(
        plain(&text).starts_with("✗ cannot read none.dif: No such file"),
        "{text}"
    );
}

const PANIC: &str = "void main() {\n\t[]int xs = [1]\n\tint i = xs.len()\n\tprint(xs[i])\n}\n";
const MAIN_ERROR: &str = "enum E {\n\tGone\n}\n\nvoid|E main() {\n\treturn err(E.Gone)\n}\n";

#[test]
fn a_program_that_aborts_marks_its_message_and_dif_adds_nothing() {
    let d = Dir::new("abort");
    d.file("panic.dif", PANIC).file("error.dif", MAIN_ERROR);
    let (text, code) = run(&mut d.dif(&["run", "panic.dif"]));
    let panic = "\x1b[1;31mpanic\x1b[0;1m: index 1 out of bounds for length 1\x1b[0m \x1b[1;34m(panic.dif:4:10)\x1b[0m\n";
    assert_eq!((text.rsplit(ERASE).next().unwrap(), code), (panic, 2));
    let (text, code) = run(&mut d.dif(&["run", "error.dif"]));
    let error = "\x1b[1;31merror\x1b[0m: E.Gone\n";
    assert_eq!((text.rsplit(ERASE).next().unwrap(), code), (error, 1));
    for (name, value) in [("NO_COLOR", "1"), ("TERM", "dumb")] {
        let (text, _) = run(d.dif(&["run", "panic.dif"]).env(name, value));
        assert_eq!(
            plain(&text),
            "panic: index 1 out of bounds for length 1 (panic.dif:4:10)\n"
        );
        assert!(!text.contains("\x1b[1"), "{text:?}");
    }
}

/// Command, exit code, stdout, stderr: the text for pipes.
const PIPED: &[(&[&str], i32, &str, &str)] = &[
    (&["check", "good.dif"], 0, "", ""),
    (&["check", "bad.dif"], 1, "", "bad.dif:2:11: error[L3]: `;` is not used in difficulty\n  hint: statements end at the end of the line\n"),
    (&["fmt", "--check", "ugly.dif"], 1, "not formatted ugly.dif\n", ""),
    (&["build", "good.dif"], 0, "", ""),
    (&["run", "panic.dif"], 2, "", "panic: index 1 out of bounds for length 1 (panic.dif:4:10)\n"),
    (&["run", "good.dif"], 0, "hello\n", ""),
    (&["check", "none.dif"], 2, "", "dif: cannot read none.dif: No such file or directory (os error 2)\n"),
    (&["test", "good.dif"], 1, "", "error: no tests found\n"),
    (&["version"], 0, concat!("dif ", env!("CARGO_PKG_VERSION"), "\n"), ""),
    (&["test", "math.dif"], 1, "FAIL math.dif:5 test \"bad\"\n    math.dif:8:2: assertion failed: n == 3\n        n = 2\n    output:\n        out\ntest result: 1 passed, 1 failed\n", ""),
    (&["-x"], 2, "", "usage: dif check [--json] [--hints] <file.dif>\n       dif fix [--hints] <file.dif | dir>\n       dif fmt [--check] <file.dif | dir | ->\n       dif run <file.dif> [args]\n       dif build <file.dif> [-o <output>]\n       dif test [path] [filter] [--all] [--json]\n       dif doc [name]\n       dif llms\n       dif version\n"),
    (&["fix", "bad.dif"], 0, "bad.dif:2\n  - \tint x = 5;\n  + \tint x = 5\nfixed 1 in bad.dif\n", ""),
];

fn piped_files(d: &Dir) {
    d.file("panic.dif", PANIC);
    d.file("good.dif", HELLO).file("math.dif", FAILING);
    d.file("ugly.dif", "void main() {\nprint( 1 )\n}\n");
    d.file("bad.dif", "void main() {\n\tint x = 5;\n\tprint(x)\n}\n");
}

#[test]
fn a_pipe_gets_the_plain_text_even_if_the_other_stream_is_a_terminal() {
    let d = Dir::new("pipe");
    for shown in [None, Some(Shown::OnlyOut), Some(Shown::OnlyErr)] {
        piped_files(&d);
        for (args, code, out, err) in PIPED {
            let mut command = d.dif(args);
            let Some(shown) = shown else {
                let r = command.output().unwrap();
                let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
                assert_eq!(
                    (text(&r.stdout).as_str(), r.status.code()),
                    (*out, Some(*code))
                );
                assert!(
                    text(&r.stderr).starts_with(err),
                    "{args:?}: {}",
                    text(&r.stderr)
                );
                assert_eq!(r.stderr.is_empty(), err.is_empty(), "{args:?}");
                continue;
            };
            let mut terminal = Terminal::start(&mut command, 100, shown);
            let (mut text, piped) = (
                String::new(),
                if shown == Shown::OnlyOut { err } else { out },
            );
            match (terminal.child.stdout.take(), terminal.child.stderr.take()) {
                (Some(mut pipe), None) => pipe.read_to_string(&mut text).unwrap(),
                (None, Some(mut pipe)) => pipe.read_to_string(&mut text).unwrap(),
                _ => unreachable!("one stream is a pipe"),
            };
            assert!(text.starts_with(piped), "{args:?}: {text}");
            assert_eq!(text.is_empty(), piped.is_empty(), "{args:?}: {text}");
            assert!(!text.contains(['\x1b', '✓', '✗']), "{args:?}: {text}");
            terminal.finish();
        }
    }
}

#[test]
fn json_is_the_same_in_a_terminal_and_in_a_pipe() {
    let d = Dir::new("json");
    d.file("bad.dif", TWO_ERRORS).file("math.dif", FAILING);
    for args in [
        &["check", "--json", "bad.dif"],
        &["test", "--json", "math.dif"],
        &["test", "--json", "bad.dif"],
    ] {
        let piped = d.dif(args).output().unwrap();
        let (text, code) = run(&mut d.dif(args));
        assert_eq!(text, String::from_utf8(piped.stdout).unwrap(), "{args:?}");
        assert_eq!(Some(code), piped.status.code());
    }
}

#[test]
fn no_color_keeps_the_layout_without_colours() {
    let d = Dir::new("no-color");
    piped_files(&d);
    for args in [
        &["check", "bad.dif"][..],
        &["test", "math.dif"],
        &["build", "good.dif"],
        &["-x"],
        &["fix", "bad.dif"],
    ] {
        for (name, value) in [("NO_COLOR", "1"), ("TERM", "dumb"), ("TERM", "")] {
            piped_files(&d);
            let (text, _) = run(d.dif(args).env(name, value));
            assert!(
                !text.replace(ERASE, "").contains('\x1b'),
                "{args:?} {name}: {text:?}"
            );
            assert!(
                text.contains(['✓', '✗', '·']) || args == ["-x"],
                "{args:?}: {text}"
            );
        }
    }
    // an empty NO_COLOR counts as none
    let (text, _) = run(d.dif(&["-x"]).env("NO_COLOR", ""));
    assert!(text.contains("\x1b[1m"), "{text:?}");
}

#[test]
fn without_a_utf8_locale_everything_is_ascii() {
    let d = Dir::new("ascii");
    d.file("bad.dif", TWO_ERRORS);
    for (name, value) in [("LANG", "C"), ("LC_ALL", "POSIX"), ("LANG", "")] {
        let (text, _) = run(d.dif(&["check", "bad.dif"]).env(name, value));
        assert!(text.is_ascii(), "{name}={value}: {text}");
        assert!(plain(&text).contains("\nx 2 errors\n"), "{text}");
        assert!(text.contains("gr\\u{f6}\\u{df}e"), "{text}");
    }
}

#[test]
fn nothing_from_outside_controls_the_terminal() {
    let d = Dir::new("escape");
    let evil = "\x1b]0;title\x07 \u{9b}2J \u{202e} \u{7f}";
    let name = "a\x1b[2J\u{9b}\u{202e}\n.dif";
    d.file(name, &format!("void main() {{\n\tint n = \"{evil}\"\n}}\n\ntest \"{evil}\" {{\n\tprint(\"{evil}\")\n\tassert(false)\n}}\n"));
    d.file(
        "t.dif",
        &format!("test \"{evil}\" {{\n\tprint(\"{evil}\")\n\tassert(false)\n}}\n"),
    );
    d.file(
        "fix.dif",
        &format!("void main() {{\n\tstr s = \"{evil}\";\n}}\n"),
    );
    let commands: [&[&str]; 7] = [
        &["check", name],
        &["check", evil],
        &["build", name],
        &["test", "t.dif"],
        &["fix", "fix.dif"],
        &["fmt", "--check", "."],
        &[evil, "--"],
    ];
    for args in commands {
        let (text, _) = run(&mut d.dif(args));
        let rest = without_own_sequences(&text);
        let is_raw = |c: char| (c.is_control() && c != '\n') || c == '\u{202e}';
        assert!(!rest.contains(is_raw), "{args:?}: {text:?}");
    }
    let (text, _) = run(&mut d.dif(&["check", name]));
    assert!(
        plain(&text).contains("a\\u{1b}[2J\\u{9b}\\u{202e}\\u{a}.dif:2:10\n"),
        "{text:?}"
    );
    let marked = format!("\n    |             {}\n", "^".repeat(46));
    assert!(plain(&text).contains(&marked), "{}", plain(&text));
}

/// `text` without the colours of `dif` and without its status line.
fn without_own_sequences(text: &str) -> String {
    let codes = ["0", "1", "2", "1;31", "32", "1;34"].map(|code| format!("\x1b[{code}m"));
    let text = text.replace(ERASE, "");
    codes.iter().fold(text, |text, code| text.replace(code, ""))
}

#[test]
fn a_long_line_never_wraps() {
    let d = Dir::new("long");
    let many = "x = x + 1 ".repeat(5000);
    d.file(
        "min.dif",
        &format!("void main() {{ int x = 1 {many} y = 2 {many} }}\n"),
    );
    for columns in [40, 100] {
        let terminal = Terminal::start(&mut d.dif(&["check", "min.dif"]), columns, Shown::Both);
        let text = plain(&terminal.finish().0);
        let excerpt: Vec<&str> = text.lines().filter(|l| l.contains(" | ")).collect();
        assert_eq!(excerpt.len() % 2, 0, "{text}");
        assert!(excerpt.len() >= 2, "{text}");
        assert!(
            excerpt.iter().all(|l| l.chars().count() < columns as usize),
            "{text}"
        );
    }
    let (text, _) = run(d.dif(&["check", "min.dif"]).env("COLUMNS", "50"));
    let is_short = |l: &str| !l.contains(" | ") || l.chars().count() < 50;
    assert!(plain(&text).lines().all(is_short), "{text}");
}

#[test]
fn a_long_step_shows_a_line_that_is_gone_at_the_end() {
    let d = Dir::new("live-build");
    d.file("kino.dif", HELLO);
    let mut terminal = Terminal::start(&mut d.held(&["build", "kino.dif"]), 100, Shown::Both);
    terminal.wait_for(" compiling kino.dif");
    terminal.wait_for(" s");
    d.file("go", "");
    let (text, status) = terminal.finish();
    assert_eq!(status.code(), Some(0), "{text}");
    let last = text.rsplit(ERASE).next().unwrap();
    assert!(plain(last).starts_with("✓ kino · "), "{text:?}");
    assert!(
        frames(&text).iter().all(|f| f.ends_with(" s")),
        "{:?}",
        frames(&text)
    );
    assert!(
        !text.contains("\x1b[?"),
        "the cursor stays as it is: {text:?}"
    );
}

/// Preloaded into `dif`: after the result line it holds the main thread back until the status
/// line draws again, at most for a second.
const STALL: &str = r#"#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

extern void __libc_free(void *);
static atomic_int frames;
static _Thread_local int is_result_written;

/* only for dif: the shell it starts may come with an older C library */
__attribute__((constructor)) static void keep_from_children(void) { unsetenv("LD_PRELOAD"); }

ssize_t write(int fd, const void *buf, size_t n) {
	ssize_t (*real)(int, const void *, size_t) = dlsym(RTLD_NEXT, "write");
	const char *mark = getenv("RESULT_MARK");
	ssize_t done = real(fd, buf, n);
	if (fd == 2 && mark && memmem(buf, n, " compiling ", 11))
		atomic_fetch_add(&frames, 1);
	if (fd == 2 && mark && memmem(buf, n, mark, strlen(mark)))
		is_result_written = 1;
	return done;
}

/* the first free after the result line comes when the status line's lock is open again */
void free(void *p) {
	if (is_result_written) {
		is_result_written = 0;
		int before = atomic_load(&frames);
		for (int k = 0; k < 100 && atomic_load(&frames) == before; k++)
			usleep(10000);
	}
	__libc_free(p);
}
"#;

/// Builds with a long step and a stall behind the result line; returns what follows its mark.
fn after_the_result(name: &str, compiler: &str, mark: &str) -> String {
    let d = Dir::new(name);
    d.file("kino.dif", HELLO).file("stall.c", STALL);
    let library = d.0.join("stall.so");
    let made = Command::new("cc") // not $CC: tcc knows no thread-local variables
        .args(["-shared", "-fPIC", "-o"])
        .args([&library, &d.0.join("stall.c")])
        .arg("-ldl")
        .status();
    assert!(made.unwrap().success());
    let mut command = d.dif(&["build", "kino.dif"]);
    command.env("CC", d.script("cc-stalled", compiler));
    command.env("LD_PRELOAD", &library).env("RESULT_MARK", mark);
    let mut terminal = Terminal::start(&mut command, 100, Shown::Both);
    terminal.wait_for(" compiling kino.dif");
    d.file("go", "");
    let (text, _) = terminal.finish();
    let at = text.find(mark);
    text[at.unwrap_or_else(|| panic!("no {mark} in {text:?}"))..].to_string()
}

#[test]
fn no_frame_is_drawn_after_the_result_line() {
    let after = after_the_result("late-frame", HELD, "✓");
    assert!(!after.contains(spins), "{after:?}");
}

#[test]
fn no_frame_is_drawn_after_the_message_of_a_failed_compiler() {
    let failing = HELD.replace(
        "exec \"$REAL_CC\" \"$@\"",
        "case \"$*\" in *-o*) exit 1 ;; esac",
    );
    let after = after_the_result("late-frame-failed", &failing, "✗");
    assert!(!after.contains(spins), "{after:?}");
}

#[test]
fn the_line_is_gone_before_the_program_writes() {
    let d = Dir::new("live-run");
    d.file("kino.dif", HELLO);
    let mut terminal = Terminal::start(&mut d.held(&["run", "kino.dif"]), 100, Shown::Both);
    terminal.wait_for(" compiling kino.dif");
    d.file("go", "");
    let (text, status) = terminal.finish();
    assert_eq!(status.code(), Some(0));
    assert_eq!(text.rsplit(ERASE).next(), Some("hello\n"), "{text:?}");
}

/// The first run is slow enough to show the line; the second finds the program in the store.
#[test]
fn a_program_from_the_store_is_not_compiled_in_the_line() {
    let d = Dir::new("live-stored");
    d.file("kino.dif", HELLO);
    let slow = "case \"$*\" in *-o*) sleep 0.5 ;; esac\nexec \"$REAL_CC\" \"$@\"";
    let cc = d
        .file("cc-slow", &format!("#!/bin/sh\n{slow}\n"))
        .0
        .join("cc-slow");
    std::fs::set_permissions(&cc, PermissionsExt::from_mode(0o755)).unwrap();
    let store = dif_command::new_cache_folder();
    let shown = || {
        let mut command = d.dif(&["run", "kino.dif"]);
        command.env("CC", &cc).env("XDG_CACHE_HOME", &store);
        let (text, code) = run(&mut command);
        assert_eq!(code, 0);
        assert!(text.ends_with("hello\n"), "{text:?}");
        text.contains("compiling")
    };
    assert_eq!([shown(), shown()], [true, false]);
}

#[test]
fn a_program_in_parts_counts_the_finished_ones() {
    let d = Dir::new("live-parts");
    let functions: String = (0..8)
        .map(|k| format!("int f{k}(int n) {{\n\treturn n + {k}\n}}\n\n"))
        .collect();
    d.file(
        "kino.dif",
        &format!("{functions}void main() {{\n\tprint(f0(f1(f2(f3(f4(f5(f6(f7(1))))))))) \n}}\n"),
    );
    // the last part stands still, and so does the linker
    let cc = d.script(
        "cc-parts",
        &format!(
            "case \"$*\" in *_2.c*|*_0.o*_1.o*) {} ;; esac\nexec \"$REAL_CC\" \"$@\"",
            HELD.replace("go ]", "\"go$(case \"$*\" in *_1.o*) echo 2;; esac)\" ]")
        ),
    );
    let mut command = d.dif(&["run", "kino.dif"]);
    let mut terminal = Terminal::start(
        command.env("CC", cc).env("DIF_PARTS", "3"),
        100,
        Shown::Both,
    );
    terminal.wait_for(" compiling kino.dif 2/3");
    d.file("go", "");
    terminal.wait_for(" linking kino.dif");
    d.file("go2", "");
    let (text, _) = terminal.finish();
    assert!(text.ends_with(&format!("{ERASE}29\n")), "{text:?}");
}

/// The "program" of these tests is a script: test 1 fails, the last one stands still.
const FAKE_TESTS: &str = r#"while [ "$1" != -o ]; do shift; done
cat >"$2" <<'END'
#!/bin/sh
[ $1 != 1 ] || exit 5
n=0
while [ $1 = 3 ] && [ ! -e go ] && [ $n -lt 900 ]; do sleep 0.01; n=$((n + 1)); done
END
chmod +x "$2""#;

#[test]
fn the_bar_counts_finished_and_failed_tests() {
    let d = Dir::new("live-test");
    let tests: String = (0..4)
        .map(|k| format!("test \"case {k}\" {{\n\tassert({k} < 9)\n}}\n\n"))
        .collect();
    let cc = d.file("math.dif", &tests).script("cc-tests", FAKE_TESTS);
    let mut command = d.dif(&["test", "math.dif"]);
    let mut terminal = Terminal::start(command.env("CC", cc), 100, Shown::Both);
    // colours stand between the parts of the line
    terminal.wait_for(
        " 3/4\x1b[2m · \x1b[0m\x1b[1;31m1 failed\x1b[0m\x1b[2m · \x1b[0mmath.dif \"case 3\"",
    );
    d.file("go", "");
    let (text, status) = terminal.finish();
    assert_eq!(status.code(), Some(1), "{text}");
    let frames = frames(&text);
    let stands_still = "━━━━━━━━━─── 3/4 · 1 failed · math.dif \"case 3\"";
    assert!(
        frames.iter().any(|f| f.ends_with(stands_still)),
        "{frames:?}"
    );
    let last = plain(text.rsplit(ERASE).next().unwrap());
    let expected = "✗ \"case 1\"  math.dif:5\n  exited with code 5\n\n✗ 1 failed · 3 passed · ";
    assert!(last.starts_with(expected), "{last}");
}

/// `dif test | less`: both write to the same screen.
#[test]
fn the_line_is_gone_before_something_goes_into_a_pipe() {
    let d = Dir::new("live-pipe");
    // more than a pipe takes: `dif` stands still until someone reads
    let tests = FAKE_TESTS.replace(
        "done\nEND",
        "done\nhead -c 200000 /dev/zero | tr '\\0' x\nexit 5\nEND",
    );
    let cc = d
        .file("math.dif", "test \"a\" {\n\tassert(1 < 9)\n}\n")
        .script("cc-tests", &tests.replace("$1 = 3", "$1 = 0"));
    let mut command = d.dif(&["test", "math.dif"]);
    let mut terminal = Terminal::start(command.env("CC", cc), 100, Shown::OnlyErr);
    terminal.wait_for(" 0/1");
    d.file("go", "");
    let start = Instant::now();
    while !terminal.text().ends_with(ERASE) {
        assert!(
            terminal.read() && start.elapsed() < PATIENCE,
            "{:?}",
            terminal.text()
        );
    }
    let mut out = String::new();
    let mut pipe = terminal.child.stdout.take().unwrap();
    pipe.read_to_string(&mut out).unwrap();
    assert!(
        out.starts_with("FAIL math.dif:1 test \"a\"\n"),
        "{}",
        &out[..80]
    );
}

/// Ends `dif` while a step stands still, by the keys Ctrl-C and by a signal.
fn assert_ends_clean(d: &Dir, command: &mut Command, step: &str, key: Option<&[u8]>, signal: i32) {
    let mut terminal = Terminal::start(command, 100, Shown::Both);
    terminal.wait_for(step);
    match key {
        Some(key) => terminal.master.write_all(key).unwrap(),
        None => {
            let pid = terminal.child.id().to_string();
            let sent = Command::new("kill")
                .args([&format!("-{signal}"), &pid])
                .status();
            assert!(sent.unwrap().success());
        }
    }
    let (text, status) = terminal.finish();
    assert_eq!(status.signal(), Some(signal), "{text:?}");
    assert!(is_erased(&text), "{text:?}");
    assert!(!text.contains("\x1b[?"), "{text:?}");
    let left = std::fs::read_dir(d.0.join("tmp")).unwrap().count();
    assert_eq!(left, 0, "temporary files");
}

#[test]
fn ctrl_c_and_signals_remove_the_line() {
    let d = Dir::new("signals");
    d.file("kino.dif", HELLO);
    let compiling = " compiling kino.dif";
    assert_ends_clean(
        &d,
        &mut d.held(&["build", "kino.dif"]),
        compiling,
        Some(b"\x03"),
        2,
    );
    assert_ends_clean(&d, &mut d.held(&["run", "kino.dif"]), compiling, None, 15);
    // `check` starts no compiler: a file that never comes makes it slow
    let made = Command::new("mkfifo").arg(d.0.join("pipe.dif")).status();
    assert!(made.unwrap().success());
    assert_ends_clean(
        &d,
        &mut d.dif(&["check", "pipe.dif"]),
        " checking pipe.dif",
        Some(b"\x03"),
        2,
    );
}

/// After Ctrl-S every write to the terminal waits.
#[test]
fn a_signal_ends_a_command_whose_terminal_stands_still() {
    let d = Dir::new("stopped");
    d.file("kino.dif", HELLO);
    let mut terminal = Terminal::start(&mut d.held(&["build", "kino.dif"]), 100, Shown::Both);
    terminal.wait_for(" compiling kino.dif");
    terminal.master.write_all(b"\x13").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let pid = terminal.child.id().to_string();
    let sent = Command::new("kill").args(["-15", &pid]).status();
    assert!(sent.unwrap().success());
    let start = Instant::now();
    let status = loop {
        if let Some(status) = terminal.child.try_wait().unwrap() {
            break status;
        }
        assert!(start.elapsed() < PATIENCE, "still running");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(status.signal(), Some(15));
}

#[test]
fn a_narrow_window_cuts_the_line() {
    let d = Dir::new("narrow");
    d.file("a_long_name_of_a_file.dif", HELLO);
    let mut command = d.held(&["build", "a_long_name_of_a_file.dif"]);
    let mut terminal = Terminal::start(&mut command, 24, Shown::Both);
    terminal.wait_for("…");
    d.file("go", "");
    let frames = frames(&terminal.finish().0);
    assert!(
        frames.iter().any(|f| f.contains("compiling a_long_nam…")),
        "{frames:?}"
    );
    assert!(frames.iter().all(|f| f.chars().count() <= 23), "{frames:?}");
}

/// While the compiler stands still no line comes; that it had time for one shows a second
/// command in a terminal that can show it.
#[test]
fn a_dumb_terminal_a_pipe_and_json_get_no_line() {
    let d = Dir::new("no-line");
    d.file("kino.dif", HELLO).file("math.dif", FAILING);
    let mut dumb = d.held(&["build", "kino.dif", "-o", "one"]);
    let mut json = d.held(&["test", "--json", "math.dif"]);
    let mut piped = d.held(&["build", "kino.dif", "-o", "two"]);
    let mut silent = vec![
        Terminal::start(dumb.env("TERM", "dumb"), 100, Shown::Both),
        Terminal::start(&mut json, 100, Shown::Both),
        Terminal::start(&mut piped, 100, Shown::OnlyOut),
    ];
    let start = Instant::now();
    let started = d.0.join("started");
    while std::fs::read_to_string(&started)
        .unwrap_or_default()
        .lines()
        .count()
        < 3
    {
        assert!(start.elapsed() < PATIENCE, "the compilers have not started");
        std::thread::yield_now();
    }
    let mut shown = Terminal::start(
        &mut d.held(&["build", "kino.dif", "-o", "three"]),
        100,
        Shown::Both,
    );
    shown.wait_for("compiling");
    d.file("go", "");
    let mut pipe = silent[2].child.stderr.take().unwrap();
    let mut err = String::new();
    pipe.read_to_string(&mut err).unwrap();
    assert_eq!(err, "");
    for terminal in silent {
        let (text, _) = terminal.finish();
        assert!(
            !text.contains(['\r', '\x1b']) && !text.contains(spins),
            "{text:?}"
        );
    }
}

/// A run can be slow on a loaded machine, so only runs that were short count.
#[test]
fn a_short_command_shows_no_line() {
    let d = Dir::new("short");
    d.file("kino.dif", HELLO);
    for _ in 0..20 {
        let start = Instant::now();
        let (text, _) = run(&mut d.dif(&["check", "kino.dif"]));
        if start.elapsed() < Duration::from_millis(150) {
            assert_eq!(plain(&text), "✓ kino.dif · no errors\n");
            assert!(!text.contains('\r'), "{text:?}");
        }
    }
}

/// `dif build x.dif &`: the shell and its user write there now.
#[test]
fn a_command_in_the_background_draws_no_line() {
    let d = Dir::new("background");
    d.file("kino.dif", HELLO);
    let script = r#"set -m
"$DIF" build kino.dif &
while [ ! -e started ]; do sleep 0.01; done
sleep 0.5
echo x >go
wait"#;
    let mut shell = Command::new("sh");
    let held = d.held(&[]);
    for (name, value) in held.get_envs() {
        match value {
            Some(value) => shell.env(name, value),
            None => shell.env_remove(name),
        };
    }
    shell.current_dir(&d.0).args(["-c", script]);
    shell.env("DIF", Path::new(dif_command::PATH));
    let (text, _) = run(&mut shell);
    assert!(plain(&text).contains("✓ kino · "), "{text:?}");
    assert!(frames(&text).is_empty(), "{text:?}");
}

/// Waits without reading or sleeping until the file `go` exists, at most 30 seconds.
const PROMPT: &str = "use std.fs
use std.io
use std.time

void|io.Err main() {
	io.write(\"name> \")
	str name = (try io.read_line()) ?? \"\"
	io.write(\"hello {name}...\")
	int end = time.ticks() + 30s
	while fs.info(\"go\") == err NotFound(\"go\") && time.ticks() < end: continue
	print(if time.ticks() < end: \"done\" else: \"too late\")
}
";

#[test]
fn a_program_shows_text_without_a_line_end_at_once() {
    let d = Dir::new("prompt");
    d.file("main.dif", PROMPT);
    let mut terminal = Terminal::start(&mut d.dif(&["run", "main.dif"]), 100, Shown::Both);
    terminal.wait_for("name> ");
    terminal.master.write_all("Zoë\n".as_bytes()).unwrap();
    terminal.wait_for("hello Zoë...");
    d.file("go", "");
    let (text, status) = terminal.finish();
    assert!(text.ends_with("name> Zoë\nhello Zoë...done\n"), "{text:?}");
    assert_eq!(status.code(), Some(0));
}
