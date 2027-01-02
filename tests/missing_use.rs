//! A module of the program without its `use` line (R16), at every place of a type. Each program is
//! right as soon as the line stands on top.

use dif::diag::Diag;
use dif::{Memory, Start};

const GEO: &str = "pub struct Req {
	int n
}

pub enum Code {
	Ok
	Bad(int n)
}

pub enum Err {
	Lost
}

pub struct Box[T] {
	T v
}

pub typedef f64 meters

pub const int LIMIT = 9

pub Req make(int n): Req{n: n}

pub []Req all(): [make(1)]
";

fn check(src: &str) -> Vec<Diag> {
    let files = [
        ("geo.dif", GEO),
        ("shapes.dif", GEO),
        ("net/geo.dif", GEO),
        ("main.dif", src),
    ];
    let owned = |(k, v): (&str, &str)| (k.to_string(), v.as_bytes().to_vec());
    let memory = Memory(files.into_iter().map(owned).collect());
    dif::check_program(&Start::single("main.dif", src.as_bytes()), &memory, false).diags
}

/// `line:col id message | hint` for each diagnostic.
fn said(src: &str) -> Vec<String> {
    let line = |d: &Diag| {
        let hint = d.hint.as_deref().unwrap_or("-");
        format!("{}:{} {} {} | {hint}", d.pos.line, d.pos.col, d.id, d.msg)
    };
    check(src).iter().map(line).collect()
}

fn not_imported(place: &str, module: &str, hint: &str) -> String {
    format!("{place} R16.not_imported `{module}` is not imported | {hint}")
}

/// The place of the module name that is reported, and the program.
const TYPE_PLACES: &[(&str, &str)] = &[
    (
        "2:2",
        "void f() {\n\tgeo.Req r = geo.Req{n: 1}\n\tprint(r)\n}\n",
    ),
    (
        "2:2",
        "void f() {\n\tgeo.Req r = geo.make(1)\n\tprint(r)\n}\n",
    ),
    ("1:7", "int f(geo.Req r): r.n\n"),
    ("1:12", "void f(mut geo.Req r) {\n\tr.n = 2\n}\n"),
    ("1:1", "geo.Req f() {\n\treturn geo.make(1)\n}\n"),
    ("1:1", "geo.Req!geo.Err f(): geo.make(1)\n"),
    ("1:3", "[]geo.Req f(): []\n"),
    ("3:2", "struct Pair {\n\tint n\n\tgeo.Req r\n}\n"),
    (
        "2:2",
        "struct Pair {\n\tgeo.Req geo\n}\n\nint f(Pair p): p.geo.n\n",
    ),
    ("1:20", "enum Shape { Round(geo.Req r), Flat }\n"),
    ("2:4", "void f() {\n\t[]geo.Req rs = []\n\tprint(rs)\n}\n"),
    (
        "2:10",
        "void f() {\n\tmap[str]geo.Req m = {}\n\tprint(m)\n}\n",
    ),
    ("2:3", "void f() {\n\t?geo.Req r = none\n\tprint(r)\n}\n"),
    ("1:12", "void f(int!geo.Err r) {\n\tprint(r)\n}\n"),
    ("1:11", "void f([](geo.Req!geo.Err) r) {\n\tprint(r)\n}\n"),
    (
        "5:12",
        "struct Own[T] {\n\tT v\n}\n\nvoid f(Own[geo.Req] b) {\n\tprint(b)\n}\n",
    ),
    ("1:8", "void f(geo.Box[int] b) {\n\tprint(b)\n}\n"),
    ("2:2", "void f() {\n\tgeo.Box[[]int] b = geo.Box{v: [1]}\n\tprint(b)\n}\n"),
    // a field may have the name of the module
    ("6:2", "struct Pair {\n\tint geo\n}\n\nvoid f() {\n\tgeo.Req r = geo.make(1)\n\tPair p = Pair{geo: r.n}\n\tprint(p.geo)\n}\n"),
    (
        "1:12",
        "void f(int(geo.Req) g) {\n\tprint(g(geo.make(1)))\n}\n",
    ),
    ("1:8", "void f(geo.Req(int) g) {\n\tprint(g(1))\n}\n"),
    (
        "2:14",
        "void f() {\n\tprint(takes(geo.Req r: r.n))\n}\n\nbool takes[T](T x): true\n",
    ),
    // the source of a loop is read before its variable
    (
        "2:19",
        "void f() {\n\tfor geo.Req r in geo.all(): print(r)\n}\n",
    ),
    (
        "2:26",
        "void f() {\n\tfor int i, geo.Req r in geo.all(): print(i + r.n)\n}\n",
    ),
    ("1:9", "typedef geo.Req R\n"),
    ("1:7", "const geo.Req FIRST = geo.Req{n: 1}\n"),
    ("2:8", "void f() {\n\tprint(geo.Req{n: 1})\n}\n"),
    (
        "2:9",
        "void f() {\n\tprint([geo.Req{n: 1}, geo.Req{n: 2}])\n}\n",
    ),
    ("2:8", "void f() {\n\tprint(geo.Code.Ok)\n}\n"),
    ("2:8", "void f() {\n\tprint(geo.Code.Bad(1))\n}\n"),
    ("2:10", "void f() {\n\tprint(\"{geo.Code.Ok}\")\n}\n"),
    (
        "2:2",
        "test \"x\" {\n\tgeo.Req r = geo.make(1)\n\tassert(r.n == 1)\n}\n",
    ),
    ("1:8", "void f(geo.meters m) {\n\tprint(m)\n}\n"),
];

#[test]
fn every_place_of_a_type_names_the_missing_use_line_once() {
    for (place, src) in TYPE_PLACES {
        let want = not_imported(place, "geo", "add use geo at the top of the file");
        assert_eq!(said(src), [want], "{src}");
    }
}

#[test]
fn the_use_line_is_all_that_is_missing() {
    for (_, src) in TYPE_PLACES {
        let whole = format!("use geo\n\n{src}");
        assert_eq!(said(&whole), [""; 0], "{whole}");
    }
}

#[test]
fn a_module_used_many_times_is_reported_once() {
    let src = "geo.Req f(geo.Req a, []geo.Req b): a

void g(geo.Code c) {
	print(geo.LIMIT)
	geo.Req r = geo.make(2)
	print(r)
	switch c {
	case geo.Code.Ok: print(geo.Code.Ok)
	case geo.Code.Bad(n): print(n)
	}
	switch 9 {
	case geo.LIMIT: print(1)
	default: print(2)
	}
}
";
    let want = not_imported("1:11", "geo", "add use geo at the top of the file");
    assert_eq!(said(src), [want]);
}

#[test]
fn each_missing_module_has_its_own_message() {
    let src = "void f(geo.Req a, web.Req b) {\n\tprint(a)\n\tprint(b)\n}\n";
    let want = [
        not_imported("1:8", "geo", "add use geo at the top of the file"),
        not_imported("1:19", "web", "add use web at the top of the file"),
    ];
    assert_eq!(said(src), want);
}

#[test]
fn a_method_of_a_type_of_a_missing_module() {
    let want = not_imported("1:5", "geo", "add use geo at the top of the file");
    assert_eq!(said("int geo.Req.twice(): self.n * 2\n"), [want]);
}

/// `void shape.Draw()` is a method of a type with a small letter that is not declared.
#[test]
fn a_receiver_is_no_module() {
    let want = "1:6 R7.method_receiver `shape` is not a struct or enum of this module | \
                methods are declared for struct and enum types of this module";
    assert_eq!(said("void shape.Draw() {\n\tprint(1)\n}\n"), [want]);
}

#[test]
fn a_variable_may_have_the_name_of_the_module() {
    let src = "void f() {\n\tgeo.Req geo = geo.make(1)\n\tprint(geo)\n\tprint(geo.n)\n}\n";
    let want = not_imported("2:2", "geo", "add use geo at the top of the file");
    assert_eq!(said(src), [want]);
}

#[test]
fn the_hint_names_the_alias_or_the_module_that_is_meant() {
    let f = |uses: &str, module: &str| format!("{uses}\n\nint f({module}.Req r): r.n\n");
    let cases = [
        (f("use geo as g", "geo"), "geo", "`geo` is imported as `g`"),
        (
            f("use net.geo as g", "geo"),
            "geo",
            "`geo` is imported as `g`",
        ),
        (f("use shapes", "shaeps"), "shaeps", "did you mean shapes?"),
        // three letters are too few to guess
        (
            f("use geo", "goe"),
            "goe",
            "add use goe at the top of the file",
        ),
    ];
    for (src, module, hint) in cases {
        assert_eq!(said(&src), [not_imported("3:7", module, hint)], "{src}");
    }
}

fn no_effect(place: &str, text: &str) -> String {
    let hint = "use the value: assign it, pass it to a function, or return it";
    format!("{place} S4.no_effect `{text}` does nothing as a statement | {hint}")
}

/// An enum with a capital, a built-in type, a name of `std.c` that does not exist and a field.
#[test]
fn a_name_that_cannot_be_a_module_is_none() {
    for text in ["Color.Red", "int.Max", "c.Foo", "p.x"] {
        let body = match text {
            "p.x" => format!("{text} y"),
            _ => format!("{text} y = 1"),
        };
        let src = format!("void f() {{\n\t{body}\n}}\n");
        assert_eq!(said(&src), [no_effect("2:2", text)], "{src}");
    }
}

/// `p` is declared in the file, so `p.x` is a field and no type.
#[test]
fn a_field_as_a_statement_stays_without_effect() {
    let head = "struct P {\n\tint x\n\tint X\n}\n\n";
    let cases = [
        (
            "void f() {\n\tP p = P{x: 1, X: 2}\n\tp.x\n}\n",
            "8:2",
            "p.x",
        ),
        (
            "void f() {\n\tP p = P{x: 1, X: 2}\n\tp.X\n}\n",
            "8:2",
            "p.X",
        ),
        ("void f(P p) {\n\tp.X\n}\n", "7:2", "p.X"),
        ("void f(P p) {\n\tp.x y\n}\n", "7:2", "p.x"),
        ("void f(P p) {\n\tp.X y = 3\n}\n", "7:2", "p.X"),
        (
            "void f([]P ps) {\n\tfor P p in ps {\n\t\tp.X\n\t}\n}\n",
            "8:3",
            "p.X",
        ),
        (
            "const P p = P{x: 1, X: 2}\n\nvoid f() {\n\tp.X\n}\n",
            "9:2",
            "p.X",
        ),
    ];
    for (body, place, text) in cases {
        assert_eq!(
            said(&format!("{head}{body}")),
            [no_effect(place, text)],
            "{body}"
        );
    }
}

#[test]
fn a_name_without_a_type_behind_it_stays_unknown() {
    let calls = [
        ("print(geo.make(1))", "2:8"),
        ("print(geo.LIMIT)", "2:8"),
        ("geo.Show(1)", "2:2"),
        ("while geo.Ready {}", "2:8"),
    ];
    for (body, place) in calls {
        let want = format!("{place} R4.unknown_name unknown name `geo` | -");
        assert_eq!(said(&format!("void f() {{\n\t{body}\n}}\n")), [want]);
    }
}
