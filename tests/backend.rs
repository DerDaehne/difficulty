//! The C backend: generated C compiles without warnings, programs run with the
//! semantics of R11, R14 and R29, and `dif run` reports panics and missing compilers.

use std::path::PathBuf;
use std::process::Command;

mod dif_command;

fn work(name: &str) -> PathBuf {
    // a counter in the name: two builds never share a directory, whatever names tests pass
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let k = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dif-test-{}-{k}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Compiles with all warnings as errors, runs, and returns (stdout, stderr, exit code).
fn run(name: &str, src: &str) -> (String, String, i32) {
    let c = dif::compile("main.dif", src.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}"));
    let dir = work(name);
    let (c_file, exe) = (dir.join("main.c"), dir.join("main"));
    std::fs::write(&c_file, c).unwrap();
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let out = Command::new(cc)
        .args([
            "-std=c11",
            "-O2",
            "-ffp-contract=off",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-o",
        ])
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
    let r = Command::new(&exe).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    (
        String::from_utf8_lossy(&r.stdout).into_owned(),
        String::from_utf8_lossy(&r.stderr).into_owned(),
        r.status.code().unwrap_or(-1),
    )
}

fn example(name: &str) -> String {
    std::fs::read_to_string(format!("{}/examples/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn examples_run() {
    assert_eq!(
        run("hello", &example("hello.dif")),
        ("Hallo, Welt\n".into(), String::new(), 0)
    );
    let (out, _, code) = run("fib", &example("fib.dif"));
    assert_eq!(code, 0);
    assert!(
        out.starts_with("fib(0) = 0\nfib(1) = 1\nfib(2) = 1\n"),
        "{out}"
    );
    assert!(out.ends_with("fib(9) = 34\n832040\n"), "{out}");
}

#[test]
fn semantics() {
    let src = r#"int f(int x) {
    print(x)
    return x
}

const int K = 2 * L
const int L = 21

void main() {
    int big = 9223372036854775807
    print(big.wrap_add(1))
    print(-7 / 2)
    print(-7 % 3)
    print(1 << 62)
    print(-9223372036854775808)
    print(f(1) + f(2))
    str s = "k={K} ok={K == 42} {f(3)}" + "!"
    print(s)
    print(s < "l")
    for int i in range(3) {
        if i == 1 {
            continue
        }
        i += 10
        print(i)
    }
    int n = 0
    while true {
        n += 1
        if n == 3 {
            break
        }
    }
    print(n)
}
"#;
    let (out, err, code) = run("semantics", src);
    let want = "-9223372036854775808\n-3\n-1\n4611686018427387904\n-9223372036854775808\n1\n2\n3\n3\nk=42 ok=true 3!\ntrue\n10\n12\n3\n";
    assert_eq!((out.as_str(), err.as_str(), code), (want, "", 0));
}

#[test]
fn panics() {
    let cases = [
        (
            "int big = 9223372036854775807\nprint(big + 1)",
            "integer overflow in +: 9223372036854775807 + 1 (main.dif:3:15)",
        ),
        (
            "int w = 64\nprint(1 << w)",
            "shift by 64 out of range 0..63 (main.dif:3:13)",
        ),
        (
            "int z = 0\nprint(10 / z)",
            "division by zero (main.dif:3:14)",
        ),
        (
            "int z = 0\nprint(10 % z)",
            "division by zero (main.dif:3:14)",
        ),
        (
            "int m = -9223372036854775807 - 1\nint d = -1\nprint(m / d)",
            "integer overflow in /: -9223372036854775808 / -1 (main.dif:4:13)",
        ),
        (
            "int m = -9223372036854775807 - 1\nprint(-m)",
            "integer overflow in -: -(-9223372036854775808) (main.dif:3:11)",
        ),
        (
            "int m = 3037000500\nprint(m * m)",
            "integer overflow in *: 3037000500 * 3037000500 (main.dif:3:13)",
        ),
    ];
    for (k, (body, msg)) in cases.iter().enumerate() {
        let lines: Vec<String> = body.lines().map(|l| format!("    {l}")).collect();
        let src = format!("void main() {{\n{}\n}}\n", lines.join("\n"));
        let (out, err, code) = run(&format!("panic{k}"), &src);
        assert_eq!(
            (out.as_str(), err.as_str(), code),
            ("", format!("panic: {msg}\n").as_str(), 2),
            "{body}"
        );
    }
    // INT_MIN % -1 is 0, not an abort (R29)
    let (out, _, _) = run("modmin", "void main() {\n    int m = -9223372036854775807 - 1\n    int d = -1\n    print(m % d)\n}\n");
    assert_eq!(out, "0\n");
}

#[test]
fn driver() {
    let hello = format!("{}/examples/hello.dif", env!("CARGO_MANIFEST_DIR"));
    let r = dif_command::dif().args(["run", &hello]).output().unwrap();
    assert_eq!(
        (String::from_utf8_lossy(&r.stdout).as_ref(), r.status.code()),
        ("Hallo, Welt\n", Some(0))
    );
    let r = dif_command::dif()
        .args(["run", &hello])
        .env("CC", "no-such-cc")
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&r.stderr).contains("no C compiler found"));
    // build writes a program; a file without main is R1
    let dir = work("driver");
    let exe = dir.join("hello");
    let r = dif_command::dif()
        .args(["build", &hello, "-o"])
        .arg(&exe)
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(
        Command::new(&exe).output().unwrap().stdout,
        b"Hallo, Welt\n"
    );
    let lib = dir.join("lib.dif");
    std::fs::write(&lib, "int f() {\n    return 1\n}\n").unwrap();
    let r = dif_command::dif().arg("run").arg(&lib).output().unwrap();
    assert_eq!(r.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&r.stderr).contains("error[R1]: no `main` function"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn without_a_c_compiler_run_build_and_test_say_what_to_install() {
    let dir = work("no-compiler");
    let file = dir.join("main.dif");
    std::fs::write(
        &file,
        "void main(): print(1)\n\ntest \"one\" {\n\tassert(true)\n}\n",
    )
    .unwrap();
    for command in ["run", "build", "test"] {
        let dif = |cc: &str| {
            let mut dif = dif_command::dif();
            let r = dif.arg(command).arg(&file).current_dir(&dir);
            let r = r.env("PATH", &dir).env("CC", cc).output().unwrap();
            assert_eq!(r.status.code(), Some(2), "{command}");
            String::from_utf8(r.stderr).unwrap()
        };
        assert_eq!(
            dif(""),
            "dif: no C compiler found (tried cc, gcc, clang)
  difficulty turns a program into C, so it needs a C compiler; install gcc or clang:
    Debian, Ubuntu  sudo apt install gcc libc6-dev
    Fedora          sudo dnf install gcc
    Arch            sudo pacman -S gcc
    Nix             nix shell nixpkgs#gcc\n",
            "{command}"
        );
        assert_eq!(
            dif("no-such-cc"),
            "dif: no C compiler found: the variable CC names `no-such-cc`, which does not start
  correct CC, or unset it to use cc, gcc or clang\n",
            "{command}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn shapes_example_runs() {
    let (out, err, code) = run("shapes", &example("shapes.dif"));
    assert_eq!((err.as_str(), code), ("", 0));
    assert!(out.starts_with("Canvas{last: Shape.Rect(Point{x: 2, y: 5}, 4, 6), drawn: 3}\n"));
    assert!(out.ends_with("area 16 24\nshape\norigin\n"), "{out}");
}

#[test]
fn values_places_and_order() {
    let src = r#"
struct Box {
    int n
    int m = 5
}

int log(int n) {
    print("log {n}")
    return n
}

void add(mut Box b, int k) {
    b.n += k
}

int bump(mut Box b) {
    b.n += 10
    return b.n
}

void Box.twice(mut self) {
    self.n *= 2
}

int read(mut Box b, int seen, int later) {
    b.n += 1
    return seen * 1000 + later
}

void main() {
    Box a = Box{n: 1}
    Box copy = a
    add(mut a, 4)
    print("{a.n} {copy.n}")
    // the argument that reads `a` sees the value from before the call
    int r = read(mut a, a.n, bump(mut a))
    print("{r} {a.n}")
    // fields left to right, then the defaults
    Box b = Box{m: log(2), n: log(1)}
    print(b)
    a.twice()
    print(a.n)
    // only the chosen branch runs
    int v = if a.n > 0 { log(7) } else { log(8) }
    print(v)
    for int i in range(4) {
        switch i {
        case 1:
            continue
        default:
            print(i)
        }
    }
}
"#;
    let (out, err, code) = run("values", src);
    assert_eq!((err.as_str(), code), ("", 0));
    assert_eq!(
        out,
        "5 1\n5015 16\nlog 2\nlog 1\nBox{n: 1, m: 2}\n32\nlog 7\n7\n0\n2\n3\n"
    );
}

/// `n - c` after `if n < K { return }` needs no check, but only for a parameter that is
/// never changed; everything else keeps its panic.
#[test]
fn range_facts_keep_checks() {
    let src = r#"int fib(int n) {
    if n < 2 {
        return n
    }
    return fib(n - 1) + fib(n - 2)
}

int big(int n) {
    if n < 2 {
        return 4611686018427387904
    }
    return big(n - 1) + big(n - 1)
}

int low(int n) {
    if n < 2 {
        return n
    }
    n = -9223372036854775807 - 1
    return n - 1
}

void main() {
    print(fib(20))
    print(big(1))
    print(low(5))
}
"#;
    let (out, err, code) = run("range", src);
    assert_eq!(out, "6765\n4611686018427387904\n");
    assert_eq!(
        err,
        "panic: integer overflow in -: -9223372036854775808 - 1 (main.dif:20:14)\n"
    );
    assert_eq!(code, 2);
    let (out, err, code) = run("range2", &src.replace("big(1)", "big(2)"));
    assert_eq!(out, "6765\n");
    assert_eq!(err, "panic: integer overflow in +: 4611686018427387904 + 4611686018427387904 (main.dif:12:23)\n");
    assert_eq!(code, 2);
}

/// A parameter passed as `mut` is changed, so no bound survives and `n - 1` stays checked.
#[test]
fn range_facts_stop_at_mut_argument() {
    let src = r#"void smash(mut int p) {
    p = -9223372036854775807 - 1
}

int low(int n) {
    if n < 2 {
        return n
    }
    smash(mut n)
    return n - 1
}

void main() {
    print(low(5))
}
"#;
    let (out, err, code) = run("rangemut", src);
    assert_eq!((out.as_str(), code), ("", 2));
    assert_eq!(
        err,
        "panic: integer overflow in -: -9223372036854775808 - 1 (main.dif:10:14)\n"
    );
}

/// `h.wrap_mul(31).wrap_add(i)` is a call that changes nothing: the C is the nested runtime
/// call, without temporaries for the operands.
#[test]
fn wrap_methods_need_no_temporaries() {
    let src = "void main() {\n\tint h = 7\n\tfor int i in range(10) {\n\t\th = h.wrap_mul(31).wrap_add(i)\n\t}\n\tprint(h)\n}\n";
    let c = dif::compile("main.dif", src.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}"));
    let lines: Vec<&str> = c
        .lines()
        .filter(|l| l.trim().starts_with("d_h = "))
        .collect();
    assert_eq!(
        lines.iter().map(|l| l.trim()).collect::<Vec<_>>(),
        ["d_h = dif_wadd(dif_wmul(d_h, INT64_C(31)), d_i);"]
    );
}

/// A `typedef` name is the type it stands for (R2): with the typedefs at the end (order does not
/// matter) the program gives the same C as with the types written out.
#[test]
fn typedef_gives_the_same_c() {
    let body = "struct Pair[A, B] {\n\tA left\n\tB right\n}\n\nint twice(int x) {\n\treturn 2 * x\n}\n\nOPS all(OP f) {\n\treturn [f, f]\n}\n\nvoid main() {\n\tmap[str]OP m = {}\n\tm[\"t\"] = twice\n\tPair[OP, OPS] p = Pair{left: twice, right: all(twice)}\n\tprint(p.right.len() + m.len())\n}\n";
    let named = body.replace("OPS", "Ops").replace("OP", "Op")
        + "\ntypedef int(int) Op\ntypedef []Op Ops\n";
    let written = body
        .replace("map[str]OP", "map[str](int(int))")
        .replace("OPS", "[](int(int))")
        .replace("OP", "int(int)");
    let c = |src: &str| {
        let c = dif::compile("main.dif", src.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}"));
        c.lines()
            .filter(|l| !l.starts_with("#line"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(c(&named), c(&written));
}

/// A captured name inside a list literal in a function literal: the list's temporary must not
/// shadow the capture environment.
#[test]
fn captures_inside_list_literals() {
    let src = "struct P {\n\tint a\n\tstr s\n}\n\nvoid main() {\n\tint n = 3\n\tstr s = \"x\"\n\t[]int xs = [4, 5]\n\tvoid() f = () {\n\t\t[]str p = [s]\n\t\t[]int q = [n + 1, xs[0]]\n\t\t[][]int r = [[n]]\n\t\t[]P ps = [P{a: n, s: s}]\n\t\tprint(\"{p[0]} {q[0]} {q[1]} {r[0][0]} {ps[0].a}{ps[0].s}\")\n\t}\n\tf()\n}\n";
    assert_eq!(
        run("capture-list", src),
        ("x 4 4 3 3x\n".into(), String::new(), 0)
    );
}

/// `dif run` and `dif test` start sooner with less optimisation and inlining, `dif build` makes
/// the fast program.
#[test]
fn run_and_test_optimise_less_than_build() {
    let root = env!("CARGO_MANIFEST_DIR");
    let commands = [
        ("run", "hello", " -O1 ", true),
        ("test", "ledger", " -O1 ", true),
        ("build", "hello", " -O2 ", false),
    ];
    for (command, program, level, quick) in commands {
        let r = dif_command::dif()
            .env("CC", format!("{root}/tests/cc/show_args.sh"))
            .arg(command)
            .arg(format!("{root}/examples/{program}.dif"))
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&r.stderr);
        let defined = err.contains(" -DDIF_QUICK_BUILD ");
        assert_eq!(defined, quick, "{command}: {err}");
        assert_eq!(err.matches(" -O").count(), 1, "{command}: {err}");
        assert!(err.contains(level), "{command}: {err}");
    }
}
