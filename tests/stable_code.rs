//! The C of a function depends on its own text and on what it uses, not on where it stands in the
//! file or on what else the program declares; messages name the right place all the same.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

mod dif_command;
mod in_parts;

type Files<'a> = &'a [(&'a str, &'a str)];

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
const PARTS: usize = 4;

fn code(files: Files) -> dif::Code {
    let mut modules = dif::Memory::default();
    for (path, text) in &files[1..] {
        modules.0.insert((*path).into(), (*text).into());
    }
    let start = dif::Start::single("main.dif", files[0].1.as_bytes());
    dif::program_code(&start, &modules).unwrap_or_else(|c| panic!("{c:#?}"))
}

fn parts(files: Files) -> Vec<String> {
    code(files).parts(PARTS)
}

/// Every function of `parts`, by its first line.
fn functions(parts: &[String]) -> BTreeMap<String, BTreeSet<String>> {
    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for part in parts {
        let mut rest = part.as_str();
        while let Some(line) = rest.split_inclusive('\n').next() {
            let head = line.split_once(") {").map(|(head, _)| head);
            let head = head.filter(|h| h.starts_with(|c: char| c.is_ascii_alphabetic()));
            let len = match head {
                Some(_) if !line.ends_with("}\n") => rest.find("\n}\n").unwrap() + 3,
                _ => line.len(),
            };
            if let Some(head) = head {
                let texts = found.entry(head.into()).or_default();
                texts.insert(rest[..len].into());
            }
            rest = &rest[len..];
        }
    }
    found
}

/// The first lines of the functions that only one side has, or that differ.
fn changed(before: Files, after: Files) -> Vec<String> {
    let (before, after) = (functions(&parts(before)), functions(&parts(after)));
    assert!(before.keys().any(|k| k.contains("d_main")));
    let heads: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    let differ = heads
        .into_iter()
        .filter(|h| before.get(*h) != after.get(*h));
    differ.cloned().collect()
}

/// All valid programs of the golden tests.
fn valid_programs() -> Vec<(String, String)> {
    let entries = std::fs::read_dir(Path::new(ROOT).join("tests/ok")).unwrap();
    let paths = entries.map(|e| e.unwrap().path());
    let mut programs: Vec<_> = paths
        .filter(|p| p.extension().is_some_and(|e| e == "dif"))
        .map(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read_to_string(p).unwrap())
        })
        .collect();
    programs.sort();
    assert!(programs.len() > 40, "{}", programs.len());
    programs
}

/// `src` with `text` behind its `use` lines.
fn with_declaration(src: &str, text: &str) -> String {
    let mut at = 0;
    let mut end = 0;
    for line in src.split_inclusive('\n') {
        end += line.len();
        if line.starts_with("use ") {
            at = end;
        }
    }
    format!("{}{text}{}", &src[..at], &src[at..])
}

/// Only the first part has the numbers of the lines, outside of its functions.
fn assert_only_line_numbers_change(name: &str, before: &str, after: &str) {
    let (before, after) = ([("main.dif", before)], [("main.dif", after)]);
    assert_eq!(changed(&before, &after), [""; 0], "{name}");
    let (before, after) = (parts(&before), parts(&after));
    assert_eq!(before.len(), after.len(), "{name}");
    for (before, after) in before[1..].iter().zip(&after[1..]) {
        let mut lines = before.lines().zip(after.lines());
        assert_eq!(lines.find(|(a, b)| a != b), None, "{name}");
        assert_eq!(before.len(), after.len(), "{name}");
    }
}

#[test]
fn a_comment_line_at_the_top_changes_no_function() {
    let mut moved = 0;
    for (name, src) in valid_programs() {
        let after = format!("// new\n{src}");
        assert_only_line_numbers_change(&name, &src, &after);
        moved += usize::from(parts(&[("", &src)])[0] != parts(&[("", &after)])[0]);
    }
    assert!(moved > 40, "the lines are nowhere in the C of {moved}");
}

/// The library function stands behind the program, so its lines move too.
#[test]
fn a_new_line_changes_no_call_of_the_standard_library() {
    let src = "use std.io\n\nvoid main() {\n\tprint(io.read_lines(\"/none\"))\n}\n";
    let c = code(&[("main.dif", src)]).whole();
    assert!(c.contains("dif_caller = (dif_place)"));
    assert_only_line_numbers_change("read_lines", src, &format!("// new\n{src}"));
}

/// Only `main` counts the tests.
#[test]
fn a_new_test_changes_no_other_test() {
    let rest =
        "test \"b\" {\n\texpect([1][0] == 1)\n}\n\ntest \"c d\" {\n\texpect([2][0] == 2)\n}\n";
    let new = "test \"a\" {\n\texpect(true)\n}\n\n";
    let functions = |src: &str| {
        let start = dif::Start::single("main.dif", src.as_bytes());
        let (code, _) =
            dif::tests_code(&start, &dif::Memory::default()).unwrap_or_else(|c| panic!("{c:#?}"));
        functions(&code.parts(PARTS))
    };
    let (before, after) = (functions(rest), functions(&format!("{new}{rest}")));
    assert!(before.keys().filter(|f| f.contains(" dt_")).count() == 2);
    for (name, text) in before.iter().filter(|(name, _)| !name.contains(" main(")) {
        assert_eq!(Some(text), after.get(name), "{name}");
    }
}

/// The structs use many composed types, which get their numbers in the checker before all others.
#[test]
fn new_unused_declarations_at_the_top_change_no_other_function() {
    let unused = "struct New0 {\n\t?int a\n\t[]str b\n}\n\nstruct New1 {\n\t?New0 a\n\tmap[str][]f64 b\n\t[]?int c\n\t?str d\n\t[]int e\n\t[][]int f\n\tmap[int]str g\n}\n\nT new2[T]([]T xs) {\n\treturn xs[0]\n}\n\n";
    for (name, src) in valid_programs() {
        assert_only_line_numbers_change(&name, &src, &with_declaration(&src, unused));
    }
}

#[test]
fn a_new_line_in_a_function_changes_only_that_function() {
    let src = "struct P {\n\tint x = 4 / 2\n}\n\nint half(int x) {\n\treturn x / 2\n}\n\nint twice(int x) {\n\tP p = P{}\n\treturn x * p.x\n}\n\nT last[T]([]T xs) {\n\treturn xs[xs.len() - 1]\n}\n\nvoid main() {\n\tint(int) f = int(int x) { return x + 1 }\n\tprint(twice(half(f(3))) + last([1, 2]))\n}\n";
    let after = src.replace("\tP p", "\n\tP p");
    let got = changed(&[("main.dif", src)], &[("main.dif", &after)]);
    assert_eq!(got, ["int64_t d_twice(int64_t d_x"]);
}

/// Numbers of temporaries, failure reports and literals start again in every function.
#[test]
fn a_new_statement_does_not_renumber_the_next_function() {
    let first = "int first() {\n\treturn 1\n}\n\n";
    let more = "int first() {\n\tint(int) f = int(int x) { return x }\n\tfor int x in [1] {\n\t\tassert(x == f(x))\n\t}\n\treturn 1\n}\n\n";
    let rest = "void main() {\n\tint k = 2\n\tint(int) f = int(int x) { return x + k }\n\tfor int x in [first()] {\n\t\tassert(x < f(x))\n\t}\n}\n";
    let (before, after) = (format!("{first}{rest}"), format!("{more}{rest}"));
    let got = changed(&[("main.dif", &before)], &[("main.dif", &after)]);
    assert!(got.iter().all(|f| f.contains("d_first")), "{got:?}");
    assert!(got.iter().any(|f| f.contains("dfail")), "{got:?}");
}

/// The runtime sorts through an adapter for the type of the comparison.
#[test]
fn another_sorted_type_changes_no_other_sorting() {
    let rest = "[]int down([]int xs) {\n\t[]int ys = xs\n\tys.sort_by(bool(int a, int b) { return a > b })\n\treturn ys\n}\n\nvoid main() {\n\tprint(down([1, 2]))\n}\n";
    let new = "[]str first([]str xs) {\n\t[]str ys = xs\n\tys.sort_by(bool(str a, str b) { return a > b })\n\treturn ys\n}\n\n";
    let after = format!("{new}{rest}").replace("print(", "print(first([]).len())\n\tprint(");
    let got = changed(&[("main.dif", rest)], &[("main.dif", &after)]);
    assert!(got.iter().any(|f| f.contains("d_first")), "{got:?}");
    assert!(!got.iter().any(|f| f.contains("d_down")), "{got:?}");
}

const SHELF: &str = "pub struct Book {\n\tint pages = 100 / 1\n}\n\npub T pick[T]([]T xs, int i) {\n\treturn xs[i]\n}\n\npub int pages(Book b) {\n\treturn b.pages + 1\n}\n";
const TWO_MODULES: &str = "use shelf\nuse net.http\n\nstruct Pair[A, B] {\n\tA first\n\tB second\n}\n\nvoid main() {\n\tprint(shelf.pages(shelf.Book{}) + shelf.pick([1], 0))\n\tprint(http.status([200, 404]))\n\tprint([http.boxes()][0])\n\tprint(shelf.pick([shelf.Book{}], 0))\n\t[]Pair[int, shelf.Book] pairs = [Pair{first: 1, second: shelf.Book{}}]\n\tprint(pairs)\n}\n";
const HTTP: &str = "struct Book {\n\t?int id\n}\n\npub int status([]int all) {\n\treturn all[0]\n}\n\npub str boxes() {\n\t[]Book all = [Book{id: 1}]\n\treturn \"{all}\"\n}\n";

#[test]
fn a_new_line_in_a_module_changes_no_function_of_the_others() {
    let before = [
        ("main.dif", TWO_MODULES),
        ("shelf.dif", SHELF),
        ("net/http.dif", HTTP),
    ];
    let shelf = SHELF.replace("\treturn b", "\n\treturn b");
    let http = HTTP.replace("\treturn all", "\n\treturn all");
    let main = TWO_MODULES.replace("\tprint([http", "\n\tprint([http");
    for (file, text, function) in [
        (0, &main, "void d_main(void"),
        (1, &shelf, "int64_t d5shelf_pages(d_5shelf_Book d_b"),
        (2, &http, "int64_t d3net4http_status(dif_list * d_all"),
    ] {
        let mut after = before;
        after[file].1 = text;
        assert_eq!(changed(&before, &after), [function]);
    }
}

/// A module that is loaded first moves the numbers of all others.
#[test]
fn a_new_module_changes_no_function_of_the_others() {
    let main = format!("use other\n{TWO_MODULES}");
    let before = [
        ("main.dif", TWO_MODULES),
        ("shelf.dif", SHELF),
        ("net/http.dif", HTTP),
    ];
    let after = [
        ("main.dif", main.as_str()),
        ("shelf.dif", SHELF),
        ("net/http.dif", HTTP),
        ("other.dif", "pub int other() {\n\treturn 1\n}\n"),
    ];
    // `dif_file_of` finds the file of a line for a message
    let known = [
        "int64_t d5other_other(void",
        "static int dif_file_of(int line",
    ];
    assert_eq!(changed(&before, &after), known);
}

/// Prints what the start file `main.dif` of `files` prints, and nothing on stderr.
fn assert_prints(name: &str, files: Files, want: &str) {
    let r = Dir::new(name, files).dif(&["run", "main.dif"]);
    assert_eq!(String::from_utf8_lossy(&r.stderr), "", "{name}");
    assert_eq!(String::from_utf8_lossy(&r.stdout), want, "{name}");
}

#[test]
fn methods_and_variants_that_look_alike_stay_apart_in_c() {
    let src = "struct A {\n\tint x\n}\n\nstruct A_b {\n\tint x\n}\n\nenum E {\n\tV_w(int x)\n}\n\nenum E_V {\n\tw(int x)\n}\n\nint A.b_c() {\n\treturn self.x\n}\n\nint A_b.c() {\n\treturn self.x\n}\n\nvoid main() {\n\tprint(A{x: 1}.b_c() + A_b{x: 2}.c() * 10)\n\tprint([1].map(E.V_w))\n\tprint([2].map(E_V.w))\n}\n";
    let want = "21\n[E.V_w(1)]\n[E_V.w(2)]\n";
    assert_prints("methods", &[("main.dif", src)], want);
}

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str, files: Files) -> Dir {
        let dir = std::env::temp_dir().join(format!("dif-stable-{}-{name}", std::process::id()));
        for (path, text) in files {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Dir(dir)
    }

    fn dif(&self, args: &[&str]) -> std::process::Output {
        let mut dif = dif_command::dif();
        dif.current_dir(&self.0).args(args).output().unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The marker `/*n*/` is no text of the language: it is taken out, and case `n` of the program has
/// to name the place where it stood.
fn without_markers(name: &str, text: &str, places: &mut BTreeMap<usize, String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("/*") {
        let (number, after) = after.split_once("*/").unwrap();
        out.push_str(before);
        let line = out.matches('\n').count() + 1;
        let col = out.rsplit('\n').next().unwrap().chars().count() + 1;
        places.insert(number.parse().unwrap(), format!("{name}:{line}:{col}"));
        rest = after;
    }
    out + rest
}

const MAIN: &str = "use std.os
use std.io
use shelf
use net.http

struct Slot {
	int zero = 0
	int part = 6 /*1*// zero_of(0)
}

int zero_of(int x) {
	return x
}

T at[T]([]T xs, int i) {
	return xs/*2*/[i]
}

int Slot.over(int by) {
	return self.part /*3*// by
}

int apply(int(int) f, int x) {
	return f(x)
}

int literal(int zero) {
	return apply(int(int x) {
		return x /*4*/% zero
	}, 1)
}

void checks(int n) {
	assert(n < 100)
	/*5*/assert(n > 100 && n != 7)
}

void run(int which) {
	[]int xs = [1, 2]
	switch which {
	case 1:
		print(Slot{})
	case 2:
		print(at([\"a\"], xs.len()))
	case 3:
		print(Slot{part: 2}.over(0))
	case 4:
		print(literal(0))
	case 5:
		checks(which)
	case 6:
		print(shelf.pick([1], 9))
	case 7:
		print(shelf.Book{})
	case 8:
		print(http.status(xs, 5))
	case 9:
		print(at([7], xs.len()))
	case 10:
		xs./*10*/insert(9, 1)
		print(xs)
	case 11:
		print((which * 1000)./*11*/abs() + -xs/*12*/[which])
	case 13:
		os./*13*/exit(300)
	default:
		print([/*20*/int(int x) { return x + which }])
		print([http.literal()])
	}
}

void main() {
	run(os.args()[0].parse_int() ?? 0)
}
";
const SHELF_PLACES: &str = "pub struct Book {
	int first = 0
	int pages = 100 /*7*// nothing()
}

int nothing() {
	return 0
}

pub T pick[T]([]T xs, int i) {
	return xs/*6*/[i]
}
";
const HTTP_PLACES: &str = "// a module in a folder

pub int status([]int all, int i) {
	return all/*8*/[i]
}

pub int(int) literal() {
	return /*21*/int(int x) {
		return x
	}
}
";

/// The program in one file and in parts, each with lines above every declaration and without.
#[test]
fn messages_and_function_values_name_their_place() {
    let mut runs = 0;
    for blank_lines in [0, 3] {
        let mut places = BTreeMap::new();
        let mut file = |name: &str, text: &str| {
            let text = "\n".repeat(blank_lines) + text;
            let text = text.replace(
                "\n}\n\n",
                &("\n}\n".to_string() + &"\n".repeat(blank_lines + 1)),
            );
            without_markers(name, &text, &mut places)
        };
        let main = file("main.dif", MAIN);
        let shelf = file("shelf.dif", SHELF_PLACES);
        let http = file("net/http.dif", HTTP_PLACES);
        let files = [
            ("main.dif", main.as_str()),
            ("shelf.dif", &shelf),
            ("net/http.dif", &http),
        ];
        places.insert(9, places[&2].clone()); // another instance of the same text
        places.insert(11, places[&12].clone()); // the index fails before the call
        let dir = Dir::new(&format!("places{blank_lines}"), &files);
        let r = dir.dif(&["build", "main.dif", "-o", "whole"]);
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        let object = in_parts::runtime("gcc", &["-O1"], &dir.0);
        let in_parts = in_parts::build("gcc", &["-O1"], &parts(&files), &object, &dir.0);
        for program in [dir.0.join("whole"), in_parts] {
            for which in [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13] {
                let r = Command::new(&program).arg(which.to_string()).output();
                let err = String::from_utf8(r.unwrap().stderr).unwrap();
                let first = err.lines().next().unwrap_or_default();
                let want = format!("({})", places[&which]);
                assert!(first.ends_with(&want), "case {which}: {err} not {want}");
                runs += 1;
            }
            let r = Command::new(&program).arg("99").output().unwrap();
            let want = format!("[fn@{}]\n[fn@{}]\n", places[&20], places[&21]);
            assert_eq!(String::from_utf8_lossy(&r.stdout), want);
        }
    }
    assert_eq!(runs, 48);
}

/// `offset` too: it is counted from the start of the test in C.
#[test]
fn a_failed_test_names_its_place() {
    let test = "// ä\nint one() {\n\treturn 1\n}\n\ntest \"first\" {\n\texpect(one() == 1)\n\t/*1*/expect(one() == 2)\n}\n\ntest \"none\" {\n\tint x = /*2*/try [1].slice(1, 1).first()\n\texpect(x == 1)\n}\n\ntest \"no panic\" {\n\t/*3*/expect_panic(\"no\", void() {\n\t\tprint(one())\n\t})\n}\n";
    let mut places = BTreeMap::new();
    let src = without_markers("main.dif", test, &mut places);
    let dir = Dir::new("tests", &[("main.dif", &src)]);
    let r = dir.dif(&["test", "main.dif", "--json"]);
    let out = String::from_utf8(r.stdout).unwrap();
    for (needle, place) in [
        ("expect(one() == 2)", &places[&1]),
        ("try [1]", &places[&2]),
        ("expect_panic", &places[&3]),
    ] {
        let place: Vec<&str> = place.split(':').collect();
        let offset = src.find(needle).unwrap();
        let want = format!(
            "\"line\":{},\"column\":{},\"offset\":{offset}",
            place[1], place[2]
        );
        assert!(out.contains(&want), "{want} is not in {out}");
    }
}

fn longest_name(c: &str) -> usize {
    let words = c.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'));
    words.map(str::len).max().unwrap()
}

#[test]
fn deeply_composed_types_have_short_names() {
    let mut ty = "map[str]?Pair[int, str]".to_string();
    for _ in 0..12 {
        ty = format!("map[str]?Pair[{ty}, []{ty}]");
        if ty.len() > 2000 {
            break;
        }
    }
    let src = format!("struct Pair[A, B] {{\n\tA a\n\tB b\n}}\n\nvoid main() {{\n\t{ty} x = {{}}\n\tprint(x)\n}}\n");
    let c = code(&[("main.dif", &src)]).whole();
    assert!(ty.len() > 2000);
    assert!(longest_name(&c) <= 100, "{}", longest_name(&c));
    let ty = "map[str]".repeat(40) + "int";
    let src = format!("void main() {{\n\t{ty} x = {{}}\n\tprint(x)\n}}\n");
    let c = code(&[("main.dif", &src)]).whole();
    assert!(longest_name(&c) <= 100, "{}", longest_name(&c));
}

/// Types of equal names from two modules and a file, and names that look like made ones.
#[test]
fn types_that_look_alike_stay_apart_in_c() {
    let module = |value: &str| {
        format!("pub struct Box {{\n\tint v = {value}\n}}\n\npub ?Box some_box() {{\n\treturn Box{{}}\n}}\n\npub [][]Box all() {{\n\treturn [[Box{{}}]]\n}}\n")
    };
    let main = "use a_b\nuse a.b\nuse std.io\n\nstruct Box {\n\tstr v = \"main\"\n}\n\nstruct io_IoErr {\n\tint v = 1\n}\n\nstruct __OBox {\n\tint v = 2\n}\n\nstruct __Lint {\n\tint v = 3\n}\n\nstruct O3Box {\n\tint v = 4\n}\n\n?Box some_box() {\n\treturn Box{}\n}\n\nvoid main() {\n\tprint(\"{a_b.some_box()} {b.some_box()} {some_box()} {a_b.all()} {b.all()}\")\n\t[]int ints = [5]\n\t?O3Box x = O3Box{}\n\tprint(io_IoErr{})\n\tprint(__OBox{})\n\tprint([__Lint{}])\n\tprint(\"{ints} {x}\")\n\tprint(io.read_file(\"/none\"))\n}\n";
    let files = [
        ("main.dif", main),
        ("a_b.dif", &module("10")),
        ("a/b.dif", &module("20")),
    ];
    let want = "some(Box{v: 10}) some(Box{v: 20}) some(Box{v: \"main\"}) [[Box{v: 10}]] [[Box{v: 20}]]\nio_IoErr{v: 1}\n__OBox{v: 2}\n[__Lint{v: 3}]\n[5] some(O3Box{v: 4})\nerr(IoErr.NotFound(\"/none\"))\n";
    assert_prints("alike", &files, want);
}

/// Behind a `:` a body gives its value without `return`; nothing else is written for it.
#[test]
fn a_value_behind_a_colon_makes_the_c_of_its_return() {
    let program = |list: &str, fails: &str| {
        format!("int call(int(int) f): f(3)\n\nvoid!str run(){fails}\n\nvoid main() {{\n\tint n = 1\n\tprint(call(int q{list}))\n\tprint(run() == err \"no\")\n}}\n")
    };
    let c_of = |src: String| {
        let c = dif::compile("main.dif", src.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}"));
        c.chars()
            .filter(|c| !c.is_ascii_digit())
            .collect::<String>()
    };
    let short = program(": [n, q][0]", ": err \"no\"");
    let long = program(" { return [n, q][0] }", " { return err \"no\" }");
    assert_eq!(c_of(short), c_of(long));
}
