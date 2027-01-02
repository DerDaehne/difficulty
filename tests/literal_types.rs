//! `Name() { … }` is a function literal wherever `Name` is a type (R26): a type parameter with
//! any type argument (R27), a typedef, an instance of a generic type, a type of a module.
//! Every program is built and run; the expected text of a value is written out by hand.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

mod dif_command;

const GEO: &str = "pub struct Spot {
	int x
}

pub struct Wrap[T] {
	T v
}

pub typedef ?int Maybe
";

const DECLS: &str = "enum Err {
	Bad(int n)
}

enum Color {
	Red
	Mix(int n)
}

struct Point {
	int x
}

struct Box[T] {
	T v
}

typedef ?int Maybe

int one() {
	return 1
}

int inc(int n) {
	return n + 1
}

T apply[T](T() f) {
	return f()
}

str show[T](T x, str(T) f) {
	return f(x)
}

T Box[T].get() {
	return apply(T() { return self.v })
}

";

/// The places of `T` in function literals, one line of output each; `a` is a `T`.
const PLACES: &str = "void go[T](T a) {
	print([a])
	T() stored = T() { return a }
	print([stored()])
	print([apply(T() { return a })])
	T() nested = T() {
		T() inner = T() { return apply(T() { return a }) }
		return inner()
	}
	print([nested()])
	[](T()) listed = [T() { return a }]
	print([listed[0]()])
	Box[T] box = Box{v: a}
	print([box.get()])
	print([a].map(T(T x) { return x }))
	str() local = str() {
		T y = a
		[]T ys = [y]
		return \"{ys}\"
	}
	print(local())
	print(show(a, str(T x) { return \"{[x]}\" }))
	print(apply([]T() { return [a] }))
	print(apply(() {
		?T maybe = a
		return maybe
	}))
	print(apply(() {
		T!Err result = a
		return result
	}))
	print(apply(() {
		Box[T] held = Box{v: a}
		return held
	}))
}
";

/// The lines of `PLACES` that print `[a]`; three with `some(a)`, `a` and `Box{v: a}` follow.
const LISTS: usize = 10;

/// A type argument, a value of it, and the value's text inside a list.
const ARGS: &[(&str, &str, &str)] = &[
    ("int", "5", "5"),
    ("?int", "1", "some(1)"),
    ("?int", "none", "none"),
    ("int!Err", "7", "ok(7)"),
    ("int!Err", "err(Err.Bad(2))", "err(Err.Bad(2))"),
    ("[]int", "[1, 2]", "[1, 2]"),
    ("[]?int", "[1, none]", "[some(1), none]"),
    ("[](int!Err)", "[4]", "[ok(4)]"),
    ("map[int]?int", "{1: 3}", "{1: some(3)}"),
    ("int()", "one", "one"),
    ("?int(int)", "?int(int n) { return n }", "FN"),
    ("?(int())", "one", "some(one)"),
    ("[](int(int))", "[inc]", "[inc]"),
    ("Point", "Point{x: 3}", "Point{x: 3}"),
    ("Color", "Color.Mix(4)", "Color.Mix(4)"),
    ("Maybe", "2", "some(2)"),
    ("Maybe!Err", "3", "ok(some(3))"),
    ("Box[?int]", "Box{v: 1}", "Box{v: some(1)}"),
    ("Box[int()]", "Box{v: one}", "Box{v: one}"),
];

const MODULE_ARGS: &[(&str, &str, &str)] = &[
    ("int", "5", "5"),
    ("geo.Spot", "geo.Spot{x: 8}", "Spot{x: 8}"),
    ("?geo.Spot", "geo.Spot{x: 8}", "some(Spot{x: 8})"),
    ("geo.Wrap[?int]", "geo.Wrap{v: 6}", "Wrap{v: some(6)}"),
    ("geo.Maybe", "2", "some(2)"),
];

struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let name = format!("dif-literal-types-{}-{n}", std::process::id());
        let dir = Dir(std::env::temp_dir().join(name));
        std::fs::create_dir_all(&dir.0).unwrap();
        std::fs::write(dir.0.join("geo.dif"), GEO).unwrap();
        dir
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dif(command: &str, main: &Path) -> (Option<i32>, String) {
    let out = dif_command::dif().arg(command).arg(main).output().unwrap();
    let text = [out.stdout, out.stderr].concat();
    (out.status.code(), String::from_utf8(text).unwrap())
}

/// The exit status and the output of a program that may use the module `geo`, after `dif fix`:
/// that each of its literals names a type it does not need is all that is wrong with it.
fn run(src: &str) -> (Option<i32>, String) {
    let dir = Dir::new();
    let main = dir.0.join("main.dif");
    std::fs::write(&main, src).unwrap();
    let (code, said) = dif("check", &main);
    assert_eq!(code, Some(1), "{src}");
    let is_literal =
        |l: &str| l.contains("error[R26]: this function literal names its return type");
    assert!(
        said.lines()
            .all(|l| is_literal(l) || l.starts_with("  hint: ")),
        "{said}"
    );
    let (code, said) = dif("fix", &main);
    assert_eq!(code, Some(0), "{said}");
    dif("run", &main)
}

fn prints(src: &str, want: &str) {
    assert_eq!(run(src), (Some(0), want.to_string()), "{src}");
}

fn every_place(uses: &str, args: &[(&str, &str, &str)]) {
    for (ty, value, text) in args {
        let main = format!("\nvoid main() {{\n\t{ty} a = {value}\n\tgo(a)\n}}\n");
        let (code, out) = run(&format!("{uses}{DECLS}{PLACES}{main}"));
        assert_eq!(code, Some(0), "{ty}: {out}");
        let text = match *text {
            // the text of a literal is its place, which the first line shows
            "FN" => out.lines().next().unwrap().trim_matches(['[', ']']),
            text => text,
        };
        let mut want = format!("[{text}]\n").repeat(LISTS);
        want += &format!("some({text})\nok({text})\nBox{{v: {text}}}\n");
        assert_eq!(out, want, "{ty}");
    }
}

#[test]
fn a_type_parameter_in_a_literal_takes_every_type_argument() {
    every_place("", ARGS);
}

#[test]
fn a_type_parameter_in_a_literal_works_in_a_file_that_uses_a_module() {
    every_place("use geo\n\n", MODULE_ARGS);
}

const TWICE: &str = "T apply[T](T() f) {
	return f()
}

T twice[T](T a) {
	T v = apply(T() { return a })
	return v
}

";

#[test]
fn a_literal_of_a_type_parameter_is_an_argument_in_an_instance() {
    let main = "void main() {\n\t?int x = 1\n\tprint(twice(x))\n\tprint(twice(1))\n}\n";
    prints(&format!("{TWICE}{main}"), "some(1)\n1\n");
}

#[test]
fn a_typedef_and_an_instance_of_a_generic_type_name_a_literal() {
    let main = "void main() {
	print(apply(() {
		Maybe first = 1
		return first
	}))
	print(apply(() {
		Box[int] second = Box{v: 1}
		return second
	}))
	print(apply(geo.Spot() { return geo.Spot{x: 1} }))
	print(apply(() {
		geo.Maybe third = 2
		return third
	}))
	print(apply(() {
		geo.Wrap[str] fourth = geo.Wrap{v: \"w\"}
		return fourth
	}))
}
";
    let want = "some(1)\nBox{v: 1}\nSpot{x: 1}\nsome(2)\nWrap{v: \"w\"}\n";
    prints(&format!("use geo\n\n{DECLS}{main}"), want);
}

fn messages(body: &str) -> Vec<String> {
    let src = format!(
        "{DECLS}void go[T](T a) {{\n\t{body}\n\tprint(a)\n}}\n\nvoid main() {{\n\tgo(1)\n}}\n"
    );
    let first = DECLS.lines().count() as u32 + 1;
    let show = |d: &dif::diag::Diag| {
        let line = d.pos.line - first;
        format!("{} {line}:{} {}", d.id, d.pos.col, d.msg)
    };
    dif::check_source(&src).iter().map(show).collect()
}

#[test]
fn map_checks_the_parameters_of_every_literal() {
    for (name, shown, value) in [
        ("T", "T", "a"),
        ("Point", "Point", "Point{x: 1}"),
        ("Maybe", "?int", "1"),
        ("Box[int]", "Box[int]", "Box{v: 1}"),
    ] {
        let body = format!("print([a].map({name}() {{ return {value} }}))");
        let want = format!("R8.type_mismatch 1:16 expected {shown}(T), found {shown}()");
        assert_eq!(messages(&body), [want], "{name}");
    }
}

#[test]
fn a_literal_is_no_statement_whatever_type_it_names() {
    for name in ["T", "Point", "Maybe", "Box[int]", "int"] {
        let literal = format!("{name}() {{ return a }}");
        let want = format!("S4.no_effect 1:2 `{literal}` does nothing as a statement");
        assert_eq!(messages(&literal), [want], "{name}");
    }
}

#[test]
fn a_function_with_a_block_after_it_stays_a_call() {
    for (before, call, after) in [
        ("_ = ", "one()", ""),
        ("_ = ", "apply(one)", ""),
        ("print([a].map(", "one()", "))"),
        ("print([a].map(", "apply()", "))"),
    ] {
        let col = 2 + before.len() + call.len() + 1;
        let want = format!("R26.block_argument 1:{col} this block after a call is not an argument");
        let body = format!("{before}{call} {{ return 1 }}{after}");
        assert_eq!(messages(&body), [want], "{body}");
    }
}

#[test]
fn a_generic_function_with_type_arguments_and_a_block_stays_a_call() {
    let call = "apply[int]() { return 1 }";
    for (before, after) in [("", ""), ("print([a].map(", "))")] {
        let col = 2 + before.len();
        let want = [
            format!("R27.type_arg_inferred 1:{} `[int]` does not belong here: the compiler finds the type itself", col + 5),
            format!("R26.block_argument 1:{} the block after the call of `apply[int]` is not an argument", col + 13),
        ];
        assert_eq!(
            messages(&format!("{before}{call}{after}")),
            want,
            "{before}"
        );
    }
}
