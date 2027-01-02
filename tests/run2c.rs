//! Part 2c at run time: aborts (R14), stdin, files, arguments, the environment and the exit
//! codes of the driver. Programs are built with all warnings as errors; with `DIF_SAN=1`
//! also under AddressSanitizer and UBSan, leaks included.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

mod dif_command;

fn work(name: &str) -> PathBuf {
    // a counter in the name: two builds never share a directory, whatever names tests pass
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let k = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dif-run2c-{}-{k}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Every build gets its own directory, so two tests may use the same name.
fn build(name: &str, src: &str) -> (PathBuf, PathBuf) {
    let c = dif::compile("main.dif", src.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}"));
    let dir = work(name);
    let (c_file, exe) = (dir.join("main.c"), dir.join("main"));
    std::fs::write(&c_file, c).unwrap();
    let san: &[&str] = if std::env::var_os("DIF_SAN").is_some() {
        &[
            "-fno-wrapv",
            "-fsanitize=address,undefined",
            "-fno-sanitize-recover=undefined",
            "-g",
        ]
    } else {
        &["-Werror"]
    };
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let out = Command::new(cc)
        .args(["-std=c11", "-O2", "-ffp-contract=off", "-Wall", "-Wextra"])
        .args(san)
        .arg("-o")
        .arg(&exe)
        .arg(&c_file)
        .arg("-lm")
        .output()
        .expect("a C compiler (cc) is needed for these tests");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    (dir, exe)
}

struct Run {
    out: String,
    err: String,
    code: i32,
}

/// Builds and runs a program with `stdin` (bytes), arguments and extra environment.
fn run_with(name: &str, src: &str, stdin: &[u8], args: &[&str], env: &[(&str, &str)]) -> Run {
    let (dir, exe) = build(name, src);
    let mut child = Command::new(&exe)
        .args(args)
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    let r = child.wait_with_output().unwrap();
    let _ = std::fs::remove_dir_all(dir);
    Run {
        out: String::from_utf8_lossy(&r.stdout).into_owned(),
        err: String::from_utf8_lossy(&r.stderr).into_owned(),
        code: r.status.code().unwrap_or(-1),
    }
}

fn run(name: &str, src: &str) -> Run {
    run_with(name, src, b"", &[], &[])
}

fn in_main(body: &str) -> String {
    let lines: Vec<String> = body.lines().map(|l| format!("    {l}")).collect();
    format!("void main() {{\n{}\n}}\n", lines.join("\n"))
}

#[test]
fn aborts_of_part_2c() {
    // (program text, message with position); line 1 of the program is `void main() {`
    let cases = [
        (
            "u8 a = 200\nu8 b = 100\nprint(a + b)",
            "integer overflow in +: 200 + 100 (main.dif:4:13)",
        ),
        (
            "i8 a = -128\ni8 b = -1\nprint(a / b)",
            "integer overflow in /: -128 / -1 (main.dif:4:13)",
        ),
        (
            "i8 a = -128\nprint(-a)",
            "integer overflow in -: -(-128) (main.dif:3:11)",
        ),
        (
            "u8 a = 1\nu8 w = 8\nprint(a << w)",
            "shift by 8 out of range 0..7 (main.dif:4:13)",
        ),
        (
            "i32 m = -2147483648\nprint(m.abs())",
            "integer overflow in abs: -2147483648 (main.dif:3:13)",
        ),
        (
            "u64 n = 18446744073709551615\nn -= 1\nn *= 3\nprint(n)",
            "integer overflow in *: 18446744073709551614 * 3 (main.dif:4:7)",
        ),
        (
            "int n = 4000000000000000000\nn *= 3\nprint(n)",
            "integer overflow in *: 4000000000000000000 * 3 (main.dif:3:7)",
        ),
        (
            "int z = 0\nprint(10 / z)",
            "division by zero (main.dif:3:14)",
        ),
        (
            "[]int xs = [1, 2, 3]\nint i = -1\nprint(xs[i])",
            "index -1 out of bounds for length 3 (main.dif:4:13)",
        ),
        (
            "[]int a = [1, 2, 3]\nint i = 3\nprint(a[i])",
            "index 3 out of bounds for length 3 (main.dif:4:12)",
        ),
        (
            "[]int xs = [1]\nxs[1] = 2\nprint(xs)",
            "index 1 out of bounds for length 1 (main.dif:3:7)",
        ),
        (
            "[]int xs = [1]\nprint(xs.remove(1))\nprint(xs)",
            "index 1 out of bounds for length 1 (main.dif:3:14)",
        ),
        (
            "[]int xs = [1]\nxs.insert(2, 5)\nprint(xs)",
            "insert index 2 out of bounds for length 1 (main.dif:3:8)",
        ),
        (
            "[]int xs = [1, 2]\nprint(xs.slice(1, 3))",
            "slice 1..3 out of bounds for length 2 (main.dif:3:14)",
        ),
        (
            "[]int xs = [1, 2]\nprint(xs.slice(2, 1))",
            "slice 2..1 out of bounds for length 2 (main.dif:3:14)",
        ),
        (
            "[]int a = [1, 2]\nint k = -1\nprint(a.slice(k, 1))",
            "slice -1..1 out of bounds for length 2 (main.dif:4:13)",
        ),
        (
            "[]int a = [1, 2, 3]\nprint(a[3])",
            "index 3 out of bounds for length 3 (main.dif:3:12)",
        ),
        (
            "[]int xs = [1, 2]\nprint(xs.slice(3))",
            "slice 3..2 out of bounds for length 2 (main.dif:3:14)",
        ),
        (
            "[]int xs = [1, 2]\nprint(xs.slice(-1))",
            "slice -1..2 out of bounds for length 2 (main.dif:3:14)",
        ),
        (
            "for int x in [1, 2].slice(3): print(x)",
            "slice 3..2 out of bounds for length 2 (main.dif:2:25)",
        ),
        (
            "print(\"ab\".slice(3))",
            "slice 3..2 out of bounds for length 2 (main.dif:2:16)",
        ),
        (
            "print(\"äö\".slice(1))",
            "slice 1..4 is not on character boundaries (main.dif:2:16)",
        ),
        (
            "str sep = \"\"\nprint(\"ab\".split_once(sep))",
            "split_once needs a non-empty separator (main.dif:3:16)",
        ),
        (
            "print(\"ab\".slice(0, 3))",
            "slice 0..3 out of bounds for length 2 (main.dif:2:16)",
        ),
        (
            "print(\"äö\".slice(1, 2))",
            "slice 1..2 is not on character boundaries (main.dif:2:16)",
        ),
        (
            "str s = \"hallo\"\nprint(s[5])",
            "index 5 out of bounds for length 5 (main.dif:3:12)",
        ),
        (
            "str s = \"hallo\"\nint i = -1\nprint(s[i])",
            "index -1 out of bounds for length 5 (main.dif:4:12)",
        ),
        (
            "str s = \"\"\nprint(s[0])",
            "index 0 out of bounds for length 0 (main.dif:3:12)",
        ),
        (
            "print(\"häß\"[2])",
            "index 2 is not on a character boundary (main.dif:2:16)",
        ),
        (
            "print(\"a€\"[3])",
            "index 3 is not on a character boundary (main.dif:2:15)",
        ),
        (
            "print(repeat(0, -1))",
            "repeat count -1 is negative (main.dif:2:11)",
        ),
        (
            "print(\"a\".repeat(-2))",
            "repeat count -2 is negative (main.dif:2:15)",
        ),
        (
            "f64 x = 1.5\nint d = 21\nprint(x.fixed(d))",
            "fixed: 21 digits, at most 20 (main.dif:4:13)",
        ),
        (
            "f64 x = 1.5\nint d = -1\nprint(x.fixed(d))",
            "fixed: -1 digits, at least 0 (main.dif:4:13)",
        ),
        (
            "print(\"a\".split(\"\"))",
            "split needs a non-empty separator (main.dif:2:15)",
        ),
        (
            "print(\"a\".replace(\"\", \"b\"))",
            "replace needs a non-empty text to find (main.dif:2:15)",
        ),
        (
            "int n = 300\nprint(u8(n))",
            "300 does not fit in u8 (main.dif:3:11)",
        ),
        (
            "int n = -1\nprint(u64(n))",
            "-1 does not fit in u64 (main.dif:3:11)",
        ),
        (
            "f64 x = 2.5\nprint(int(x))",
            "2.5 is not an exact int (main.dif:3:11)",
        ),
        (
            "f64 x = 0.0 / 0.0\nprint(i8(x))",
            "NaN is not an exact i8 (main.dif:3:11)",
        ),
        (
            "f64 x = 1e30\nprint(int(x))",
            "1e30 does not fit in int (main.dif:3:11)",
        ),
        (
            "int n = 9007199254740993\nprint(f64(n))",
            "9007199254740993 is not an exact f64 (main.dif:3:11)",
        ),
        (
            "int n = 55296\nprint(rune(n))",
            "55296 is not a valid rune (main.dif:3:11)",
        ),
        (
            "map[f64]int m = {}\nm[0.0 / 0.0] = 1\nprint(m)",
            "NaN cannot be a map key (main.dif:3:6)",
        ),
        (
            "map[f64]int m = {}\nprint(m[0.0 / 0.0])",
            "NaN cannot be a map key (main.dif:3:12)",
        ),
        (
            "map[f64]int m = {}\nprint(m.has(0.0 / 0.0))",
            "NaN cannot be a map key (main.dif:3:13)",
        ),
        (
            "map[f64]int m = {}\nprint(m.remove(0.0 / 0.0))\nprint(m)",
            "NaN cannot be a map key (main.dif:3:13)",
        ),
        (
            "map[[]f64]int m = {}\nprint(m[[1.0, 0.0 / 0.0]])",
            "NaN cannot be a map key (main.dif:3:12)",
        ),
        ("assert(1 > 2)", "assertion failed: 1 > 2 (main.dif:2:5)"),
        (
            "int x = 3\nassert(x == 4 ||\n    x == 5)",
            "assertion failed: x == 4 || x == 5 (main.dif:3:5)\n    x = 3",
        ),
        (
            "os.exit(256)",
            "exit code 256 out of range 0..255 (main.dif:2:8)",
        ),
    ];
    let mut bad = Vec::new();
    for (k, (body, msg)) in cases.iter().enumerate() {
        let needs_os = body.contains("os.");
        let src = if needs_os {
            format!("use std.os\n\n{}", in_main(body))
        } else {
            in_main(body)
        };
        // `use` lines shift the positions by two lines
        let shift = if needs_os { 2 } else { 0 };
        let want = if shift == 0 {
            msg.to_string()
        } else {
            msg.replace("main.dif:2:", "main.dif:4:")
        };
        let r = run(&format!("abort{k}"), &src);
        if (r.out.as_str(), r.err.as_str(), r.code) != ("", format!("panic: {want}\n").as_str(), 2)
        {
            bad.push(format!(
                "{body}\n  want {want}\n  got  {:?} {}",
                r.err, r.code
            ));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn overlapping_mut_elements_abort() {
    let src = r#"void swap(mut int a, mut int b) {
    int t = a
    a = b
    b = t
}

void main() {
    []int xs = [1, 2, 3]
    int i = 0
    for int j in [1, 2, 0] {
        swap(mut xs[i], mut xs[j])
        print(xs)
    }
}
"#;
    let r = run("overlap", src);
    assert_eq!(r.out, "[2, 1, 3]\n[3, 1, 2]\n");
    assert_eq!(
        r.err,
        "panic: overlapping mut arguments: index 0 (main.dif:11:9)\n"
    );
    assert_eq!(r.code, 2);
}

#[test]
fn out_of_memory_has_no_position() {
    // AddressSanitizer refuses such a request itself, with its own report
    if std::env::var_os("DIF_SAN").is_some() {
        return;
    }
    // a list of 4 * 10^12 lists cannot be allocated (R14)
    let src = in_main("[]int z = [0, 0, 0, 0, 0, 0, 0, 0]\n[][]int big = repeat(z, 4000000000000)\nprint(big.len())");
    let r = run("oom", &src);
    assert_eq!(r.out, "");
    assert_eq!(r.err, "panic: out of memory (main.dif)\n");
    assert_eq!(r.code, 2);
}

const LINES: &str = r#"use std.io

void|io.Err main() {
    int n = 0
    for int i, str line in try io.lines() {
        print("{i}: [{line}]")
        n += 1
        if line == "stop" {
            break
        }
    }
    ?str next = try io.read_line()
    print(next)
    for str rest in try io.lines() {
        print("rest [{rest}]")
    }
    print(try io.read_line())
    print(n)
}
"#;

#[test]
fn stdin_is_one_stream_of_lines() {
    let r = run_with("lines", LINES, b"a\r\nb\n\nstop\nafter\r\nlast\r", &[], &[]);
    assert_eq!(
        r.out,
        "0: [a]\n1: [b]\n2: []\n3: [stop]\nsome(\"after\")\nrest [last]\nnone\n4\n"
    );
    assert_eq!((r.err.as_str(), r.code), ("", 0));
    let r = run_with("lines0", LINES, b"", &[], &[]);
    assert_eq!(r.out, "none\nnone\n0\n");
}

#[test]
fn invalid_utf8_on_stdin_is_an_error_and_ends_the_loop() {
    let src = r#"use std.io

void|io.Err main() {
    for str|io.Err line in io.lines() {
        print(line)
    }
    print("next: {io.read_line()}")
}
"#;
    let r = run_with("badline", src, b"ok\n\xff\xfe\nnext line\n", &[], &[]);
    assert_eq!(
        r.out,
        "ok(\"ok\")\nerr(Err.InvalidUtf8(\"<stdin>\"))\nnext: ok(some(\"next line\"))\n"
    );
    let src = r#"use std.io

void|io.Err main() {
    for str line in try io.lines() {
        print(line)
    }
}
"#;
    let r = run_with("badline2", src, b"ok\n\xff\n", &[], &[]);
    assert_eq!(r.out, "ok\n");
    assert_eq!(r.err, "error: <stdin> holds text that is not UTF-8\n");
    assert_eq!(r.code, 1);
}

#[test]
fn files_args_env_and_exit() {
    let dir = work("filesdata");
    let path = dir.join("out.txt");
    let path = path.to_str().unwrap();
    let src = r#"use std.io
use std.os

void|io.Err main() {
    []str args = os.args()
    str path = args[0]
    try io.write_file(path, "one\ntwo\n")
    str text = try io.read_file(path)
    print(text.lines())
    switch io.read_file("{path}.missing") {
    case ok(t):
        print(t)
    case err(e):
        print(e)
    }
    switch io.write_file("/nonexistent-dir/x", "a") {
    case ok:
        print("written")
    case err(e):
        print(e)
    }
    print(args.len())
    print(os.env("DIF_TEST_VAR") ?? "unset")
    print(os.env("DIF_TEST_EMPTY"))
    print(os.env("DIF_NO_SUCH_VARIABLE"))
    io.eprint("to stderr")
    io.eprint([1, 2])
    os.exit(args.len() + 1)
}
"#;
    let r = run_with(
        "files",
        src,
        b"",
        &[path, "second"],
        &[("DIF_TEST_VAR", "set"), ("DIF_TEST_EMPTY", "")],
    );
    let missing = format!("{path}.missing");
    assert_eq!(
        r.out,
        format!("[\"one\", \"two\"]\nErr.NotFound(\"{missing}\")\nErr.NotFound(\"/nonexistent-dir/x\")\n2\nset\nsome(\"\")\nnone\n")
    );
    assert_eq!(r.err, "to stderr\n[1, 2]\n");
    assert_eq!(r.code, 3);
    // a file that is not UTF-8 is an error, never a replacement
    std::fs::write(path, b"\xff\xfe").unwrap();
    let src = r#"use std.io
use std.os

void main() {
    []str args = os.args()
    switch io.read_file(args[0]) {
    case ok(t):
        print(t)
    case err(e):
        print(e)
    }
}
"#;
    let r = run_with("badfile", src, b"", &[path], &[]);
    assert_eq!(r.out, format!("Err.InvalidUtf8(\"{path}\")\n"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn invalid_utf8_in_arguments_and_environment_aborts() {
    use std::os::unix::ffi::OsStrExt;
    let (dir, exe) = build(
        "badargs",
        "use std.os\n\nvoid main() {\n    print(\"start\")\n    print(os.args())\n}\n",
    );
    let r = Command::new(&exe)
        .arg("ok")
        .arg(std::ffi::OsStr::from_bytes(b"\xff"))
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&r.stdout), "start\n");
    assert_eq!(
        String::from_utf8_lossy(&r.stderr),
        "panic: invalid UTF-8 in argument 1 (main.dif:5:14)\n"
    );
    assert_eq!(r.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(dir);
    let (dir, exe) = build(
        "badenv",
        "use std.os\n\nvoid main() {\n    print(os.env(\"BAD\"))\n}\n",
    );
    let r = Command::new(&exe)
        .env("BAD", std::ffi::OsStr::from_bytes(b"\xff"))
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&r.stderr),
        "panic: invalid UTF-8 in environment variable BAD (main.dif:4:14)\n"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn driver_links_the_math_library() {
    // `%` on f64 is fmod, `floor` and `round` are libm too: `dif build` must pass -lm
    let dir = work("libm");
    let src = dir.join("m.dif");
    std::fs::write(
        &src,
        "void main() {\n    f64 x = 7.5\n    print(x % 2)\n    print(x.floor())\n    print(x.round())\n    print((2.0).sqrt())\n}\n",
    )
    .unwrap();
    let exe = dir.join("m");
    let r = dif_command::dif()
        .args(["build"])
        .arg(&src)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let r = Command::new(&exe).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&r.stdout),
        "1.5\n7\n8\n1.4142135623730951\n"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn driver_exit_code_3_is_a_c_compiler_that_rejects_the_code() {
    let dir = work("exit3");
    let cc = dir.join("fakecc");
    std::fs::write(
        &cc,
        "#!/bin/sh\n[ \"$1\" = \"--version\" ] && exit 0\necho 'fake error' >&2\nexit 1\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&cc, std::fs::Permissions::from_mode(0o755)).unwrap();
    let hello = format!("{}/examples/hello.dif", env!("CARGO_MANIFEST_DIR"));
    let r = dif_command::dif()
        .args(["run", &hello])
        .env("CC", &cc)
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(3));
    let err = String::from_utf8_lossy(&r.stderr);
    assert!(
        err.contains("internal error") && err.contains("fake error"),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_million_pushes_take_less_than_50_ms() {
    if std::env::var_os("DIF_SAN").is_some() {
        return; // sanitizers make everything slower; the limit is for the real program
    }
    let src = "void main() {\n    []int xs = []\n    for int i in range(1000000) {\n        xs.push(i)\n    }\n    print(xs.len())\n}\n";
    let (dir, exe) = build("push", src);
    let best = (0..5)
        .map(|_| {
            let start = std::time::Instant::now();
            let r = Command::new(&exe).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&r.stdout), "1000000\n");
            start.elapsed()
        })
        .min()
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
    assert!(best.as_millis() < 50, "1 000 000 pushes took {best:?}");
}

#[test]
fn a_place_is_evaluated_before_the_value_and_checked_after_it() {
    let src = r#"int f(int i) {
    print("f {i}")
    return i
}

int g(mut []int xs, int v) {
    print("g")
    _ = xs.pop()
    _ = xs.pop()
    return v
}

void main() {
    []int xs = [1, 2, 3]
    xs[f(1)] += g(mut xs, 10)
    print(xs)
}
"#;
    let r = run("order", src);
    assert_eq!(r.out, "f 1\ng\n");
    assert_eq!(
        r.err,
        "panic: index 1 out of bounds for length 1 (main.dif:15:7)\n"
    );
    assert_eq!(r.code, 2);
    let src = src.replace("xs[f(1)] += g(mut xs, 10)", "xs[f(0)] = g(mut xs, 10)");
    let r = run("order2", &src);
    assert_eq!(
        (r.out.as_str(), r.err.as_str(), r.code),
        ("f 0\ng\n[10]\n", "", 0)
    );
}

#[test]
fn swap_and_map_add() {
    let r = run(
        "swapadd",
        &in_main("[]int xs = [1, 2, 3]\nxs.swap(0, 2)\nxs.swap(1, 1)\nprint(xs)\n[]int ys = xs\nys.swap(0, 1)\nprint(\"{xs} {ys}\")\n[]str a = [\"a\", \"b\"]\na.swap(1, 0)\nprint(a)\nmap[str]int m = {}\nm.add(\"a\", 2)\nm.add(\"b\", -1)\nm.add(\"a\", 3)\nprint(m)\nmap[int]f64 f = {}\nf.add(1, 1.5)\nf.add(1, 1.5)\nprint(f)"),
    );
    assert_eq!(r.err, "");
    assert_eq!(
        r.out,
        "[3, 2, 1]\n[3, 2, 1] [2, 3, 1]\n[\"b\", \"a\"]\n{\"a\": 5, \"b\": -1}\n{1: 3}\n"
    );
    for (body, msg) in [
        (
            "[]int xs = [1, 2]\nxs.swap(0, 2)\nprint(xs)",
            "index 2 out of bounds for length 2 (main.dif:3:8)",
        ),
        (
            "[]int xs = []\nxs.swap(0, 0)\nprint(xs)",
            "index 0 out of bounds for length 0 (main.dif:3:8)",
        ),
        (
            "[]int xs = [1, 2]\nint i = -1\nxs.swap(i, 1)\nprint(xs)",
            "index -1 out of bounds for length 2 (main.dif:4:8)",
        ),
        (
            "map[str]u8 m = {}\nm.add(\"a\", 200)\nm.add(\"a\", 100)\nprint(m)",
            "integer overflow in +: 200 + 100 (main.dif:4:7)",
        ),
        (
            "map[str]int m = {\"a\": 9223372036854775807}\nm.add(\"a\", 1)\nprint(m)",
            "integer overflow in +: 9223372036854775807 + 1 (main.dif:3:7)",
        ),
    ] {
        let r = run("swapabort", &in_main(body));
        assert_eq!(r.err, format!("panic: {msg}\n"), "{body}");
        assert_eq!(r.code, 2);
    }
}

#[test]
fn read_lines_and_write_lines() {
    let dir = work("linesdata");
    let path = dir.join("l.txt");
    let (path, bad) = (path.to_str().unwrap(), dir.join("bad.txt"));
    std::fs::write(&bad, b"a\xffb\n").unwrap();
    let crlf = dir.join("crlf.txt");
    std::fs::write(&crlf, b"x\r\n\r\ny\nz\r").unwrap();
    let src = r#"use std.io
use std.os

void|io.Err main() {
    []str a = os.args()
    try io.write_lines(a[0], ["one", "", "three"])
    print(try io.read_lines(a[0]))
    str raw = try io.read_file(a[0])
    print(raw.len())
    try io.write_lines(a[0], [])
    print(try io.read_lines(a[0]))
    print(try io.read_lines(a[2]))
    switch io.read_lines(a[1]) {
    case ok(ls):
        print(ls)
    case err(e):
        print(e)
    }
    switch io.read_lines("{a[0]}.missing") {
    case ok(ls):
        print(ls)
    case err(e):
        print(e)
    }
    switch io.write_lines("/nonexistent-dir/x", ["a"]) {
    case ok:
        print("written")
    case err(e):
        print(e)
    }
}
"#;
    let r = run_with(
        "lines",
        src,
        b"",
        &[path, bad.to_str().unwrap(), crlf.to_str().unwrap()],
        &[],
    );
    assert_eq!(r.err, "");
    assert_eq!(
        r.out,
        format!(
            "[\"one\", \"\", \"three\"]\n11\n[]\n[\"x\", \"\", \"y\", \"z\"]\nErr.InvalidUtf8(\"{}\")\nErr.NotFound(\"{path}.missing\")\nErr.NotFound(\"/nonexistent-dir/x\")\n",
            bad.display()
        )
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// A program that recurses too deep ends with a message and exit code 2, not silently.
/// (Under a sanitizer the sanitizer reports it instead.)
#[test]
fn stack_overflow_has_a_message() {
    if std::env::var_os("DIF_SAN").is_some() {
        return;
    }
    let src = "int down(int n) {\n    if n == 0 {\n        return 0\n    }\n    return 1 + down(n - 1)\n}\n\nvoid main() {\n    print(\"start\")\n    print(down(100000000))\n}\n";
    let r = run("stack", src);
    assert_eq!(r.out, "start\n");
    assert_eq!(r.err, "panic: stack overflow\n");
    assert_eq!(r.code, 2);
}

/// The word count example passes the tests of the evaluation task `wordcount`.
#[test]
fn wordcount_example_passes_the_task_tests() {
    let root = env!("CARGO_MANIFEST_DIR");
    let src = std::fs::read_to_string(format!("{root}/examples/wordcount.dif")).unwrap();
    let dir = format!("{root}/eval/tasks/wordcount/tests");
    let mut n = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_some_and(|x| x == "in") {
            let stdin = std::fs::read(&p).unwrap();
            let want = std::fs::read_to_string(p.with_extension("out")).unwrap();
            let r = run_with("wordcount", &src, &stdin, &[], &[]);
            assert_eq!((r.out, r.err, r.code), (want, String::new(), 0), "{p:?}");
            n += 1;
        }
    }
    assert!(n >= 8);
}

#[test]
fn textparser_example_prints_sorted_entries_and_errors() {
    let root = env!("CARGO_MANIFEST_DIR");
    let src = std::fs::read_to_string(format!("{root}/examples/textparser.dif")).unwrap();
    let input = b"# settings\nname = \"demo\"\n\nport = 8080\ndebug = true\nretries = three\nbroken line\n = 4\nalpha = -3\n";
    let r = run_with("textparser", &src, input, &[], &[]);
    let want = "alpha = -3 (int)\ndebug = true (bool)\nname = \"demo\" (str)\nport = 8080 (int)\n\
error: line 6: cannot read `three` as int, bool or quoted text\n\
error: line 7: expected key = value\nerror: line 8: the key is empty\n";
    assert_eq!((r.out.as_str(), r.err.as_str(), r.code), (want, "", 0));
}

#[test]
fn kino_example_session_matches_golden_output() {
    let root = env!("CARGO_MANIFEST_DIR");
    let src = std::fs::read_to_string(format!("{root}/examples/kino.dif")).unwrap();
    let input =
        b"b 3 5\nb 3 5\nb 6 1\nb 3\nb 3 x\ng 4\ng 9\ng 8\ns 3 5\ns 3 5\np\nhilfe\n\nt\nq\nb 1 1\n";
    let r = run_with("kino", &src, input, &[], &[]);
    let help = "Befehle: b <reihe> <platz> | g <n> | s <reihe> <platz> | p | t | q";
    let want = format!(
        "{help}\nReihe 3, Platz 5 gebucht.\nFehler: Reihe 3, Platz 5 ist schon besetzt.\n\
Fehler: Reihe 6, Platz 1 gibt es nicht.\nFehler: `b` braucht mehr Zahlen.\n\
Fehler: `x` ist keine Zahl.\nGruppe (4) gebucht: Reihe 1, Plätze 1 bis 4.\n\
Fehler: Gruppengröße muss 1 bis 8 sein, nicht 9.\nGruppe (8) gebucht: Reihe 2, Plätze 1 bis 8.\n\
Reihe 3, Platz 5 storniert.\nFehler: Reihe 3, Platz 5 ist gar nicht gebucht.\n\
\x20        1 2 3 4 5 6 7 8   (. frei, X belegt)\nReihe 1: X X X X . . . .\nReihe 2: X X X X X X X X\n\
Reihe 3: . . . . . . . .\nReihe 4: . . . . . . . .\nReihe 5: . . . . . . . .\n{help}\n{help}\n\
Tickets verkauft: 12 von 40, Auslastung: 30.0 %\nTickets verkauft: 12 von 40, Auslastung: 30.0 %\n"
    );
    assert_eq!(
        (r.out.as_str(), r.err.as_str(), r.code),
        (want.as_str(), "", 0)
    );
}

/// A loop directly over `range(…)` counts and builds no list: the C has no call of `dif_range`
/// (its definition is written `dif_range, (`), and 10^9 steps run under a 64 MB address-space limit,
/// where the list alone would need 8 GB. `range` as a value builds the list (R11, §4.1).
#[test]
fn range_loop_builds_no_list() {
    let calls = |src: &str| {
        let c = dif::compile("main.dif", src.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}"));
        c.matches("dif_range(").count()
    };
    let lp =
        in_main("int s = 0\nfor int i in range(1000000000) {\n    s = s.wrap_add(i)\n}\nprint(s)");
    assert_eq!(calls(&lp), 0);
    // index and value: still a count
    assert_eq!(
        calls(&in_main(
            "for int i, int x in range(3) {\n    print(i + x)\n}"
        )),
        0
    );
    assert_eq!(calls(&in_main("print(range(3))")), 1);
    if std::env::var_os("DIF_SAN").is_some() {
        return; // the sanitizers reserve a large address space
    }
    let (dir, exe) = build("rangeloop", &lp);
    let r = Command::new("sh")
        .arg("-c")
        .arg("ulimit -v 65536 && exec \"$0\"")
        .arg(&exe)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
    let out = String::from_utf8_lossy(&r.stdout);
    assert_eq!(
        (out.trim(), r.status.code()),
        ("499999999500000000", Some(0))
    );
}

#[test]
fn captures_inside_lines_loops() {
    let src = r#"use std.io

void|io.Err main() {
    int n = 7
    void|io.Err() f = () {
        for str l in try io.lines() {
            print("{l} {n}")
        }
        for str|io.Err r in io.lines() {
            print(n)
        }
    }
    try f()
}
"#;
    let r = run_with("capture-lines", src, b"a\nb\n", &[], &[]);
    assert_eq!(r.out, "a 7\nb 7\n");
    assert_eq!((r.err.as_str(), r.code), ("", 0));
}

fn assert_error(name: &str, src: &str) -> String {
    let r = run(name, src);
    assert_eq!((r.out.as_str(), r.code), ("", 2), "{}", r.err);
    r.err
}

#[test]
fn a_failed_assert_shows_each_evaluated_operand_once() {
    let src = r#"struct P {
    str name
    int n
}

enum Shape {
    Dot,
    Named(str name),
}

enum E {
    Bad,
}

int|E limit(bool fine) {
    if fine {
        return 7
    }
    return err(E.Bad)
}

void|E check(P p, map[str]int m, ?str o, Shape sh, rune r) {
    []int xs = [1, 2]
    u8 b = 200
    assert(p.name != p.name || !(xs == [1, 2]) || m.len() > 1 || o == none || sh == Shape.Dot ||
        p == P{name: "x", n: 0} || r == 'b' || b < 9 || m == {"k": 2} || (p.n > 5 && r != 'z') ||
        try limit(true) == p.n || xs.contains(3))
}

void|E main() {
    str s = "a\"{1 + 1}"
    try check(P{name: s, n: 2}, {"k": 1}, s, Shape.Named(s), 'a')
}
"#;
    let err = assert_error("assert-values", src);
    let (line, values) = err.split_once('\n').unwrap();
    assert!(
        line.starts_with("panic: assertion failed: p.name != p.name || "),
        "{line}"
    );
    assert!(line.ends_with(" (main.dif:25:5)"), "{line}");
    assert_eq!(
        values,
        r#"    p.name = "a\"2"
    xs = [1, 2]
    m.len() = 1
    o = some("a\"2")
    sh = Shape.Named("a\"2")
    p = P{name: "a\"2", n: 2}
    r = 'a'
    b = 200
    m = {"k": 1}
    p.n = 2
    try limit(true) = 7
    xs.contains(3) = false
"#
    );
}

/// A value that stands in the condition as it is written tells nothing new.
#[test]
fn an_assert_shows_no_value_that_only_repeats_the_source() {
    let shown = |k: usize, cond: &str| {
        let src = format!(
            "enum E {{\n\tA\n\tB(int n)\n}}\n\nstruct P {{\n\tf64 inf\n\tstr A = \"A\"\n}}\n\n\
             void main() {{\n\tint n = 1\n\t[]int xs = [5]\n\tE e = E.B(1)\n\tP p = P{{inf: 1e308 * 10}}\n\tf64 noNaN = p.inf - p.inf\n\
             \tassert({cond})\n\tprint(\"{{n}} {{xs}} {{e}} {{p}} {{noNaN}}\")\n}}\n"
        );
        let err = assert_error(&format!("assert-repeats-{k}"), &src);
        let lines = err.lines().skip(1).map(|l| l.trim_start().to_string());
        lines.collect::<Vec<_>>().join("; ")
    };
    let long = format!("[{}]", vec!["12345"; 40].join(", "));
    for (k, (cond, values)) in [
        ("[1, 3] == xs", "xs = [5]"),
        ("xs == [n, 3]", "xs = [5]; [n, 3] = [1, 3]"),
        ("xs == [1 + 1]", "xs = [5]; [1 + 1] = [2]"),
        ("e == E.A", "e = E.B(1)"),
        ("e == A", "e = E.B(1)"),
        ("e == B(3)", "e = E.B(1)"),
        ("e == B(n + 1)", "e = E.B(1); B(n + 1) = E.B(2)"),
        ("p == (P{inf: 0, A: \"x\"})", "p = P{inf: inf, A: \"A\"}"),
        (
            "p == (P{inf: 0})",
            "p = P{inf: inf, A: \"A\"}; P{inf: 0} = P{inf: 0, A: \"A\"}",
        ),
        ("p.inf == 1", "p.inf = inf"),
        ("noNaN == 1", "noNaN = NaN"),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(shown(k, cond), values, "{cond}");
    }
    // a value that is cut may differ behind the cut
    let cut = shown(99, &format!("xs == {long}"));
    assert!(
        cut.starts_with("xs = [5]; [12345, ") && cut.ends_with('…'),
        "{cut}"
    );
}

#[test]
fn an_assert_without_an_operand_to_show_stays_one_line() {
    for (k, cond) in ["false", "1 > 2", "!true", "(\"a\" == \"b\") || false"]
        .iter()
        .enumerate()
    {
        let err = assert_error(
            &format!("assert-lit{k}"),
            &in_main(&format!("assert({cond})")),
        );
        assert_eq!(
            err,
            format!("panic: assertion failed: {cond} (main.dif:2:5)\n")
        );
    }
}

/// A place that a later operand changes is shown as it was compared, and every operand runs once.
#[test]
fn an_assert_evaluates_each_operand_once_and_keeps_its_value() {
    let src = r#"int next(mut []str xs) {
    print("next")
    xs = ["new{xs.len()}"]
    return xs.len()
}

void main() {
    str part = "ol"
    []str xs = ["{part}d", "x"]
    assert(xs != ["q"] && next(mut xs) == 1 && xs.len() == 1)
    assert(xs == ["new2"] && next(mut xs) == 2)
    print(xs)
}
"#;
    let r = run("assert-once", src);
    assert_eq!((r.out.as_str(), r.code), ("next\nnext\n", 2));
    assert_eq!(
        r.err,
        "panic: assertion failed: xs == [\"new2\"] && next(mut xs) == 2 (main.dif:11:5)\n    xs = [\"new2\"]\n    next(mut xs) = 1\n"
    );
}

/// With `DIF_SAN=1` a leak or a double release of an operand fails here.
#[test]
fn a_passing_assert_releases_its_operands_also_when_try_leaves() {
    let src = r#"struct P {
    str name
    []str tags
}

enum Shape {
    Dot,
    Named(str name),
}

enum E {
    Bad(str why),
}

str|E load(int i) {
    if i == 2 {
        return err(E.Bad("no {i}"))
    }
    return "v{i}"
}

P make(int i) {
    return P{name: "p{i}", tags: ["t{i}"]}
}

?str maybe(int i) {
    if i == 1 {
        return none
    }
    return "m{i}"
}

int|E round(int i) {
    str s = "s{i}"
    P p = make(i)
    map[str][]str m = {s: p.tags}
    assert(make(i) == p && "v{i}" == try load(i) && m == {s: ["t{i}"]})
    assert(s == "s0" || maybe(i) == none || Shape.Named(s) != Shape.Dot)
    assert(s.len() == 2 && (p.tags == ["t{i}"] || make(i).tags == p.tags) && maybe(i) != s)
    return s.len()
}

void main() {
    for int i in range(3) {
        print(round(i))
    }
}
"#;
    let r = run("assert-release", src);
    assert_eq!(
        (r.out.as_str(), r.err.as_str(), r.code),
        ("ok(2)\nok(2)\nerr(E.Bad(\"no 2\"))\n", "", 0)
    );
}

/// Every text form goes through `dif_put…` or `put` of a descriptor. The C of the passing path has
/// neither; the function for the failure (`dfail…`) gets the descriptors.
#[test]
fn a_passing_assert_formats_nothing() {
    let src = "void main() {\n    []int xs = [1]\n    assert(xs == [1] && xs.len() == 1)\n}\n";
    let c = dif::compile("main.dif", src.as_bytes()).unwrap();
    let failing = (c.lines())
        .find(|l| l.contains("dif_assert_fail(\"assertion failed: xs == [1]"))
        .unwrap();
    let cold = "static __attribute__((noinline, cold, unused)) _Noreturn void dfail";
    assert!(failing.starts_with(cold), "{failing}");
    assert!(
        failing.contains("&dty_") && failing.contains("&dif_ty_int"),
        "{failing}"
    );
    let passing = (c.lines())
        .find(|l| l.contains("dif_list * xv") && !l.starts_with(cold))
        .unwrap();
    assert!(passing.contains(" dfail"), "{passing}");
    for format in ["dif_put", "dif_buf", "put(", "put)"] {
        assert!(!passing.contains(format), "{format}: {passing}");
    }
}

#[test]
fn an_assert_cuts_a_value_after_200_characters() {
    // the text form of a `str` has two quotes: 198 characters still fit
    let cases = [
        ("\"é\".repeat(198)", format!("\"{}\"", "é".repeat(198))),
        ("\"é\".repeat(199)", format!("\"{}…", "é".repeat(199))),
        ("\"a🙂\".repeat(100)", format!("\"{}a…", "a🙂".repeat(99))),
        ("\"🙂\".repeat(1000)", format!("\"{}…", "🙂".repeat(199))),
        ("\"\\n\".repeat(300)", format!("\"{}\\…", "\\n".repeat(99))),
    ];
    for (k, (value, shown)) in cases.iter().enumerate() {
        let src = in_main(&format!(
            "str s = {value}\nint n = 3\nassert((s == \"\" && n == 0) || n == 4)"
        ));
        let err = assert_error(&format!("assert-cut{k}"), &src);
        let want = format!("\n    s = {shown}\n    n = 3\n");
        assert!(err.ends_with(&want), "{value}\n{err}");
    }
    let src = in_main("[]int xs = range(100000)\nint n = 3\nassert(xs.len() == n || xs == [n])");
    let err = assert_error("assert-cut-list", &src);
    let all = (0..100).map(|i| i.to_string()).collect::<Vec<_>>();
    let start: String = format!("[{}", all.join(", ")).chars().take(200).collect();
    assert!(err.contains(&format!("\n    xs = {start}…\n")), "{err}");
}

/// An abort while a case holds what it took out of the value: no release runs, nothing is read.
#[test]
fn an_abort_in_a_case_that_took_its_part() {
    let src = "enum Value {
	List([]int xs)
	Nothing
}

void main() {
	Value v = List([1, 2])
	switch v {
	case List(xs):
		xs.push(3)
		print(xs)
		print(xs[xs.len()])
	case Nothing: print(0)
	}
}
";
    let r = run("abort_in_a_case", src);
    assert_eq!(r.out, "[1, 2, 3]\n");
    assert_eq!(r.code, 2, "{}", r.err);
    assert!(
        r.err.contains("index 3 out of bounds for length 3"),
        "{}",
        r.err
    );
    assert!(!r.err.contains("Sanitizer"), "{}", r.err);
}
