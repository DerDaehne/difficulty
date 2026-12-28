//! Functions and `const` of another module (R16): every way to name them, against what may be
//! seen, plus the C names, positions and files of a program of several modules.

use std::path::{Path, PathBuf};
use std::process::Command;

mod dif_command;

use dif::diag::{Diag, Pos};
use dif::{Memory, Start};

type Files<'a> = &'a [(&'a str, &'a str)];

fn memory(files: Files) -> Memory {
    let owned = |(k, v): &(&str, &str)| (k.to_string(), v.as_bytes().to_vec());
    Memory(files.iter().map(owned).collect())
}

/// The diagnostics of `main.dif`, which is the first file.
fn check(files: Files) -> Vec<Diag> {
    let start = Start::single("main.dif", files[0].1.as_bytes());
    dif::check_program(&start, &memory(files), false).diags
}

/// The place of the `nth` (from 0) `needle` in `src`.
fn at(src: &str, needle: &str, nth: usize) -> Pos {
    let (offset, _) = src.match_indices(needle).nth(nth).unwrap();
    let before = &src[..offset];
    let line = before.matches('\n').count() as u32 + 1;
    let col = before.rsplit('\n').next().unwrap().chars().count() as u32 + 1;
    Pos {
        line,
        col,
        offset: offset as u32,
    }
}

fn diag(id: &'static str, file: &str, pos: Pos, msg: &str, hint: Option<&str>) -> Diag {
    let mut d = Diag::new(id, pos, msg);
    d.file = file.into();
    d.hint = hint.map(String::from);
    d
}

fn folder_with(files: Files) -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let k = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dif-access-{}-{k}", std::process::id()));
    for (name, text) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

/// `dif <args>` in a fresh folder holding `files`; returns (stdout, stderr, exit code).
fn dif(files: Files, args: &[&str]) -> (String, String, i32) {
    let dir = folder_with(files);
    let r = dif_command::dif()
        .current_dir(&dir)
        .args(args)
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (
        text(&r.stdout),
        text(&r.stderr),
        r.status.code().unwrap_or(-1),
    )
}

/// The C of the program compiles without warnings, and under ASan and UBSan it prints `want`.
fn prints(files: Files, want: &str) {
    let start = Start::single("main.dif", files[0].1.as_bytes());
    let c = dif::compile_program(&start, &memory(files)).unwrap_or_else(|c| panic!("{c:#?}"));
    let dir = folder_with(&[("main.c", &c)]);
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    for extra in [
        &["-Werror"][..],
        &[
            "-fno-wrapv",
            "-fsanitize=address,undefined",
            "-fno-sanitize-recover=undefined",
        ],
    ] {
        let out = Command::new(&cc)
            .current_dir(&dir)
            .args(["-std=c11", "-O1", "-ffp-contract=off", "-Wall", "-Wextra"])
            .args(extra)
            .args(["-o", "main", "main.c", "-lm"])
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{errors}");
        let r = Command::new(dir.join("main"))
            .current_dir::<&Path>(&dir)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&r.stderr);
        assert_eq!((&*String::from_utf8_lossy(&r.stdout), &*err), (want, ""));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

const GEO: &str = "pub f64 dist(f64 x1, f64 y1, f64 x2, f64 y2) {
\treturn length(x1 - x2, y1 - y2)
}

f64 length(f64 dx, f64 dy) {
\treturn (dx * dx + dy * dy).sqrt()
}

pub const int UNIT = 7
const int SECRET = 8

pub struct Point {
\tint x
}
";

/// What a file writes before `.` and the `use` line that binds it.
const NAMINGS: [(&str, &str, &str); 3] = [
    ("use geo\n", "geo", "geo.dif"),
    ("use net.geo\n", "geo", "net/geo.dif"),
    ("use net.geo as g\n", "g", "net/geo.dif"),
];

#[test]
fn a_pub_function_const_and_function_value_are_named_through_the_module() {
    for (uses, m, path) in NAMINGS {
        let main = format!(
            "{uses}
const int LIMIT = {m}.UNIT * 2

void main() {{
\tprint({m}.dist(0.0, 0.0, 3.0, 4.0))
\tprint(LIMIT + {m}.UNIT)
\tf64(f64, f64, f64, f64) d = {m}.dist
\tprint(d(0.0, 0.0, 6.0, 8.0))
\t[]int xs = [1, 2].map(int(int x) {{ return x * {m}.UNIT }})
\tprint(xs)
}}
"
        );
        prints(&[("main.dif", &main), (path, GEO)], "5\n21\n10\n[7, 14]\n");
    }
}

/// `main.dif` with `use net.geo` and `line` in `main`, at line 4.
fn calls(line: &str) -> String {
    format!("use net.geo\n\nvoid main() {{\n\t{line}\n}}\n")
}

/// The one message for `line`, reported at `needle` of `main.dif`.
fn broken(line: &str, needle: &str, id: &'static str, msg: &str, hint: Option<&str>) {
    let main = calls(line);
    let want = diag(id, "main.dif", at(&main, needle, 0), msg, hint);
    assert_eq!(
        check(&[("main.dif", &main), ("net/geo.dif", GEO)]),
        vec![want],
        "{line}"
    );
}

#[test]
fn a_name_without_pub_is_not_public_whatever_it_is_used_for() {
    for (line, name, decl) in [
        ("print(geo.length(1.0, 2.0))", "length", "5:1"),
        (
            "f64(f64, f64) f = geo.length\n\tprint(f(1.0, 2.0))",
            "length",
            "5:1",
        ),
        ("print(geo.SECRET)", "SECRET", "10:1"),
        ("print(geo.SECRET + 1)", "SECRET", "10:1"),
    ] {
        broken(
            line,
            "geo.",
            "R16.not_public",
            &format!("`{name}` is not public in module `net.geo`"),
            Some(&format!(
                "add pub before the declaration at net/geo.dif:{decl}"
            )),
        );
    }
}

#[test]
fn a_name_the_module_does_not_have_suggests_only_pub_names() {
    broken(
        "print(geo.dst(0.0, 0.0, 3.0, 4.0))",
        "geo.",
        "R4.no_function",
        "`geo` has no function `dst`",
        Some("did you mean dist?"),
    );
    broken(
        "print(geo.UNIX)",
        "geo.",
        "R4.unknown_name",
        "`geo` has no name `UNIX`",
        Some("did you mean UNIT?"),
    );
    // `lengt` is close to the private `length` only
    broken(
        "print(geo.lengt(1.0, 2.0))",
        "geo.",
        "R4.no_function",
        "`geo` has no function `lengt`",
        None,
    );
}

#[test]
fn a_module_is_not_a_value_and_only_its_bound_name_names_it() {
    broken(
        "print(geo)",
        "geo)",
        "R8.module_as_value",
        "`geo` is a module, not a value",
        Some("write geo.name(…)"),
    );
    broken(
        "print(net.geo.dist(0.0, 0.0, 3.0, 4.0))",
        "net.geo.dist",
        "R4.unknown_name",
        "unknown name `net`",
        Some("`use net.geo` makes the name `geo`: write geo.name(…)"),
    );
    let main = "use net.geo as g\n\nvoid main() {\n\tprint(geo.dist(0.0, 0.0, 3.0, 4.0))\n}\n";
    let want = diag(
        "R4.unknown_name",
        "main.dif",
        at(main, "geo.dist", 0),
        "unknown name `geo`",
        Some("`geo` is imported as `g`"),
    );
    assert_eq!(check(&[("main.dif", main), ("net/geo.dif", GEO)]), [want]);
}

/// The two hints above, followed.
#[test]
fn following_the_hint_gives_a_program_that_runs() {
    prints(
        &[
            ("main.dif", &calls("print(geo.dist(0.0, 0.0, 3.0, 4.0))")),
            ("net/geo.dif", GEO),
        ],
        "5\n",
    );
    let public = GEO.replace("f64 length", "pub f64 length");
    prints(
        &[
            ("main.dif", &calls("print(geo.length(3.0, 4.0))")),
            ("net/geo.dif", &public),
        ],
        "5\n",
    );
}

#[test]
fn a_module_name_is_known_only_in_the_file_that_uses_it() {
    let main = "use a\n\nvoid main() {\n\tprint(b.two())\n}\n";
    let a = "use b\n\npub int one() {\n\treturn b.two() - 1\n}\n";
    let b = "pub int two() {\n\treturn 2\n}\n";
    let want = diag(
        "R4.unknown_name",
        "main.dif",
        at(main, "b.two", 0),
        "unknown name `b`",
        None,
    );
    assert_eq!(
        check(&[("main.dif", main), ("a.dif", a), ("b.dif", b)]),
        [want]
    );
}

#[test]
fn what_cannot_be_done_with_a_name_of_the_start_file_cannot_be_done_with_one_of_a_module() {
    for (line, needle, id, msg, hint) in [
        (
            "geo.UNIT = 1",
            "geo.",
            "R4.assign_const",
            "cannot assign to const `geo.UNIT`",
            Some("it is declared const at net/geo.dif:9:15"),
        ),
        (
            "geo.dist = 1",
            "geo.",
            "R8.assign_fn",
            "cannot assign to function `geo.dist`",
            None,
        ),
        (
            "print(geo.UNIT())",
            "geo.",
            "R8.const_not_fn",
            "`geo.UNIT` is a const, not a function",
            None,
        ),
    ] {
        broken(line, needle, id, msg, hint);
    }
}

#[test]
fn pub_before_a_declaration_is_read_and_elsewhere_has_its_own_message() {
    let ok = "pub struct P {\n\tint x\n}\n\npub enum E {\n\tA\n}\n\npub typedef int Id\n\npub const Id N = 1\n\npub int f() {\n\treturn N\n}\n\nvoid main() {\n\tprint(f())\n}\n";
    prints(&[("main.dif", ok)], "1\n");
    let head = "struct P {\n\tint x\n}\n\n";
    let tail = "\nvoid main() {\n}\n";
    for (decl, id) in [
        ("pub int P.f() {\n\treturn 1\n}\n", "R16.pub_inner"),
        ("pub use std.io\n", "R16.pub_target"),
        ("pub test \"t\" {\n}\n", "R16.pub_target"),
        ("struct Q {\n\tpub int x\n}\n", "R16.pub_inner"),
        (
            "void g() {\n\tpub int x = 1\n\tprint(x)\n}\n",
            "R16.pub_inner",
        ),
    ] {
        let src = format!("{head}{decl}{tail}");
        let diags = check(&[("main.dif", &src)]);
        let got: Vec<_> = diags.iter().map(|d| (d.id, d.pos)).collect();
        assert_eq!(got, [(id, at(&src, "pub", 0))], "{decl}");
    }
}

#[test]
fn equal_names_of_two_modules_are_two_things() {
    let module = |n: &str, text: &str| {
        format!(
            "struct P {{\n\tint x\n}}\n\nenum E {{\n\tA(int v)\n\tB\n}}\n\ntypedef {text} Num\n\nconst int K = {n}\n\nint helper() {{\n\treturn K\n}}\n\nT same[T](T v) {{\n\treturn v\n}}\n\npub int get() {{\n\tP p = P{{x: same(helper())}}\n\tE e = E.A(p.x)\n\tNum t = 0\n\tswitch e {{\n\tcase E.A(v):\n\t\treturn v + int(t)\n\tcase E.B:\n\t\treturn 0\n\t}}\n}}\n"
        )
    };
    let (a, b) = (module("1", "int"), module("2", "f64"));
    let start = "struct P {\n\tstr x\n}\n\nenum E {\n\tZ\n}\n\nconst str K = \"s\"\n\nstr helper() {\n\treturn K\n}\n\nT same[T](T v) {\n\treturn v\n}\n";
    let main = format!(
        "use a.x\nuse b.x as bx\n\n{start}\nvoid main() {{\n\tP p = P{{x: same(helper())}}\n\tprint(p)\n\tprint(E.Z)\n\tprint(x.get())\n\tprint(bx.get())\n}}\n"
    );
    prints(
        &[("main.dif", &main), ("a/x.dif", &a), ("b/x.dif", &b)],
        "P{x: \"s\"}\nE.Z\n1\n2\n",
    );
}

/// Names that would meet in C if a C name were built from the module path or the name alone.
#[test]
fn c_names_of_modules_never_collide() {
    let f = |name: &str, n: &str| format!("pub int {name}() {{\n\treturn {n}\n}}\n");
    let a_b = f("c", "1");
    let a = f("b_c", "2");
    let net_x = f("g", "3");
    let net_slash_x = f("g", "4");
    let libc = "pub int exit() {\n\treturn 5\n}\n\npub int abs(int printf) {\n\treturn printf\n}\n\npub int print_int() {\n\treturn exit()\n}\n\npub int d_x() {\n\treturn 6\n}\n\npub int main(int malloc) {\n\treturn malloc\n}\n";
    let main = "use a_b\nuse a\nuse net_x\nuse net.x\nuse c\n\nint d1_c() {\n\treturn 7\n}\n\nint exit() {\n\treturn 8\n}\n\nint wrap(int() f) {\n\treturn f()\n}\n\nvoid main() {\n\tprint(a_b.c() + a.b_c() * 10)\n\tprint(net_x.g() + x.g() * 10)\n\tprint(c.exit() + c.abs(1) + c.print_int() + c.d_x() + c.main(2))\n\tprint(d1_c() + exit() + wrap(c.exit) + wrap(exit) + wrap(d1_c))\n}\n";
    prints(
        &[
            ("main.dif", main),
            ("a_b.dif", &a_b),
            ("a.dif", &a),
            ("net_x.dif", &net_x),
            ("net/x.dif", &net_slash_x),
            ("c.dif", libc),
        ],
        "21\n43\n19\n35\n",
    );
}

/// The facts of checker and emitter are kept by byte offset: two files with equal offsets.
#[test]
fn equal_offsets_of_two_files_do_not_share_facts() {
    let main = "use a\nuse b\n\nvoid main() {\n\tprint(a.f())\n\tprint(b.f())\n}\n";
    let a = "pub int f() {\n\treturn 1 + 2\n}\n";
    let b = "pub f64 f() {\n\treturn 3 * 4\n}\n";
    prints(&[("main.dif", main), ("a.dif", a), ("b.dif", b)], "3\n12\n");
}

#[test]
fn consts_use_the_consts_of_the_modules_they_use() {
    let main = "use a\nuse b\n\nconst []int ALL = [a.A, b.B]\n\nvoid main() {\n\tprint(ALL)\n\tprint(a.PAIR)\n}\n";
    let a = "use b\n\npub const int A = b.B * 2\npub const []int PAIR = [b.B, LAST]\nconst int LAST = b.B + 1\n";
    let b = "pub const int B = 3\n";
    prints(
        &[("main.dif", main), ("a.dif", a), ("b.dif", b)],
        "[6, 3]\n[3, 4]\n",
    );
}

/// An error in a module names the module's file, and users of the broken name add nothing.
#[test]
fn an_error_in_a_module_is_said_once_in_its_file() {
    let main = "use net.geo\n\nvoid main() {\n\tprint(geo.A + geo.f())\n}\n";
    for (geo, needle, id, msg, hint) in [
        (
            "pub const int A = B\nconst int B = A\n\npub int f() {\n\treturn 1\n}\n",
            "A\n",
            "R4.depends_on_itself",
            "`A` depends on itself",
            Some("give it a value without itself"),
        ),
        (
            "pub const int A = 1\n\npub int f() {\n\treturn nope\n}\n",
            "nope",
            "R4.unknown_name",
            "unknown name `nope`",
            None,
        ),
        (
            "pub const int A = 1\n\npub int f() {\n\treturn 1\n}\n\nint f() {\n\treturn 2\n}\n",
            "f() {\n\treturn 2",
            "R4.already_declared",
            "`f` is already declared at net/geo.dif:3:9",
            Some("names are not redeclared inside their block; choose another name"),
        ),
    ] {
        let want = diag(id, "net/geo.dif", at(geo, needle, 0), msg, hint);
        assert_eq!(
            check(&[("main.dif", main), ("net/geo.dif", geo)]),
            [want],
            "{geo}"
        );
    }
}

/// A fix that would edit another file than the one of its message is not offered.
#[test]
fn a_fix_never_reaches_into_another_file() {
    let mut files = dif::files::Files::default();
    files.add("main.dif".into(), "main".into(), "use geo\n", false);
    files.add("geo.dif".into(), "geo".into(), "int x = 1\n", false);
    let in_geo = dif::diag::Pos {
        line: 3,
        col: 1,
        offset: 9,
    };
    let at = |offset| {
        let mut d =
            dif::diag::Diag::new("R4.unknown_name", in_geo, "m").fix(offset, offset + 1, "");
        files.localize(&mut d);
        d.fix.map(|f| (f.offset, f.end))
    };
    assert_eq!((at(0), at(9)), (None, Some((0, 1))));
}

#[test]
fn a_mut_argument_of_a_module_function_is_asked_for_and_fixed_in_the_caller() {
    let geo = "pub void add(mut []int xs) {\n\txs.push(1)\n}\n";
    let main = "use geo\n\nvoid main() {\n\t[]int xs = []\n\tgeo.add(xs)\n\tprint(xs)\n}\n";
    let start = Start::single("main.dif", main.as_bytes());
    let files = [("geo.dif", geo)];
    let (fixed, diags, n) = dif::fix_program(&start, &memory(&files), false);
    assert_eq!(
        (fixed.as_str(), diags, n),
        (main.replace("add(xs)", "add(mut xs)").as_str(), vec![], 1)
    );
    prints(&[("main.dif", &fixed), ("geo.dif", geo)], "[1]\n");
}

#[test]
fn main_of_a_module_is_an_ordinary_function() {
    let geo = "pub int main(int n) {\n\treturn n\n}\n";
    let main = "use net.geo\n\nvoid main() {\n\tprint(geo.main(1))\n}\n";
    prints(&[("main.dif", main), ("net/geo.dif", geo)], "1\n");
    let hidden = "int main(int n) {\n\treturn n\n}\n";
    let want = diag(
        "R16.not_public",
        "main.dif",
        at(main, "geo.main", 0),
        "`main` is not public in module `net.geo`",
        Some("add pub before the declaration at net/geo.dif:1:1"),
    );
    assert_eq!(
        check(&[("main.dif", main), ("net/geo.dif", hidden)]),
        [want]
    );
    let (out, err, code) = dif(&[("net/geo.dif", hidden)], &["run", "net/geo.dif"]);
    assert_eq!((out.as_str(), code), ("", 1), "{err}");
    assert!(err.starts_with("net/geo.dif:1:5: error[R1]"), "{err}");
}

#[test]
fn test_runs_a_module_whose_main_would_not_start_a_program() {
    for main_fn in [
        "int main(int n) {\n\treturn n\n}\n\ntest \"m\" {\n\texpect(main(1) == 1)\n}\n",
        "void main(int n) {\n\tprint(n)\n}\n\ntest \"m\" {\n\tmain(1)\n}\n",
    ] {
        let (out, err, code) = dif(&[("geo.dif", main_fn)], &["test", "."]);
        assert_eq!(code, 0, "{out}{err}");
        for (command, code) in [("run", 1), ("build", 1), ("check", 0), ("fix", 0)] {
            assert_eq!(dif(&[("geo.dif", main_fn)], &[command, "geo.dif"]).2, code);
        }
    }
}

const FAILING: &str = "pub int at(int i) {
\t[]int xs = [1]
\treturn xs[i]
}

pub void must(bool fine) {
\tassert(fine)
}

pub void show() {
\tint() f = int() { return 1 }
\tprint(f)
}
";

#[test]
fn a_panic_in_a_module_names_its_file() {
    for (line, at) in [
        ("print(geo.at(2))", "(net/geo.dif:3:11)"),
        ("geo.must(false)", "(net/geo.dif:7:2)"),
    ] {
        let (_, err, code) = dif(
            &[("main.dif", &calls(line)), ("net/geo.dif", FAILING)],
            &["run", "main.dif"],
        );
        let line = err.lines().next().unwrap_or_default();
        assert!(line.ends_with(at), "{err}");
        assert_eq!(code, 2);
    }
    let main = "use net.geo\n\nvoid main() {\n\tgeo.show()\n\tint() f = int() { return 1 }\n\tprint(f)\n\tint z = 0\n\tprint(1 / z)\n}\n";
    let (out, err, _) = dif(
        &[("main.dif", main), ("net/geo.dif", FAILING)],
        &["run", "main.dif"],
    );
    assert_eq!(out, "fn@net/geo.dif:11:12\nfn@main.dif:5:12\n");
    assert!(err.trim_end().ends_with("(main.dif:8:10)"), "{err}");
}

#[test]
fn a_test_that_aborts_in_a_module_names_its_file_and_offset() {
    let main = "use net.geo\n\ntest \"over\" {\n\texpect(geo.at(2) == 1)\n}\n\ntest \"own\" {\n\tint z = 0\n\texpect(1 / z == 1)\n}\n";
    let files = [("main.dif", main), ("net/geo.dif", FAILING)];
    let (out, _, code) = dif(&files, &["test", "main.dif"]);
    assert!(out.contains("\n    net/geo.dif:3:11: panic: "), "{out}");
    assert!(out.contains("\n    main.dif:9:11: panic: "), "{out}");
    assert_eq!(code, 1);
    let (json, _, _) = dif(&files, &["test", "main.dif", "--json"]);
    let offset = at(FAILING, "[i]", 0).offset;
    let want = format!("\"file\":\"net/geo.dif\",\"line\":3,\"column\":11,\"offset\":{offset}");
    assert!(json.contains(&want), "{json}");
    assert_eq!(json.matches("\"file\":\"net").count(), 1, "{json}");
}

/// Tests of a folder run once each, also those of files others load; a panic line of a module
/// reads the same from every file.
#[test]
fn a_folder_run_runs_the_tests_of_each_file_once() {
    let main = "use net.geo\n\ntest \"main\" {\n\texpect(geo.at(0) == 1)\n}\n";
    let geo = format!("{FAILING}\ntest \"geo\" {{\n\texpect(at(0) == 1)\n}}\n");
    let (out, err, code) = dif(
        &[("main.dif", main), ("net/geo.dif", &geo)],
        &["test", ".", "--all"],
    );
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(out.matches("test \"geo\"").count(), 1, "{out}");
    assert_eq!(out.matches("test \"main\"").count(), 1, "{out}");
    assert!(out.contains("net/geo.dif:15 test \"geo\""), "{out}");
}

/// Generic functions of a module come with a later part.
#[test]
fn a_name_of_a_module_works_in_an_interpolation_and_as_a_case_value() {
    let main = "use net.geo\n\nvoid main() {\n\tint n = 7\n\tswitch n {\n\tcase geo.UNIT:\n\t\tprint(\"is {geo.UNIT + 0}\")\n\tdefault:\n\t\tprint(2)\n\t}\n}\n";
    prints(&[("main.dif", main), ("net/geo.dif", GEO)], "is 7\n");
}

#[test]
fn a_wrong_name_of_a_module_is_said_at_every_place_it_can_stand() {
    for (line, needle) in [
        ("geo.nope = 1", "geo.nope"),
        ("geo.nope += 1", "geo.nope"),
        ("print(\"{geo.nope}\")", "geo.nope"),
        ("int n = 1\n\tswitch n {\n\tcase geo.nope:\n\t\tprint(1)\n\tdefault:\n\t\tprint(2)\n\t}", "geo.nope"),
    ] {
        broken(line, needle, "R4.unknown_name", "`geo` has no name `nope`", None);
    }
    broken(
        "geo()",
        "geo()",
        "R8.module_as_value",
        "`geo` is a module, not a value",
        Some("write geo.name(…)"),
    );
}

#[test]
fn a_type_of_a_module_is_not_a_value() {
    broken(
        "print(geo.Point)",
        "geo.Point",
        "R8.type_as_value",
        "`geo.Point` is a type, not a value",
        None,
    );
}

#[test]
fn following_the_hint_for_none_and_err_in_a_module_gives_a_program_that_runs() {
    let main = "use net.geo\n\nvoid main() {\n\t_ = geo.half(2)\n\tprint(\"done\")\n}\n";
    let geo = "pub enum Bad {\n\tNeg\n}\n\npub int half(int n) {\n\tif n < 0 {\n\t\treturn err(Bad.Neg)\n\t}\n\tif n == 1 {\n\t\treturn none\n\t}\n\treturn n / 2\n}\n";
    let hint = "change the return type of `half` to ?int!Bad";
    let wrong = |needle: &str, found: &str| {
        let msg = format!("expected int, found {found}");
        diag(
            "R8.type_mismatch",
            "net/geo.dif",
            at(geo, needle, 0),
            &msg,
            Some(hint),
        )
    };
    assert_eq!(
        check(&[("main.dif", main), ("net/geo.dif", geo)]),
        [wrong("err(Bad.Neg)", "err(…)"), wrong("none", "none")]
    );
    let followed = geo.replace("pub int half", "pub ?int!Bad half");
    prints(&[("main.dif", main), ("net/geo.dif", &followed)], "done\n");
}

/// Types a module hands out and another file cannot name.
const SHAPES: &str = "pub struct Point {
\tint x = 3
}

int Point.norm() {
\treturn self.x
}

void Point.show() {
\tprint(self.x)
}

pub enum Color {
\tRed
\tBlue
}

int Color.num() {
\treturn 1
}

pub Point mk() {
\treturn Point{x: 5}
}

pub Color red() {
\treturn Color.Red
}

pub []Point many() {
\treturn [Point{x: 1}, Point{x: 2}]
}

pub map[str]Point named() {
\tmap[str]Point m = {}
\tm[\"a\"] = Point{x: 4}
\treturn m
}
";

const USES: &str = "T same[T](T v) {
\treturn v
}

struct Box[T] {
\tT v
}

Box[T] wrap[T](T v) {
\treturn Box{v: v}
}

void main() {
\tprint(geo.mk().norm())
\tgeo.mk().show()
\tprint(geo.red().num())
\tprint(geo.mk().x)
\tprint(same(geo.mk()).norm())
\tprint(same(geo.many()).len())
\tprint(same(geo.red()).num())
\tprint(wrap(geo.mk()).v.norm())
\tprint(wrap(wrap(geo.mk())).v.v.x)
\tprint(geo.many()[1].norm())
\tprint(geo.named())
\tprint(geo.named()[\"a\"])
\tprint(geo.mk() == geo.mk())
\tprint(\"{geo.mk()} {geo.red()}\")
\tswitch geo.mk().x {
\tcase 5:
\t\tprint(geo.many())
\tdefault:
\t\tprint(0)
\t}
}
";

const SHAPES_OUT: &str =
    "5\n5\n1\n5\n5\n2\n1\n5\n5\n2\n{\"a\": Point{x: 4}}\nsome(Point{x: 4})\ntrue\nPoint{x: 5} Color.Red\n[Point{x: 1}, Point{x: 2}]\n";

#[test]
fn a_value_of_a_type_of_a_module_works_without_naming_the_type() {
    let main = format!("use geo\n\n{USES}");
    prints(&[("main.dif", &main), ("geo.dif", SHAPES)], SHAPES_OUT);
}

const OWN: &str = "struct Point {
\tstr x
}

str Point.norm() {
\treturn self.x
}

void Point.show() {
\tprint(self.x)
}

enum Color {
\tRed
}

str Color.num() {
\treturn \"own\"
}
";

#[test]
fn an_equally_named_type_of_the_start_file_is_another_type() {
    let own = "\tprint(same(Point{x: \"mine\"}).norm())\n\tprint(wrap(Color.Red).v.num())\n\tprint(geo.mk().norm())";
    let main = format!("use geo\n\n{OWN}\n{USES}").replacen("\tprint(geo.mk().norm())", own, 1);
    let want = format!("mine\nown\n{SHAPES_OUT}");
    prints(&[("main.dif", &main), ("geo.dif", SHAPES)], &want);
}

#[test]
fn a_message_tells_two_equally_named_types_apart() {
    let main = "use geo\n\nstruct Point {\n\tint x\n}\n\nvoid main() {\n\tPoint p = geo.mk()\n\tprint(p)\n}\n";
    let want = diag(
        "R8.type_mismatch",
        "main.dif",
        at(main, "geo.mk", 0),
        "expected Point, found geo.Point",
        None,
    );
    assert_eq!(check(&[("main.dif", main), ("geo.dif", SHAPES)]), [want]);
}

#[test]
fn a_module_cannot_be_assigned_to() {
    for line in ["geo = 1", "geo += 1"] {
        broken(
            line,
            line,
            "R8.module_as_value",
            "`geo` is a module, not a value",
            Some("write geo.name(…)"),
        );
    }
    let main = "use std.io\n\nvoid main() {\n\tio = 1\n}\n";
    let diags = check(&[("main.dif", main)]);
    let got: Vec<_> = diags.iter().map(|d| (d.id, d.pos.line)).collect();
    assert_eq!(got, [("R8.module_as_value", 4)], "{diags:?}");
}

#[test]
fn the_same_unknown_name_is_reported_in_every_file() {
    let main = "use a\n\nvoid main() {\n\tprint(nope)\n\ta.f()\n}\n";
    let a = "pub void f() {\n\tprint(nope)\n}\n";
    let want = |file, src| {
        diag(
            "R4.unknown_name",
            file,
            at(src, "nope", 0),
            "unknown name `nope`",
            None,
        )
    };
    assert_eq!(
        check(&[("main.dif", main), ("a.dif", a)]),
        [want("main.dif", main), want("a.dif", a)]
    );
}

#[test]
fn a_private_generic_function_is_not_public() {
    let main = "use geo\n\nvoid main() {\n\tprint(geo.same(1))\n}\n";
    let geo = "T same[T](T v) {\n\treturn v\n}\n";
    let want = diag(
        "R16.not_public",
        "main.dif",
        at(main, "geo.same", 0),
        "`same` is not public in module `geo`",
        Some("add pub before the declaration at geo.dif:1:1"),
    );
    assert_eq!(check(&[("main.dif", main), ("geo.dif", geo)]), [want]);
}

#[test]
fn a_field_default_of_a_module_may_use_its_private_const() {
    let main = "use a\n\nvoid main() {\n\ta.f()\n}\n";
    let a = "const int K = 3\n\nstruct S {\n\tint x = K\n}\n\npub void f() {\n\tS s = S{}\n\tprint(s.x)\n}\n";
    prints(&[("main.dif", main), ("a.dif", a)], "3\n");
}

#[test]
fn the_standard_error_type_is_one_type_in_all_files() {
    let main = "use std.io\nuse a\n\nvoid main() {\n\tstr!io.IoErr r = a.rd()\n\tprint(r)\n}\n";
    let a = "use std.io as sio\n\npub str!sio.IoErr rd() {\n\treturn \"x\"\n}\n";
    prints(&[("main.dif", main), ("a.dif", a)], "ok(\"x\")\n");
}

#[test]
fn a_case_of_an_own_enum_does_not_match_the_enum_of_a_module() {
    let main = "use geo\n\nenum Color {\n\tRed\n}\n\nvoid main() {\n\tswitch geo.red() {\n\tcase Color.Red:\n\t\tprint(1)\n\tdefault:\n\t\tprint(2)\n\t}\n}\n";
    let diags = check(&[("main.dif", main), ("geo.dif", SHAPES)]);
    let got: Vec<_> = diags.iter().map(|d| (d.pos.line, d.msg.clone())).collect();
    assert_eq!(
        got,
        [(
            9,
            "case Color.Red is Color, the switch is over geo.Color".to_string()
        )],
        "{diags:?}"
    );
}

#[test]
fn equally_named_types_of_two_modules_are_two_instances_of_a_generic() {
    let main = "use a\nuse b\n\nT same[T](T v) {\n\treturn v\n}\n\nvoid main() {\n\tprint(same(a.mk()))\n\tprint(same(b.mk()))\n}\n";
    let a = "pub struct P {\n\tint x\n}\n\npub P mk() {\n\treturn P{x: 1}\n}\n";
    let b = "pub struct P {\n\tstr y\n}\n\npub P mk() {\n\treturn P{y: \"b\"}\n}\n";
    let files = [("main.dif", main), ("a.dif", a), ("b.dif", b)];
    prints(&files, "P{x: 1}\nP{y: \"b\"}\n");
}

const BOXES: &str = "pub struct Box[T] {\n\tT v\n}\n\npub enum Tree[T] {\n\tLeaf(T v)\n\tEmpty\n}\n\npub Box[int] bx() {\n\treturn Box{v: 1}\n}\n\npub Tree[int] tr() {\n\treturn Tree.Leaf(2)\n}\n";

#[test]
fn a_generic_type_of_a_module_is_not_the_own_one_of_the_same_name() {
    let main = "use a\n\nstruct Box[T] {\n\tT v\n}\n\nT un[T](Box[T] b) {\n\treturn b.v\n}\n\nvoid main() {\n\tprint(un(a.bx()))\n}\n";
    let want = diag(
        "R27.type_arg_missing",
        "main.dif",
        at(main, "un(a", 0),
        "cannot infer `T` for `un`: no place names the type",
        Some("declare a variable with the type first: … x = un(a.bx())"),
    );
    assert_eq!(check(&[("main.dif", main), ("a.dif", BOXES)]), [want]);
}

#[test]
fn a_pattern_of_an_own_generic_enum_does_not_match_the_one_of_a_module() {
    let main = "use a\n\nenum Tree[T] {\n\tLeaf(T v)\n\tEmpty\n}\n\nvoid main() {\n\tswitch a.tr() {\n\tcase Tree.Leaf(v):\n\t\tprint(v)\n\tcase Tree.Empty:\n\t\tprint(0)\n\t}\n}\n";
    assert_eq!(
        told(&[("main.dif", main), ("a.dif", BOXES)]),
        [
            "main.dif:9:2 R10.switch_missing switch does not handle a.Tree.Leaf, a.Tree.Empty | add case a.Tree.Leaf: …, or default:",
            "main.dif:10:7 R8.case_type case Tree.Leaf is Tree, the switch is over a.Tree[int] | ",
            "main.dif:12:7 R8.case_type case Tree.Empty is Tree, the switch is over a.Tree[int] | ",
        ]
    );
}

/// The declarations of a module of the matrix; `{N}` tells the modules apart.
const DECLS: &str = r#"const int START = {N}

int start() {
	return START
}

pub struct P {
	int x = start()
	int y = 0
}

pub struct Holder {
	P p
	[]P ps
	?P maybe
}

pub enum E {
	One
	Two(int n)
	Wrapped(P p)
}

pub typedef int Id

pub typedef P Alias

pub const P ORIGIN = P{x: 0, y: 0}

pub P mk(int x) {
	return P{x: x}
}

int P.sum() {
	return self.x + self.y
}

void P.bump(mut self) {
	self.x += 1
}

int E.num() {
	switch self {
	case E.One:
		return START
	case E.Two(n):
		return n
	case E.Wrapped(p):
		return p.x
	}
}
"#;

/// Every place a type name can stand in; `{q}` is what stands before it, `{n}` the block.
const PLACES: &str = r#"{q}P f{n}({q}P p, []{q}P ps, mut {q}P m) {
	m.bump()
	return {q}P{x: p.x + ps.len(), y: m.x}
}

?{q}P opt{n}(bool b) {
	if b {
		return {q}P{}
	}
	return none
}

{q}P!{q}E res{n}(bool b) {
	if b {
		return {q}mk(5)
	}
	return err({q}E.Two(9))
}

struct Box{n} {
	{q}P one = {q}P{y: 3}
	{q}E e = {q}E.One
	[]{q}P many = []
	map[str]{q}P byName = {}
	?{q}P maybe = none
	{q}Id id = 4
}

typedef {q}P Mine{n}

typedef []{q}E Es{n}

const {q}P C{n} = {q}P{x: 7, y: 0}

const {q}E K{n} = {q}E.Two(3)

void run{n}() {
	{q}P p = {q}P{x: 2, y: 5}
	Box{n} b = Box{n}{}
	b.one.x += 10
	b.many.push(p)
	b.byName["k"] = p
	b.maybe = p
	print(b)
	{q}P m = p
	print(f{n}(p, [p, m], mut m))
	print(m)
	print(opt{n}(true))
	print(opt{n}(false))
	switch res{n}(true) {
	case ok(v):
		print(v.sum())
	case err(x):
		print(x.num())
	}
	switch res{n}(false) {
	case ok(v):
		print(v.sum())
	case err(x):
		print(x)
	}
	map[{q}P]str names = {p: "p"}
	print(names[p] ?? "-")
	map[str]{q}E es = {"a": {q}E.Wrapped(p)}
	for str k, {q}E v in es {
		print("{k} {v} {v.num()}")
	}
	?{q}P maybe = some(p)
	print(maybe)
	{q}E(int) two = {q}E.Two
	print(two(8))
	print([1, 2].map({q}E.Two))
	{q}P({q}P, []{q}P, mut {q}P) fun = f{n}
	print(fun(p, [], mut m))
	print(m)
	int(int) dbl = int(int x) { return {q}mk(x).x * 2 }
	print(dbl(3))
	Mine{n} mine = {q}P{x: 4}
	mine.bump()
	print(mine)
	{q}Alias al = {q}mk(6)
	print(al.sum())
	Es{n} list = [{q}E.One, {q}E.Two(1)]
	for {q}E e in list {
		switch e {
		case {q}E.One:
			print("one")
		case {q}E.Two(n):
			print(n)
		case {q}E.Wrapped:
			print("w")
		}
	}
	if p == ({q}P{x: 2, y: 5}) {
		print("eq")
	}
	for {q}P h in [{q}P{x: 1}] {
		print(h)
	}
	switch {q}E.Two(2) {
	case {q}E.Two(n):
		print(n)
	default:
		print("d")
	}
	print(C{n})
	print(K{n})
	print({q}ORIGIN)
	{q}Holder h = {q}Holder{p: p, ps: [p], maybe: none}
	h.p.x = 100
	h.ps[0].bump()
	print(h)
	[]{q}P sorted = [{q}P{x: 3}, {q}P{x: 1}]
	sorted.sort_by(bool({q}P u, {q}P v) { return u.x < v.x })
	print(sorted)
	print(sorted.contains({q}P{x: 3}))
}

test "types of {n}" {
	{q}P p = {q}P{x: 1}
	expect(p == {q}mk(1))
}

"#;

/// What `PLACES` prints where `x` of a new `P` is `n`.
fn places_print(block: &str, n: u32) -> String {
    let lines = [
        "BoxA{one: P{x: 11, y: 3}, e: E.One, many: [P{x: 2, y: 5}], byName: {\"k\": P{x: 2, y: 5}}, maybe: some(P{x: 2, y: 5}), id: 4}",
        "P{x: 4, y: 3}",
        "P{x: 3, y: 5}",
        "some(P{x: 1, y: 0})",
        "none",
        "5",
        "E.Two(9)",
        "p",
        "a E.Wrapped(P{x: 2, y: 5}) 2",
        "some(P{x: 2, y: 5})",
        "E.Two(8)",
        "[E.Two(1), E.Two(2)]",
        "P{x: 2, y: 4}",
        "P{x: 4, y: 5}",
        "6",
        "P{x: 5, y: 0}",
        "6",
        "one",
        "1",
        "eq",
        "P{x: 1, y: 0}",
        "2",
        "P{x: 7, y: 0}",
        "E.Two(3)",
        "P{x: 0, y: 0}",
        "Holder{p: P{x: 100, y: 5}, ps: [P{x: 3, y: 5}], maybe: none}",
        "[P{x: 1, y: 0}, P{x: 3, y: 0}]",
        "true",
    ];
    let mut out = lines.join("\n") + "\n";
    out = out.replacen(
        "BoxA{one: P{x: 11",
        &format!("Box{block}{{one: P{{x: {}", 10 + n),
        1,
    );
    out.replace("some(P{x: 1, y: 0})", &format!("some(P{{x: {n}, y: 0}})"))
}

/// Own types, two modules with types of the same names, one in a folder under an alias.
#[test]
fn a_type_is_one_type_in_every_place_it_can_stand() {
    let block = |q: &str, n: &str| PLACES.replace("{q}", q).replace("{n}", n);
    let own = DECLS.replace("pub ", "").replace("{N}", "3");
    let main = format!(
        "use a\nuse net.geo as g\n\n{}\n{}\n{own}\n{}\nvoid main() {{\n\trunA()\n\trunG()\n\trunO()\n}}\n",
        block("a.", "A"),
        block("g.", "G"),
        block("", "O"),
    );
    let (a, geo) = (DECLS.replace("{N}", "1"), DECLS.replace("{N}", "2"));
    let want = [("A", 1), ("G", 2), ("O", 3)].map(|(b, n)| places_print(b, n));
    let files = [
        ("main.dif", main.as_str()),
        ("a.dif", &a),
        ("net/geo.dif", &geo),
    ];
    prints(&files, &want.concat());
}

/// One line per diagnostic: place, id, message and hint.
fn told(files: Files) -> Vec<String> {
    check(files)
        .iter()
        .map(|d| {
            let hint = d.hint.as_deref().unwrap_or("");
            let (line, col) = (d.pos.line, d.pos.col);
            format!("{}:{line}:{col} {} {} | {hint}", d.file, d.id, d.msg)
        })
        .collect()
}

const HIDES: &str = "struct Hidden {
\tint x = 1
}

typedef int Id

pub struct Point {
\tint x = 1
}

Hidden Point.raw() {
\treturn Hidden{}
}

void Point.set(mut self, Hidden h) {
\tself.x = h.x
}

int!Hidden Point.fail() {
\treturn self.x
}

pub struct S {
\tHidden h
\t[]?Hidden more
}

pub enum En {
\tA(Hidden h)
\tB
}

pub const Hidden H = Hidden{x: 1}

pub typedef map[str]Hidden Name

pub []Hidden all() {
\treturn []
}

pub void ids(Id a, void(Hidden) f) {
}

typedef Point Own

pub ?Own own() {
\treturn none
}

pub typedef int Idx

pub void more(void(Idx, Id) f) {
}
";

#[test]
fn a_type_without_pub_in_what_others_see_is_said_once_at_the_declaration() {
    let shows = |line: u32, col: u32, name: &str, ty: &str, keep: &str| {
        format!(
            "geo.dif:{line}:{col} R16.private_in_pub `{name}` is public but its type `{ty}` is not | add pub to {ty} or {keep}"
        )
    };
    let main = "use geo\n\nvoid main() {\n\tprint(geo.all())\n\tprint(geo.own())\n}\n";
    assert_eq!(
        told(&[("main.dif", main), ("geo.dif", HIDES)]),
        [
            shows(
                11,
                1,
                "Point.raw",
                "Hidden",
                "make raw a function without pub"
            ),
            shows(
                15,
                26,
                "Point.set",
                "Hidden",
                "make set a function without pub"
            ),
            shows(
                19,
                5,
                "Point.fail",
                "Hidden",
                "make fail a function without pub"
            ),
            shows(24, 2, "S", "Hidden", "keep S private"),
            shows(29, 4, "En", "Hidden", "keep En private"),
            shows(33, 11, "H", "Hidden", "keep H private"),
            shows(35, 21, "Name", "Hidden", "keep Name private"),
            shows(37, 7, "all", "Hidden", "keep all private"),
            shows(41, 14, "ids", "Id", "keep ids private"),
            shows(41, 25, "ids", "Hidden", "keep ids private"),
            shows(46, 6, "own", "Own", "keep own private"),
            shows(52, 25, "more", "Id", "keep more private"),
        ]
    );
}

#[test]
fn a_type_without_pub_may_stand_in_what_stays_in_its_file() {
    let geo = "struct Hidden {\n\tint x = 1\n}\n\nstruct Keeps {\n\tHidden h = Hidden{}\n}\n\nHidden Keeps.get() {\n\treturn self.h\n}\n\nHidden take(Hidden h) {\n\treturn h\n}\n\npub int f() {\n\tKeeps k = Keeps{}\n\tHidden h = take(k.get())\n\treturn h.x\n}\n";
    let main = "use geo\n\nvoid main() {\n\tprint(geo.f())\n}\n";
    prints(&[("main.dif", main), ("geo.dif", geo)], "1\n");
}

const PUBLIC: &str = "pub struct Point {
\tint x = 1
\tint y
}

pub enum Shape {
\tCircle(int r)
\tEmpty
}

struct Secret {
\tint x = 1
}

pub Point mk() {
\treturn Point{y: 0}
}
";

#[test]
fn a_type_without_pub_cannot_be_named_outside_its_file() {
    let main = "use net.geo\n\nvoid show([]geo.Secret s) {\n}\n\nvoid geo.Secret.f() {\n}\n\nvoid main() {\n\t_ = geo.Secret{}\n}\n";
    let want = |line: u32, col: u32| {
        format!("main.dif:{line}:{col} R16.not_public `Secret` is not public in module `net.geo` | add pub before the declaration at net/geo.dif:11:1")
    };
    assert_eq!(
        told(&[("main.dif", main), ("net/geo.dif", PUBLIC)]),
        [want(3, 13)]
    );
    let main = "use net.geo\n\nvoid geo.Secret.f() {\n}\n\nvoid main() {\n}\n";
    assert_eq!(
        told(&[("main.dif", main), ("net/geo.dif", PUBLIC)]),
        [want(3, 6)]
    );
}

#[test]
fn an_unknown_type_of_a_module_suggests_a_public_one() {
    let main = "use net.geo\n\nvoid main() {\n\tgeo.Pont p = geo.mk()\n\tprint(p)\n}\n";
    assert_eq!(
        told(&[("main.dif", main), ("net/geo.dif", PUBLIC)]),
        ["main.dif:4:2 R4.unknown_type unknown type `geo.Pont` | did you mean geo.Point?"]
    );
    // the name of a private type is never offered
    let main = "use net.geo\n\nvoid main() {\n\tgeo.Secrt s = 1\n}\n";
    let got = told(&[("main.dif", main), ("net/geo.dif", PUBLIC)]);
    assert!(!got.concat().contains("geo.Secret"), "{got:?}");
}

#[test]
fn a_method_is_declared_in_the_file_of_its_type() {
    let main = "use net.geo\nuse std.io as sio\n\nint geo.Point.twice() {\n\treturn 2\n}\n\nint sio.IoErr.twice() {\n\treturn 2\n}\n\nvoid main() {\n}\n";
    let want = |line: u32, place: &str| {
        format!("main.dif:{line}:5 R16.foreign_method `twice` cannot be a method here: its type `geo.Point` belongs to another module | put twice in {place}")
    };
    let standard = "main.dif:8:5 R16.foreign_method `twice` cannot be a method here: its type `io.IoErr` belongs to another module | write a function that takes the value as its first parameter";
    assert_eq!(
        told(&[("main.dif", main), ("net/geo.dif", PUBLIC)]),
        [want(4, "net/geo.dif"), standard.to_string()]
    );
}

#[test]
fn a_message_names_a_type_by_its_module_path_and_a_hint_by_the_bound_name() {
    let main = "use a.x\nuse b.x as bx\n\nvoid main() {\n\tx.Point p = bx.Point{y: 0}\n\tx.Shape s = x.Shape.Empty\n\tswitch s {\n\tcase x.Shape.Empty:\n\t\tprint(1)\n\t}\n\tswitch s {\n\tcase x.Shape.Empt:\n\t\tprint(1)\n\tcase Empty:\n\t\tprint(1)\n\tdefault:\n\t\tprint(1)\n\t}\n\tx.Point q = x.Point{}\n\tprint(q.z)\n\tbx.Shape t = s\n\tprint(x.Shape.Cirle(1))\n}\n";
    let files = [("main.dif", main), ("a/x.dif", PUBLIC), ("b/x.dif", PUBLIC)];
    assert_eq!(
        told(&files),
        [
            "main.dif:5:14 R8.type_mismatch expected a.x.Point, found b.x.Point | ",
            "main.dif:7:2 R10.switch_missing switch does not handle a.x.Shape.Circle | add case x.Shape.Circle: …, or default:",
            "main.dif:12:7 R4.no_variant `a.x.Shape` has no variant `Empt` | did you mean x.Shape.Empty?",
            "main.dif:19:14 R5.missing_fields `a.x.Point` needs a value for `y` | x.Point{y: 0}",
            "main.dif:20:8 R4.no_field `a.x.Point` has no field `z` | did you mean x?",
            "main.dif:21:15 R8.type_mismatch expected b.x.Shape, found a.x.Shape | ",
            "main.dif:22:8 R4.no_variant `a.x.Shape` has no variant `Cirle` | did you mean x.Shape.Circle?",
        ]
    );
}

/// Each hint is put into the program as it stands, until nothing is left to say.
#[test]
fn following_the_hints_about_types_of_a_module_gives_a_program_that_runs() {
    let geo = PUBLIC;
    let start = "use net.geo\n\nvoid main() {\n\tp = geo.mk()\n\tgeo.Pont q = geo.Point{}\n\tgeo.Shape s = geo.Shape.Empty\n\tswitch s {\n\t}\n\tprint(p)\n\tprint(q)\n}\n";
    let steps = [
        ("p = geo.mk()", "geo.Point p = geo.mk()"),
        ("geo.Pont", "geo.Point"),
        ("geo.Point{}", "geo.Point{y: 0}"),
        (
            "switch s {\n",
            "switch s {\n\tcase geo.Shape.Circle:\n\tdefault:\n\t\tprint(2)\n",
        ),
    ];
    let mut main = start.to_string();
    for (from, to) in steps {
        let got = told(&[("main.dif", &main), ("net/geo.dif", geo)]);
        assert!(!got.is_empty(), "{main}");
        main = main.replace(from, to);
    }
    let files = [("main.dif", main.as_str()), ("net/geo.dif", geo)];
    prints(&files, "2\nPoint{x: 1, y: 0}\nPoint{x: 1, y: 0}\n");
}

/// `main` has a value of a type of a module it does not use itself.
#[test]
fn a_value_of_a_type_of_a_module_that_is_not_used_keeps_its_type() {
    let a = "use net.geo\n\nstruct W[T] {\n\tT v\n}\n\npub geo.Point mk() {\n\tW[geo.Point] w = W{v: geo.Point{y: 2}}\n\treturn w.v\n}\n\npub typedef geo.Point Spot\n";
    let main = "use a\n\nvoid main() {\n\ta.Spot s = a.mk()\n\tprint(s)\n\tprint(a.mk().y)\n}\n";
    let files = [("main.dif", main), ("a.dif", a), ("net/geo.dif", PUBLIC)];
    prints(&files, "Point{x: 1, y: 2}\n2\n");
    let wrong = main.replace("a.Spot s", "int s");
    let files = [
        ("main.dif", wrong.as_str()),
        ("a.dif", a),
        ("net/geo.dif", PUBLIC),
    ];
    let got = told(&files);
    assert_eq!(
        got,
        ["main.dif:4:10 R8.type_mismatch expected int, found net.geo.Point | "]
    );
}

#[test]
fn types_of_modules_stand_in_a_generic_and_in_the_result_of_main() {
    let a = "pub struct P {\n\tint n\n}\n\npub enum Bad {\n\tNo(P p)\n}\n";
    let main = "use a\n\nstruct Box[T] {\n\tT v\n\t[]T more = []\n}\n\nT first[T](T v, T w) {\n\tif v == w {\n\t\treturn w\n\t}\n\treturn v\n}\n\nvoid!a.Bad main() {\n\tBox[a.P] b = Box{v: a.P{n: 1}}\n\tb.more.push(first(b.v, a.P{n: 2}))\n\tprint(b)\n\tmap[a.P]Box[a.P] m = {b.v: b}\n\tprint(m)\n\treturn err(a.Bad.No(b.v))\n}\n";
    let files = [("main.dif", main), ("a.dif", a)];
    let want = (
        "Box{v: P{n: 1}, more: [P{n: 1}]}\n{P{n: 1}: Box{v: P{n: 1}, more: [P{n: 1}]}}\n",
        "error: Bad.No(P{n: 1})\n",
        1,
    );
    let got = dif(&files, &["run", "main.dif"]);
    assert_eq!((got.0.as_str(), got.1.as_str(), got.2), want);
}

#[test]
fn the_standard_type_is_named_without_the_module_that_brought_it_first() {
    let a =
        "use std.io\n\npub int f(io.IoErr e) {\n\tswitch e {\n\tdefault:\n\t\treturn 1\n\t}\n}\n";
    let main = "use std.io\nuse a\n\nint g(io.IoErr e) {\n\treturn e\n}\n\nvoid main() {\n}\n";
    assert_eq!(
        told(&[("main.dif", main), ("a.dif", a)]),
        ["main.dif:5:9 R8.type_mismatch expected int, found io.IoErr | "]
    );
}

#[test]
fn a_type_of_a_module_called_io_never_takes_the_place_of_the_standard_one() {
    let main = "use std.io as sio\nuse io\n\nvoid main() {\n\tsio.IoErr e = sio.IoErr.NotFound(\"a\")\n\tprint(e)\n}\n";
    let io = "pub enum IoErr {\n\tMine\n}\n";
    prints(
        &[("main.dif", main), ("io.dif", io)],
        "IoErr.NotFound(\"a\")\n",
    );
}

const CROSS: &str = r#"use std.io
use net.geo

struct Own {
	int y
}

struct Box[T] {
	T v
}

T Box[T].get() {
	return self.v
}

void Box[T].set(mut self, T v) {
	self.v = v
}

enum Opt[T] {
	None
	Some(T v)
}

Opt[T] Opt[T].same() {
	return self
}

Box[T] mk[T](T v) {
	return Box{v: v}
}

T first[T]([]T xs) {
	return xs[0]
}

typedef Box[geo.P] Pb
typedef Box[io.IoErr] Eb

const Box[geo.P] C = Box{v: geo.P{x: 7}}

void own() {
	Box[Own] b = Box{v: Own{y: 1}}
	b.set(Own{y: 2})
	Box[Box[Own]] n = Box{v: b}
	[]Box[Own] l = [b]
	map[str]Box[Own] m = {"a": b}
	Opt[Box[Own]] o = Opt.Some(b)
	print(b.get())
	print(n.get().get().y)
	print(first(l))
	print(m)
	print(o.same())
	print(b == mk(Own{y: 2}))
}

void foreign() {
	Box[geo.P] b = Box{v: geo.mk()}
	b.set(geo.P{x: 2})
	Box[Box[geo.P]] n = Box{v: b}
	[]Box[geo.P] l = [b]
	map[str]Box[geo.P] m = {"a": b}
	Opt[Box[geo.P]] o = Opt.Some(b)
	Box[geo.E] e = Box{v: geo.E.B(4)}
	Pb t = mk(geo.mk())
	?Box[geo.P] q = some(t)
	print(b.get())
	print(n.get().get().x)
	print(first(l))
	print(m)
	print(o.same())
	print(e.get())
	print(t)
	print(q)
	print(C.get())
	print(b == mk(geo.P{x: 2}))
	switch o {
	case Opt.Some(v):
		print(v.get().x)
	case Opt.None:
		print("none")
	}
	switch e.get() {
	case geo.E.B(k):
		print(k)
	case geo.E.A:
		print("a")
	}
}

void standard() {
	Box[io.IoErr] b = Box{v: io.IoErr.NotFound("s")}
	Box[Box[io.IoErr]] n = Box{v: b}
	[]Box[io.IoErr] l = [b]
	map[str]Box[io.IoErr] m = {"a": b}
	Opt[Box[io.IoErr]] o = Opt.Some(b)
	Eb t = mk(io.IoErr.NotFound("t"))
	Opt[io.IoErr] p = Opt.Some(b.get())
	print(b.get())
	print(n.get().get())
	print(first(l))
	print(m)
	print(o.same())
	print(t)
	print(p)
	print(b == mk(io.IoErr.NotFound("s")))
	switch b.get() {
	case io.IoErr.NotFound(path):
		print(path)
	default:
		print("other")
	}
}

void main() {
	own()
	foreign()
	standard()
}
"#;

const CROSS_GEO: &str = r#"pub struct P {
	int x
}

int P.twice() {
	return self.x
}

pub enum E {
	A
	B(int n)
}

pub P mk() {
	return P{x: 9}
}
"#;

#[test]
fn a_generic_type_takes_own_foreign_and_standard_types_nested_too() {
    prints(
        &[("main.dif", CROSS), ("net/geo.dif", CROSS_GEO)],
        r#"Own{y: 2}
2
Box{v: Own{y: 2}}
{"a": Box{v: Own{y: 2}}}
Opt.Some(Box{v: Own{y: 2}})
true
P{x: 2}
2
Box{v: P{x: 2}}
{"a": Box{v: P{x: 2}}}
Opt.Some(Box{v: P{x: 2}})
E.B(4)
Box{v: P{x: 9}}
some(Box{v: P{x: 9}})
P{x: 7}
true
2
4
IoErr.NotFound("s")
IoErr.NotFound("s")
Box{v: IoErr.NotFound("s")}
{"a": Box{v: IoErr.NotFound("s")}}
Opt.Some(Box{v: IoErr.NotFound("s")})
Box{v: IoErr.NotFound("t")}
Opt.Some(IoErr.NotFound("s"))
true
s
"#,
    );
}

#[test]
fn a_method_of_an_own_generic_type_stays_own_with_a_standard_argument() {
    let main = "use std.io\n\nstruct Box[T] {\n\tT v\n}\n\nenum Opt[T] {\n\tSome(T v)\n}\n\nT Box[T].get() {\n\treturn self.v\n}\n\nOpt[T] Opt[T].same() {\n\treturn self\n}\n\nvoid main() {\n\tBox[io.IoErr] b = Box{v: io.IoErr.NotFound(\"a\")}\n\tOpt[io.IoErr] o = Opt.Some(b.get())\n\tprint(o.same())\n}\n";
    prints(&[("main.dif", main)], "Opt.Some(IoErr.NotFound(\"a\"))\n");

    // the key that tells the standard type apart stays out of the C names
    let start = Start::single("main.dif", main.as_bytes());
    let c = dif::compile_program(&start, &memory(&[("main.dif", main)])).unwrap();
    assert!(c.contains("io_IoErr") && !c.contains("0io"));
}

/// Every `declare it with a type: …` hint of `main`, pasted over the line it is for.
fn paste_declarations(files: Files) -> String {
    let mut lines: Vec<String> = files[0].1.lines().map(String::from).collect();
    for d in check(files) {
        if let Some(decl) = d
            .hint
            .as_deref()
            .and_then(|h| h.strip_prefix("declare it with a type: "))
        {
            lines[d.pos.line as usize - 1] = format!("\t{decl}");
        }
    }
    lines.join("\n") + "\n"
}

#[test]
fn a_pasted_instance_names_its_arguments_as_the_file_binds_them() {
    let main = "use net.geo\n\nstruct Box[T] {\n\tT v\n}\n\nBox[T] mk[T](T v) {\n\treturn Box{v: v}\n}\n\nvoid main() {\n\tb = mk(mk(geo.mk()))\n\tprint(b)\n}\n";
    let pasted = paste_declarations(&[("main.dif", main), ("net/geo.dif", CROSS_GEO)]);
    assert!(pasted.contains("\tBox[Box[geo.P]] b = "), "{pasted}");
    prints(
        &[("main.dif", &pasted), ("net/geo.dif", CROSS_GEO)],
        "Box{v: Box{v: P{x: 9}}}\n",
    );

    let main = "use c as b\nuse b as c\n\nstruct Box[T] {\n\tT v\n}\n\nvoid main() {\n\tBox[b.P] q = Box{v: b.mk()}\n\tx = q\n\tprint(x)\n}\n";
    let other = "pub struct P {\n\tstr s\n}\n";
    let files = [("main.dif", main), ("c.dif", CROSS_GEO), ("b.dif", other)];
    let pasted = paste_declarations(&files);
    assert!(pasted.contains("\tBox[b.P] x = q"), "{pasted}");
    let files = [("main.dif", pasted.as_str()), files[1], files[2]];
    prints(&files, "Box{v: P{x: 9}}\n");
}

#[test]
fn a_generic_type_of_a_module_is_one_wherever_it_is_written() {
    let written = [
        "void f(geo.Box[int] b) {\n\tprint(b.v)\n}",
        "struct S {\n\tgeo.Box[int] b\n}",
        "typedef geo.Box[int] A",
        "struct B[T] {\n\tT v\n}\n\nvoid f(B[geo.Box[int]] b) {\n\tprint(b.v.v)\n}",
        "void f() {\n\tgeo.Box[int] b = geo.Box{v: 1}\n\tprint(b)\n}",
        "void f[T](T v) {\n\tgeo.Box[T] b = geo.Box{v: v}\n\tprint(b)\n}",
    ];
    for text in written {
        let main = format!("use geo\n\n{text}\n\nvoid main() {{\n}}\n");
        let public = told(&[("main.dif", &main), ("geo.dif", BOXES)]);
        assert!(public.is_empty(), "{text}: {public:#?}");
        let private = told(&[
            ("main.dif", &main),
            ("geo.dif", "struct Box[T] {\n\tT v\n}\n"),
        ]);
        assert_eq!(private.len(), 1, "{text}: {private:#?}");
        assert!(private[0].contains("R16.not_public"), "{private:#?}");
    }
}

#[test]
fn arguments_after_a_type_of_a_module_that_takes_none_are_reported() {
    let main = "use geo\n\nvoid f(geo.P[int] p) {\n}\n\nvoid main() {\n}\n";
    assert_eq!(
        told(&[("main.dif", main), ("geo.dif", CROSS_GEO)]),
        ["main.dif:3:8 R5.list_form `geo.P[…]` is not how a list is written: `[]` goes in front of the element type | []geo.P"]
    );
}

#[test]
fn a_changing_method_of_a_module_is_named_with_its_module() {
    let geo = "pub struct P {\n\tint x\n}\n\nvoid P.inc(mut self) {\n\tself.x += 1\n}\n\npub P mk() {\n\treturn P{x: 1}\n}\n";
    let main = "use geo\n\nvoid main() {\n\tgeo.mk().inc()\n}\n";
    assert_eq!(
        told(&[("main.dif", main), ("geo.dif", geo)]),
        ["main.dif:4:2 R7.changes_self_needs_var `geo.P.inc` changes self and needs a variable | store the value in a variable first"]
    );
}

const OWN_IO: &str = "pub enum IoErr {\n\tMine\n}\n\npub int f() {\n\treturn 1\n}\n";

#[test]
fn with_std_io_an_own_pub_io_err_is_reached_under_another_name() {
    let main =
        "use std.io as sio\nuse io\n\nvoid main() {\n\tio.IoErr m = io.IoErr.Mine\n\tprint(m)\n}\n";
    let files = [("main.dif", main), ("io.dif", OWN_IO)];
    assert_eq!(
        told(&files)[0],
        "main.dif:5:2 R4.unknown_type unknown type `io.IoErr` | give the module `io` another name with `as`"
    );
    let named = main
        .replace("use io\n", "use io as mine\n")
        .replace("io.IoErr m = io.", "mine.IoErr m = mine.");
    prints(&[("main.dif", &named), ("io.dif", OWN_IO)], "IoErr.Mine\n");
}

const GIVES_STD: &str = "use std.io\n\npub io.IoErr g() {\n\treturn io.IoErr.NotFound(\"q\")\n}\n";

#[test]
fn an_own_io_err_and_the_standard_one_are_two_instances_of_a_generic() {
    let main = "use b\nuse io\n\nT same[T](T v) {\n\treturn v\n}\n\nvoid main() {\n\tprint(io.f())\n\tprint(same(b.g()))\n\tprint(same(io.IoErr.Mine))\n}\n";
    let files = [("main.dif", main), ("io.dif", OWN_IO), ("b.dif", GIVES_STD)];
    prints(&files, "1\nIoErr.NotFound(\"q\")\nIoErr.Mine\n");

    let main = "use b\nuse io\n\nstruct Box[T] {\n\tT v\n}\n\nBox[T] mk[T](T v) {\n\treturn Box{v: v}\n}\n\nvoid main() {\n\tBox[io.IoErr] x = mk(b.g())\n}\n";
    let files = [("main.dif", main), ("io.dif", OWN_IO), ("b.dif", GIVES_STD)];
    assert_eq!(
        told(&files),
        ["main.dif:13:20 R8.type_mismatch expected Box[io.IoErr], found Box[std.io.IoErr] | "]
    );
}

#[test]
fn a_type_of_a_module_in_a_value_or_message_is_named_as_the_file_writes_it() {
    let geo = "pub struct P {\n\tint x\n}\n\npub enum E {\n\tOne\n\tTwo(int n)\n}\n";
    let main =
        "use net.geo\n\nvoid main() {\n\tgeo.P = 3\n\tprint(geo.E.Two)\n\tprint(geo.E.One())\n}\n";
    assert_eq!(
        told(&[("main.dif", main), ("net/geo.dif", geo)]),
        [
            "main.dif:4:2 R8.type_as_value `geo.P` is a type, not a value | ",
            "main.dif:5:8 R8.variant_needs_values `net.geo.E.Two` needs its values: geo.E.Two(int n) | ",
            "main.dif:6:8 R8.variant_no_values `net.geo.E.One` has no values; write geo.E.One | ",
        ]
    );
}

/// `told`, failing instead of waiting for a check that does not end.
fn told_in_time(files: [(&'static str, String); 2]) -> Vec<String> {
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let files = [(files[0].0, &*files[0].1), (files[1].0, &*files[1].1)];
        send.send(told(&files))
    });
    let limit = std::time::Duration::from_secs(20);
    receive.recv_timeout(limit).expect("the check does not end")
}

#[test]
fn a_type_of_a_module_with_arguments_is_one_message_in_every_nesting() {
    let geo = "pub struct Pair[A, B] {\n\tA a\n\tB b\n}\n\nstruct Hidden[T] {\n\tT v\n}\n\npub struct P {\n\tint x\n}\n";
    let types = [
        ("g.Pair", "R27.type_arg_count"),
        ("g.Hidden", "R16.not_public"),
        ("g.P", "R5.list_form"),
        ("g.Nope", "R4.unknown_type"),
    ];
    let nestings = [
        "void h(T x) {\n}",
        "void h(void(T) f) {\n}",
        "void h(void(mut T, int) f) {\n}",
        "void(T) h() {\n}",
        "T() h() {\n}",
        "struct S {\n\tvoid(T) f\n}",
        "void h() {\n\tvoid(T) f = h\n}",
        "typedef void(T) F",
        "void h([]T x) {\n}",
        "void h(map[T]str x) {\n}",
        "void h(map[str]T x) {\n}",
        "void h(?T x) {\n}",
        "void h(int!T x) {\n}",
        "struct B[U] {\n\tU v\n}\n\nvoid h(B[T] x) {\n}",
        "struct B[U] {\n\tU v\n}\n\nvoid h(B[void(T)] x) {\n}",
        "void h(map[str][](void(?T)) x) {\n}",
    ];
    // in an own generic the argument is its parameter
    let generic = [
        "void h[U](U u, void(T) f) {\n}",
        "void h[U](U u) {\n\tvoid(T) f = h\n}",
    ];
    for (name, id) in types {
        let plain = nestings.map(|n| n.replace('T', &format!("{name}[int]")));
        let nested = nestings.map(|n| n.replace('T', &format!("{name}[{name}[int]]")));
        let own = generic.map(|n| n.replace('T', &format!("{name}[U]")));
        for text in plain.iter().chain(&nested).chain(&own) {
            let main = format!("use g\n\n{text}\n\nvoid main() {{\n}}\n");
            let got = told_in_time([("main.dif", main), ("g.dif", geo.to_string())]);
            assert_eq!(got.len(), 1, "{text}: {got:#?}");
            assert!(got[0].contains(id), "{text}: {got:#?}");
        }
    }
}

#[test]
fn the_standard_type_is_of_no_file_to_put_a_method_in() {
    let main = "use a\nuse std.io\n\nint io.IoErr.f() {\n\treturn 1\n}\n\nvoid main() {\n}\n";
    let a = "use std.io\n\npub int g(io.IoErr e) {\n\treturn 1\n}\n";
    assert_eq!(
        told(&[("main.dif", main), ("a.dif", a)]),
        ["main.dif:4:5 R16.foreign_method `f` cannot be a method here: its type `io.IoErr` belongs to another module | write a function that takes the value as its first parameter"]
    );
}

/// A generic function, `struct` and `enum` of a module, with an abort and a private helper.
const UTIL: &str = "pub struct Box[T] {
\tT v
}

pub enum Tree[T] {
\tEmpty
\tLeaf(T value)
}

pub T max[ordered T](T a, T b) {
\treturn if bigger(a, b) { a } else { b }
}

bool bigger[ordered T](T a, T b) {
\treturn a > b
}

pub T nth[T]([]T xs, int i) {
\treturn xs[i]
}

pub Box[T] boxed[T](T v) {
\treturn Box{v: v}
}

pub []T empty[T]() {
\treturn []
}

pub const []int LIST = [2, 1, 0]
";

#[test]
fn an_instance_two_files_ask_for_is_in_the_c_once() {
    let main = "use util\nuse a\n\nvoid main() {\n\tprint(util.boxed(1) == a.one())\n}\n";
    let a = "use util as u\n\npub u.Box[int] one() {\n\treturn u.boxed(1)\n}\n";
    let files = [("main.dif", main), ("a.dif", a), ("util.dif", UTIL)];
    prints(&files, "true\n");
    let start = Start::single("main.dif", main.as_bytes());
    let c = dif::compile_program(&start, &memory(&files)).unwrap();
    let body = |l: &&str| l.contains("boxed") && l.ends_with('{') && !l.starts_with(' ');
    assert_eq!(c.lines().filter(body).count(), 1);
    let structs = c
        .lines()
        .filter(|l| l.starts_with("struct ") && l.contains("_Box_"));
    assert_eq!(structs.count(), 1);
}

#[test]
fn an_abort_in_an_instance_names_the_file_of_the_declaration() {
    let main = "use lib.util\n\nvoid main() {\n\tprint(util.nth([\"a\"], 3))\n}\n";
    let (out, err, code) = dif(
        &[("main.dif", main), ("lib/util.dif", UTIL)],
        &["run", "main.dif"],
    );
    let want = "panic: index 3 out of bounds for length 1 (lib/util.dif:19:11)\n";
    assert_eq!((&*out, &*err, code), ("", want, 2));
}

/// `[` after a name of a module opens an index, except after a generic one.
#[test]
fn a_list_of_a_module_is_indexed_by_everything_that_reads_like_a_type() {
    let main = "use util\n\nconst int I = 1\n\nint inc(int n) {\n\treturn n + 1\n}\n\nvoid main() {\n\tint i = 0\n\tprint([util.LIST[I], util.LIST[i], util.LIST[inc(i)]])\n\tprint([util.LIST[util.LIST[0]], util.LIST[util.LIST[I]]])\n\tprint([util.LIST[util.max(I, i)], util.LIST[inc(util.LIST[I])]])\n}\n";
    prints(
        &[("main.dif", main), ("util.dif", UTIL)],
        "[1, 2, 1]\n[0, 1]\n[1, 0]\n",
    );
}

#[test]
fn type_arguments_at_a_value_of_a_module_are_removed_only_in_the_file_of_the_call() {
    let lines = [
        ("print(util.max[int](1, 3))", "print(util.max(1, 3))"),
        (
            "print(\"{util.max[int](1, 3)}\")",
            "print(\"{util.max(1, 3)}\")",
        ),
        (
            "[]int xs = util.empty[int]()\n\tprint(xs)",
            "[]int xs = util.empty()\n\tprint(xs)",
        ),
        (
            "util.Tree[int] t = util.Tree[int].Empty\n\tprint(t)",
            "util.Tree[int] t = util.Tree.Empty\n\tprint(t)",
        ),
        (
            "util.Tree[[]int] t = util.Tree[[]int].Leaf([1])\n\tprint(t)",
            "util.Tree[[]int] t = util.Tree.Leaf([1])\n\tprint(t)",
        ),
        (
            "util.Tree[util.Box[int]] t = util.Tree[util.Box[int]].Leaf(util.boxed(1))\n\tprint(t)",
            "util.Tree[util.Box[int]] t = util.Tree.Leaf(util.boxed(1))\n\tprint(t)",
        ),
        (
            "int(int, int) f = util.max[int]\n\tprint(f(1, 2))",
            "int(int, int) f = util.max\n\tprint(f(1, 2))",
        ),
    ];
    for (old, new) in lines {
        let program = |line: &str| format!("use util\n\nvoid main() {{\n\t{line}\n}}\n");
        let util = format!("{UTIL}\nvoid main() {{\n\tprint(max[int](1, 2))\n}}\n");
        let dir = folder_with(&[("main.dif", &program(old)), ("util.dif", &util)]);
        let r = dif_command::dif()
            .current_dir(&dir)
            .args(["fix", "main.dif"])
            .output()
            .unwrap();
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
        let (main, after) = (read("main.dif"), read("util.dif"));
        std::fs::remove_dir_all(&dir).unwrap();
        // only the first of the lines changes
        let first = |s: &'static str| s.split('\n').next().unwrap_or(s);
        let (was, is) = (first(old), first(new));
        let shown = format!("main.dif:4\n  - \t{was}\n  + \t{is}\nfixed 1 in main.dif\n");
        assert_eq!(String::from_utf8_lossy(&r.stdout), shown);
        assert_eq!((main, after), (program(new), util));
        assert_eq!(
            told(&[("main.dif", &program(new)), ("util.dif", UTIL)]),
            [""; 0]
        );
    }
}

/// The instances of all files count together, and the hint names the file that asks.
#[test]
fn the_cap_of_instances_names_the_file_of_the_call() {
    let step = |i| {
        format!(
            "int f{i}[T](T x) {{\n\treturn f{0}(util.boxed(x)) + f{0}([x])\n}}\n\n",
            i + 1
        )
    };
    let steps: String = (1..12).map(step).collect();
    let main = format!(
        "use util\n\n{steps}int f12[T](T x) {{\n\treturn 1\n}}\n\nvoid main() {{\n\tprint(f1(1))\n}}\n"
    );
    let got = told(&[("main.dif", &main), ("util.dif", UTIL)]);
    assert_eq!(got.len(), 1, "{got:#?}");
    assert!(got[0].starts_with("main.dif:"), "{got:#?}");
    assert!(
        got[0].contains(" R27.instance_count ") && got[0].contains("at main.dif:"),
        "{got:#?}"
    );
}

/// Types of three files with one name, as arguments and as the generic type around them.
#[test]
fn a_message_tells_the_type_arguments_of_equal_names_apart() {
    let geo = "pub struct P {\n\tint x\n}\n\npub struct Box[T] {\n\tT v\n}\n";
    let main = "use net.geo as g\n\nstruct P {\n\tint x\n}\n\nstruct Bo[T] {\n\tT v\n}\n\nvoid f(Bo[g.Box[P]] a, Bo[g.Box[g.P]] b) {\n\tprint(a == b)\n}\n\nvoid main() {\n}\n";
    assert_eq!(
        told(&[("main.dif", main), ("net/geo.dif", geo)]),
        ["main.dif:12:10 R8.binary_types cannot apply `==` to Bo[net.geo.Box[P]] and Bo[net.geo.Box[net.geo.P]] | "]
    );
}

/// What a hint writes for a type of a module is what the file calls it.
#[test]
fn a_hint_for_a_generic_of_a_module_writes_the_bound_name() {
    let main =
        "use net.util as u\n\nvoid main() {\n\tprint(u.Tree.Empty)\n\tprint(u.boxed(u.empty()))\n}\n";
    assert_eq!(
        told(&[("main.dif", main), ("net/util.dif", UTIL)]),
        [
            "main.dif:4:8 R27.type_arg_missing cannot infer `T` for `net.util.Tree.Empty`: no place names the type | declare a variable with the type first: u.Tree[…] x = u.Tree.Empty",
            "main.dif:5:8 R27.type_arg_missing cannot infer `T` for `boxed`: no place names the type | declare a variable with the type first: u.Box[…] x = u.boxed(u.empty())",
        ]
    );
}

/// `base` in a signature is the module that file uses, not what the caller calls `base`.
#[test]
fn a_type_in_a_generic_signature_is_that_of_the_file_of_the_declaration() {
    let pair = "pub struct Pair[A, B] {\n\tA first\n\tB second\n}\n";
    let util = "use base\n\npub base.Pair[T, T] twice[T](T v) {\n\treturn base.Pair{first: v, second: v}\n}\n\npub A left[A, B](base.Pair[A, B] p) {\n\treturn p.first\n}\n\npub base.Pair[A, B] open[A, B](A a) {\n\treturn open(a)\n}\n";
    let main = "use util\nuse other.base\nuse base as b\n\nvoid main() {\n\tb.Pair[int, str] p = b.Pair{first: 1, second: \"x\"}\n\tprint(util.left(p))\n\tprint(util.left(util.twice(\"y\")))\n\tbase.Pair[int, int] q = base.Pair{first: 2, second: 3}\n\tprint(q)\n}\n";
    let files = |main| {
        [
            ("main.dif", main),
            ("util.dif", util),
            ("base.dif", pair),
            ("other/base.dif", pair),
        ]
    };
    prints(&files(main), "1\ny\nPair{first: 2, second: 3}\n");
    let open = main.replace("print(q)", "print(util.open(q.first))");
    assert_eq!(
        told(&files(&open)),
        ["main.dif:10:8 R27.type_arg_missing cannot infer `B` for `open`: no place names the type | declare a variable with the type first: b.Pair[int, …] x = util.open(q.first)"]
    );
}

#[test]
fn brackets_after_a_name_of_a_module_that_is_not_generic_read_as_after_an_own_name() {
    let decls =
        "pub const []int xs = [1]\npub const int i = 1\npub int k(int n) {\n\treturn n\n}\n";
    let seen = |diags: Vec<Diag>| -> Vec<(&str, String)> {
        (diags.into_iter())
            .map(|d| (d.id, d.msg.replace("util.", "")))
            .collect()
    };
    let types = ["[]int", "?int", "int, int", "map[str]int"];
    let uses = [
        "print(N[T])",
        "print(N[T](1))",
        "int(int) g = N[T]\n\tprint(g(1))",
    ];
    for name in ["xs", "i", "k"] {
        for t in types {
            for line in uses {
                let line = line.replace('T', t);
                let body =
                    |name: &str| format!("void main() {{\n\t{}\n}}\n", line.replace('N', name));
                let single = body(name) + decls;
                let main = format!("use util\n\n{}", body(&format!("util.{name}")));
                let want = seen(check(&[("main.dif", &single)]));
                assert!(!want.is_empty(), "{single}");
                let got = seen(check(&[("main.dif", &main), ("util.dif", decls)]));
                assert_eq!(got, want, "{main}");
            }
        }
    }
    // no module of the program is needed for it
    let main = "use std.io\n\nvoid main() {\n\tprint(io.read_file[[]int])\n}\n";
    assert_eq!(check(&[("main.dif", main)])[0].id, "S1.expected_op");
}

#[test]
fn a_module_that_is_missing_leaves_the_brackets_after_its_names_alone() {
    let main = "use nope\n\nvoid main() {\n\tprint(nope.max[[]int](1))\n}\n";
    let diags = check(&[("main.dif", main)]);
    let ids: Vec<&str> = diags.iter().map(|d| d.id).collect();
    assert_eq!(ids, ["R16.module_not_found"]);
}

/// `void` in the type arguments of a module's old form leaves that module readable, so the files
/// that use it are still read with its generic names.
#[test]
fn a_void_type_argument_in_a_module_adds_no_message_to_its_user() {
    let main = "use a\n\nvoid main() {\n\tprint(a.f[int](1))\n\ta.go()\n}\n";
    let a = "use util\n\npub T f[T](T x) {\n\treturn x\n}\npub void go() {\n\tvoid(int) g = void(int a) { print(a) }\n\tutil.id[void(int)](g)(3)\n}\n";
    let util = "pub T id[T](T a) {\n\treturn a\n}\n";
    let diags = check(&[("main.dif", main), ("a.dif", a), ("util.dif", util)]);
    let in_main: Vec<_> = (diags.iter())
        .filter(|d| &*d.file == "main.dif")
        .map(|d| (d.id, d.pos.line, d.pos.col, d.hint.as_deref()))
        .collect();
    assert_eq!(in_main, [("R27.type_arg_inferred", 4, 11, Some("a.f(1)"))]);
}

/// The generic names of a broken module are unknown: what follows its names stays as first read.
#[test]
fn a_broken_module_leaves_the_brackets_after_its_names_alone() {
    let main = "use util\n\nvoid main() {\n\tprint(util.id[[]int]([1]))\n}\n";
    let util = "pub T id[T](T a {\n\treturn a\n}\n";
    let diags = check(&[("main.dif", main), ("util.dif", util)]);
    let files: Vec<&str> = diags.iter().map(|d| &*d.file).collect();
    assert_eq!(files, ["util.dif"], "{diags:#?}");
}

/// The value of a const is read in its own module: the `A` of `main.dif` is another one.
#[test]
fn a_case_with_an_enum_const_of_a_module_names_the_variant_of_that_module() {
    let geo = "pub enum Seat { Free, Taken }\n\nconst Seat A = Free\n\npub const Seat FREE = A\n";
    let main = "use geo\n\nconst geo.Seat A = geo.Seat.Taken\n\nvoid f(geo.Seat s) {\n\tif s == A: print(1)\n\tswitch s {\n\tcase geo.FREE: print(2)\n\tdefault: print(3)\n\t}\n}\n\nvoid main() {}\n";
    let place = at(main, "geo.FREE", 0);
    let want = diag(
        "R8.case_const",
        "main.dif",
        place,
        "`geo.FREE` is a const, but a case over geo.Seat names a variant",
        Some("`geo.FREE` is this variant: write Free"),
    )
    .fix(place.offset, place.offset + 8, "Free");
    assert_eq!(check(&[("main.dif", main), ("geo.dif", geo)]), [want]);
}
