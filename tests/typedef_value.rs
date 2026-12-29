//! A `typedef` name is no value (R2): where the type itself has to stand, one message names it,
//! with a fix where one replacement means the same.

use std::process::Command;

mod dif_command;

const DECLS: &str = "struct Point {
	int x
}

struct Box[T] {
	T v
}

enum Color {
	Red
	Rgb(int r)
}

enum Opt[T] {
	No
	Yes(T v)
}

typedef Point P
typedef P Q
typedef Color C
typedef Box[int] IB
typedef Opt[int] OI
typedef ?Point OP
typedef []int L
typedef int(int) Fn
typedef int Id
typedef str S

";

fn source(main: &str) -> String {
    format!("{DECLS}void main() {{\n{main}}}\n")
}

/// The messages of a program: id, message and hint.
fn messages(src: &str) -> Vec<(&'static str, String, Option<String>)> {
    dif::check_source(src)
        .into_iter()
        .map(|d| (d.id, d.msg, d.hint))
        .collect()
}

fn typedef(name: &str, ty: &str, hint: Option<&str>) -> (&'static str, String, Option<String>) {
    let msg = format!("`{name}` is a typedef; write the type it names: `{ty}`");
    ("R2.typedef_as_value", msg, hint.map(String::from))
}

/// The output of the fixed program.
fn run(src: &str) -> String {
    let c = dif::compile("main.dif", src.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}"));
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let k = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dif-typedef-{}-{k}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (c_file, exe) = (dir.join("main.c"), dir.join("main"));
    std::fs::write(&c_file, c).unwrap();
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let built = Command::new(cc)
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-o"])
        .arg(&exe)
        .arg(&c_file)
        .arg("-lm")
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let out = Command::new(&exe).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// `main` with a typedef name, the name, the type it names, the hint, and `main` after the fix.
const FIXED: &[(&str, &str, &str, &str, &str)] = &[
    (
        "\tprint(P{x: 1})\n",
        "P",
        "Point",
        "Point{x: 1}",
        "\tprint(Point{x: 1})\n",
    ),
    (
        "\tprint(Q{x: 2})\n",
        "Q",
        "Point",
        "Point{x: 2}",
        "\tprint(Point{x: 2})\n",
    ),
    (
        "\tprint(C.Red)\n",
        "C",
        "Color",
        "Color.Red",
        "\tprint(Color.Red)\n",
    ),
    (
        "\tprint(C.Rgb(3))\n",
        "C",
        "Color",
        "Color.Rgb(3)",
        "\tprint(Color.Rgb(3))\n",
    ),
    (
        "\tColor(int) f = C.Rgb\n\tprint(f(4))\n",
        "C",
        "Color",
        "Color.Rgb",
        "\tColor(int) f = Color.Rgb\n\tprint(f(4))\n",
    ),
    (
        "\tint n = 5\n\tprint(Id(n))\n",
        "Id",
        "int",
        "int(n)",
        "\tint n = 5\n\tprint(int(n))\n",
    ),
    (
        "\tBox[int] b = IB{v: 1}\n\tprint(b)\n",
        "IB",
        "Box[int]",
        "Box{v: 1}",
        "\tBox[int] b = Box{v: 1}\n\tprint(b)\n",
    ),
    (
        "\t?IB b = IB{v: 1}\n\tprint(b)\n",
        "IB",
        "Box[int]",
        "Box{v: 1}",
        "\t?IB b = Box{v: 1}\n\tprint(b)\n",
    ),
    (
        "\tOI o = OI.No\n\tprint(o)\n",
        "OI",
        "Opt[int]",
        "Opt.No",
        "\tOI o = Opt.No\n\tprint(o)\n",
    ),
    (
        "\tOI o = OI.Yes(1)\n\tprint(o)\n",
        "OI",
        "Opt[int]",
        "Opt.Yes(1)",
        "\tOI o = Opt.Yes(1)\n\tprint(o)\n",
    ),
];

#[test]
fn a_typedef_name_is_one_message_whose_fix_writes_the_type() {
    for &(main, name, ty, hint, new) in FIXED {
        let src = source(main);
        assert_eq!(messages(&src), [typedef(name, ty, Some(hint))], "{main}");
        let (out, left, n) = dif::fix_source("main.dif", &src, false);
        assert_eq!((out.as_str(), n), (source(new).as_str(), 1), "{main}");
        assert!(left.is_empty(), "{main}: {left:#?}");
        assert_eq!(run(&out), run(&source(new)), "{main}");
    }
}

/// No single replacement is right: the message stands alone, with a hint only where the
/// construct can be written at a place that tells its type.
#[test]
fn no_fix_where_no_replacement_means_the_same() {
    let cases = [
        ("print(OP{x: 1})", "OP", "?Point", None),
        ("print(L{x: 1})", "L", "[]int", None),
        ("print(Fn{x: 1})", "Fn", "int(int)", None),
        ("print(C{x: 1})", "C", "Color", None),
        ("print(IB{v: 1})", "IB", "Box[int]", Some("Box{v: 1}")),
        ("print(OI.No)", "OI", "Opt[int]", Some("Opt.No")),
        ("print(S(1))", "S", "str", None),
        ("print(P(1))", "P", "Point", None),
        ("print(Id(1, 2))", "Id", "int", None),
        ("print(P.zero())", "P", "Point", None),
        ("print(C.Blue)", "C", "Color", None),
        ("print(P)", "P", "Point", None),
    ];
    for (stmt, name, ty, hint) in cases {
        let src = source(&format!("\t{stmt}\n"));
        assert_eq!(messages(&src), [typedef(name, ty, hint)], "{stmt}");
        let (out, _, n) = dif::fix_source("main.dif", &src, false);
        assert_eq!((out, n), (src, 0), "{stmt}");
    }
}

/// The value the conversion cannot take is the next message, after the type is written.
#[test]
fn a_conversion_of_an_unfit_literal_is_the_typedef_message_alone() {
    let src = source("\tprint(Id(1.5))\n");
    assert_eq!(messages(&src), [typedef("Id", "int", Some("int(1.5)"))]);
}

/// The message does not depend on the value the type would take.
#[test]
fn a_const_of_a_converted_literal_has_one_message() {
    let src = source("\tprint(A)\n").replace("void main", "const int A = Id(2)\n\nvoid main");
    assert_eq!(messages(&src), [typedef("Id", "int", Some("int(2)"))]);
}

/// Patterns count for the `switch` and bind their values.
#[test]
fn a_typedef_in_a_pattern_adds_no_further_message() {
    let cases = [
        ("Color", "C", "C", "Red", "Rgb(r)", "Color"),
        ("Opt[int]", "OI", "OI", "No", "Yes(r)", "Opt"),
    ];
    for (ty, name, pat, first, second, written) in cases {
        let main = format!(
            "\t{ty} v = {written}.{first}\n\tswitch v {{\n\tcase {pat}.{first}:\n\t\tprint(0)\n\tcase {pat}.{second}:\n\t\tprint(r)\n\t}}\n"
        );
        let src = source(&main);
        let want = [
            typedef(name, ty, Some(&format!("case {written}.{first}:"))),
            typedef(name, ty, Some(&format!("case {written}.{second}:"))),
        ];
        assert_eq!(messages(&src), want, "{main}");
        let (out, left, n) = dif::fix_source("main.dif", &src, false);
        let new = main.replace(&format!("case {pat}."), &format!("case {written}."));
        assert_eq!((out.as_str(), n), (source(&new).as_str(), 2), "{main}");
        assert!(left.is_empty(), "{left:#?}");
        assert_eq!(run(&out), "0\n", "{main}");
    }
}

/// A method is checked as one of the type, so that its calls add no message.
#[test]
fn a_typedef_receiver_is_one_message_whose_calls_hold() {
    let method = "int P.get(int n) {\n\treturn self.x + n\n}\n\n";
    let src = source("\tPoint p = Point{x: 1}\n\tprint(p.get(2))\n")
        .replace("void main", &format!("{method}void main"));
    let want = typedef("P", "Point", Some("int Point.get(int n)"));
    assert_eq!(messages(&src), [want]);
    let (out, left, n) = dif::fix_source("main.dif", &src, false);
    assert_eq!((out.clone(), n), (src.replace("int P.", "int Point."), 1));
    assert!(left.is_empty(), "{left:#?}");
    assert_eq!(run(&out), "3\n");
}

#[test]
fn a_receiver_that_is_no_own_type_has_no_fix() {
    for (name, ty) in [("Id", "int"), ("IB", "Box[int]"), ("OP", "?Point")] {
        let method = format!("int {name}.get() {{\n\treturn 1\n}}\n\n");
        let src = source("\tprint(1)\n").replace("void main", &format!("{method}void main"));
        let hint = "methods are declared for struct and enum types of this module";
        assert_eq!(messages(&src), [typedef(name, ty, Some(hint))], "{name}");
        let (out, _, n) = dif::fix_source("main.dif", &src, false);
        assert_eq!((out, n), (src, 0), "{name}");
    }
}

/// Every copy of generic text reads the same place.
#[test]
fn a_typedef_in_generic_text_is_reported_once() {
    let first = "T first[T](T a) {\n\tprint(P{x: 1})\n\treturn a\n}\n\n";
    let src = source("\tprint(first(1))\n\tprint(first(\"a\"))\n")
        .replace("void main", &format!("{first}void main"));
    assert_eq!(messages(&src), [typedef("P", "Point", Some("Point{x: 1}"))]);
}

/// A variable or function with the name of a typedef is reported at its declaration; its uses
/// mean it, not the type.
#[test]
fn a_variable_or_function_of_the_name_keeps_its_uses() {
    for main in [
        "\tint C = 7\n\tprint(C.Red)\n\tprint(C)\n\tprint(C(1))\n",
        "\tfor int P in [1] {\n\t\tprint(P.x)\n\t}\n",
    ] {
        let ids: Vec<_> = messages(&source(main)).into_iter().map(|m| m.0).collect();
        assert_eq!(ids, ["R4.already_declared"], "{main}");
    }
    let src = source("\tprint(C.Red)\n\tprint(C())\n")
        .replace("void main", "int C() {\n\treturn 1\n}\n\nvoid main");
    let ids: Vec<_> = messages(&src).into_iter().map(|m| m.0).collect();
    assert_eq!(
        ids,
        [
            "R4.already_declared",
            "R2.typedef_as_value",
            "R2.typedef_as_value"
        ]
    );
}

/// `Name() { … }` of a typedef stays a function literal (R26).
#[test]
fn a_literal_that_returns_a_typedef_is_unchanged() {
    for (ty, literal, want) in [
        ("int", "Id() { return 4 }", "4\n"),
        ("Point", "P() { return Point{x: 1} }", "Point{x: 1}\n"),
    ] {
        let src = source(&format!("\t{ty}() f = {literal}\n\tprint(f())\n"));
        let ids: Vec<_> = dif::check_source(&src).iter().map(|d| d.id).collect();
        assert_eq!(ids, ["R26.literal_return_type"], "{literal}");
        assert_eq!(run(&dif::fix_source("main.dif", &src, false).0), want);
    }
}

fn dif(args: &[&str], dir: &std::path::Path) -> String {
    let out = dif_command::dif()
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// The type a `typedef` of a module names is written with the module.
#[test]
fn a_typedef_of_a_module_is_fixed_with_the_module_name() {
    let dir = std::env::temp_dir().join(format!("dif-typedef-mod-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let geo = "pub struct Point {\n\tint x\n}\n\npub enum Color {\n\tRed\n}\n\npub typedef Point Pt\npub typedef Color C\n";
    let main = "use geo\n\ntypedef geo.Point P\n\nvoid main() {\n\tprint(P{x: 1})\n\tprint(geo.Pt{x: 2})\n\tgeo.Color c = geo.C.Red\n\tswitch c {\n\tcase geo.C.Red:\n\t\tprint(geo.C.Red)\n\t}\n}\n";
    std::fs::write(dir.join("geo.dif"), geo).unwrap();
    std::fs::write(dir.join("main.dif"), main).unwrap();
    let checked = dif(&["check", "main.dif"], &dir);
    assert_eq!(checked.matches("error[R2]").count(), 5, "{checked}");
    assert_eq!(checked.matches("error[").count(), 5, "{checked}");
    dif(&["fix", "main.dif"], &dir);
    let fixed = std::fs::read_to_string(dir.join("main.dif")).unwrap();
    let want = main
        .replace("P{x", "geo.Point{x")
        .replace("geo.Pt", "geo.Point")
        .replace("geo.C.", "geo.Color.");
    assert_eq!(fixed, want);
    let out = dif(&["run", "main.dif"], &dir);
    assert_eq!(out, "Point{x: 1}\nPoint{x: 2}\nColor.Red\n");
    // as a value there is nothing to write instead
    let value = "use geo\n\nvoid main() {\n\tprint(geo.Pt)\n}\n";
    std::fs::write(dir.join("main.dif"), value).unwrap();
    let checked = dif(&["check", "main.dif"], &dir);
    assert_eq!(checked.matches("error[").count(), 1, "{checked}");
    let msg = "error[R2]: `geo.Pt` is a typedef; write the type it names: `geo.Point`";
    assert!(checked.contains(msg), "{checked}");
    let _ = std::fs::remove_dir_all(&dir);
}
