//! A program whose text cannot be written says so and ends with 1 (spec §4.1): on a full disk
//! (`/dev/full`) and with a closed stdout. A reader that goes away ends it as before.
#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::Command;

mod dif_command;

const FULL: &str = "error: cannot write to stdout: No space left on device\n";
const CLOSED: &str = "error: cannot write to stdout: Bad file descriptor\n";

/// Builds the program `src` as `program` in a folder of its own.
fn built(src: &str) -> PathBuf {
    let dir = dif_command::new_cache_folder();
    std::fs::write(dir.join("main.dif"), src).unwrap();
    let mut dif = dif_command::dif();
    let build = dif.args(["build", "main.dif", "-o", "program"]);
    let out = build.current_dir(&dir).output().unwrap();
    assert!(out.status.success(), "{src}\n{out:?}");
    dir
}

/// stdout, stderr and the exit code of a line for the shell.
fn shell(dir: &Path, line: &str) -> (String, String, Option<i32>) {
    let mut sh = Command::new("sh");
    let sh = sh.args(["-c", line]).current_dir(dir);
    let out = sh
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .output()
        .unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (text(out.stdout), text(out.stderr), out.status.code())
}

fn in_main(body: &str) -> String {
    format!(
        "use std.io\nuse std.os\nuse std.process\nuse std.time\n\nvoid|str main() {{\n{body}\n}}\n"
    )
}

/// `body` on a full and on a closed stdout gives `after` behind the message, and `code`.
fn cannot_write(body: &str, after: &str, code: i32) {
    let dir = built(&in_main(body));
    for (to, reason) in [("> /dev/full", FULL), (">&-", CLOSED)] {
        // a program that does not notice may run for ever
        let got = shell(&dir, &format!("timeout 20 ./program {to}"));
        let want = (String::new(), format!("{reason}{after}"), Some(code));
        assert_eq!(got, want, "{body} {to}");
    }
}

#[test]
fn lost_text_is_an_error_at_every_end_of_the_program() {
    for body in [
        "\tprint(\"hello\")",
        "\tprint(7)",
        "\tprint(true)",
        "\tio.write(\"no line end\")",
        "\tprint(1)\n\tos.exit(0)",
        "\tprint(1)\n\tos.exit(3)",
    ] {
        cannot_write(body, "", 1);
    }
    let without_result = built("void main() {\n\tprint(1)\n}\n");
    let got = shell(&without_result, "./program > /dev/full");
    assert_eq!(got, (String::new(), FULL.into(), Some(1)));
}

#[test]
fn a_program_ends_where_the_text_is_lost() {
    for body in [
        // the buffer is full long before the end, for each way to write
        "\twhile true: print(\"a line of text\")",
        "\twhile true: print(7)",
        "\twhile true: print(false)",
        "\twhile true: io.write(\"text\")",
        "\twhile true: print(\"\")",
        // and it is written before these
        "\tprint(1)\n\tio.eprint(\"not reached\")",
        "\tprint(1)\n\ttime.sleep(1h)",
        "\tprint(1)\n\t_ = io.read_line()\n\tio.eprint(\"not reached\")",
        "\tprint(1)\n\tswitch process.run([\"sh\", \"-c\", \"echo not reached >&2\"]) {\n\tcase ok _: return\n\tcase err _: return\n\t}",
    ] {
        cannot_write(body, "", 1);
    }
}

#[test]
fn an_error_of_main_and_a_panic_keep_their_message_and_code() {
    cannot_write(
        "\tprint(1)\n\treturn err(\"no seat\")",
        "error: no seat\n",
        1,
    );
    let dir = built(&in_main("\tprint(1)\n\t[]int xs = []\n\tprint(xs[3])"));
    for to in ["> /dev/full", ">&-"] {
        let (_, err, code) = shell(&dir, &format!("./program {to}"));
        let panic = "panic: index 3 out of bounds for length 0 (main.dif:9:10)\n";
        assert_eq!((err.as_str(), code), (panic, Some(2)), "{to}");
    }
}

#[test]
fn nothing_to_write_is_no_error() {
    let dir = built(&in_main("\tio.eprint(\"only here\")"));
    for to in ["> /dev/full", ">&-"] {
        let got = shell(&dir, &format!("./program {to}"));
        assert_eq!(got, (String::new(), "only here\n".into(), Some(0)), "{to}");
    }
}

#[test]
fn a_stderr_that_cannot_be_written_changes_nothing() {
    let dir = built(&in_main("\tio.eprint(\"lost\")\n\tprint(\"kept\")"));
    for to in ["2> /dev/full", "2>&-"] {
        let got = shell(&dir, &format!("./program {to}"));
        assert_eq!(got, ("kept\n".into(), String::new(), Some(0)), "{to}");
    }
    let both = shell(&dir, "./program > /dev/full 2> /dev/full");
    assert_eq!(both, (String::new(), String::new(), Some(1)));
}

#[test]
fn a_reader_that_goes_away_ends_the_program_by_its_signal() {
    let dir = built(&in_main("\twhile true: print(\"line\")"));
    // the code of the program goes to the file, as a pipeline has that of `head`
    let line = "{ ./program; echo $? > code; } | head -n 1; cat code";
    assert_eq!(
        shell(&dir, line),
        ("line\n141\n".into(), String::new(), Some(0))
    );
}

#[test]
fn dif_run_gives_the_message_and_the_code() {
    let dir = built(&in_main("\tprint(\"hello\")"));
    let run = format!("{} run main.dif", dif_command::PATH);
    let full = shell(&dir, &format!("{run} > /dev/full"));
    assert_eq!(full, (String::new(), FULL.into(), Some(1)));
    assert_eq!(
        shell(&dir, &run),
        ("hello\n".into(), String::new(), Some(0))
    );
}

#[test]
fn a_command_of_dif_says_that_its_text_is_lost() {
    let dir = dif_command::new_cache_folder();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write("good.dif", "test \"a\" {\n\tassert(true)\n}\n");
    write("wrong.dif", "void main() {\n\tprint(x)\n\tprint(y)\n}\n");
    write("semicolon.dif", "void main() {\n\tprint(1);\n}\n");
    write("loose.dif", "void main() {\n\tprint( 1)\n}\n");
    for command in [
        "doc",
        "doc json",
        "llms",
        "version",
        "test good.dif",
        "test --json good.dif",
        "check --json wrong.dif",
        "fmt --check loose.dif",
        "fmt loose.dif",
        "fix semicolon.dif",
    ] {
        let line = format!("{} {command}", dif_command::PATH);
        let lost = "dif: cannot write to stdout: No space left on device (os error 28)\n";
        let full = shell(&dir, &format!("{line} > /dev/full"));
        assert_eq!(full, (String::new(), lost.into(), Some(1)), "{command}");
        // nobody reads: no message, and the code is that of the command
        let (_, err, _) = shell(&dir, &format!("{line} | true"));
        assert_eq!(err, "", "{command}");
    }
    // the work is done all the same
    let changed = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
    assert!(changed("semicolon.dif").contains("\tprint(1)\n"));
    assert!(changed("loose.dif").contains("print(1)\n"));
}
