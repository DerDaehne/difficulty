//! `typedef T Name` and `type Name = T` are gone (R2): every use gets the type itself, and the
//! declaration goes away. A fix never changes what a program does.

use std::fs;
use std::path::PathBuf;

mod dif_command;

const DECLARED: &str = "R2.second_name";
const PUBLIC: &str = "R2.second_name_pub";
const USED: &str = "R2.second_name_use";

/// The files of a program, in a folder of its own.
struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        let folder = dif_command::new_cache_folder();
        for (name, text) in files {
            let path = folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        Folder(folder)
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }

    /// Output with the messages, and the exit code.
    fn dif(&self, args: &[&str]) -> (String, i32) {
        let out = (dif_command::dif().args(args))
            .current_dir(&self.0)
            .output()
            .unwrap();
        let text = [out.stdout, out.stderr].concat();
        (String::from_utf8(text).unwrap(), out.status.code().unwrap())
    }

    /// `dif fix .` leaves no message and `main.dif` prints `output`.
    #[track_caller]
    fn is_fixed_and_prints(&self, output: &str) {
        let (said, code) = self.dif(&["fix", "."]);
        assert_eq!(code, 0, "{said}");
        assert!(!said.contains("error["), "{said}");
        assert_eq!(self.dif(&["run", "main.dif"]), (output.to_string(), 0));
    }
}

#[track_caller]
fn fixed(old: &str) -> String {
    let (out, left, _) = dif::fix_source("main.dif", old, false);
    assert_eq!(left, [], "{out}");
    out
}

/// The fix of `old` is `new`, which runs and prints `output`.
#[track_caller]
fn becomes(old: &str, new: &str, output: &str) {
    assert_eq!(fixed(old), new);
    let folder = Folder::new(&[("main.dif", new)]);
    assert_eq!(folder.dif(&["run", "main.dif"]), (output.to_string(), 0));
}

fn ids(src: &str) -> Vec<&'static str> {
    dif::check_source(src).iter().map(|d| d.id).collect()
}

/// Nothing changes: each message has only its hint.
#[track_caller]
fn stays(src: &str) {
    let (out, left, n) = dif::fix_source("main.dif", src, false);
    assert_eq!((out.as_str(), n), (src, 0));
    assert!(left.iter().all(|d| d.hint.is_some()), "{left:#?}");
}

#[test]
fn a_function_type_gets_parentheses_where_it_needs_them() {
    let old = "\
typedef int(int) Op
typedef ?Op Maybe
typedef []Op Ops

struct Box[T] {
	T v
}

Op pick(Ops all, Maybe first): first ?? all[0]

Op(int) maker(): int by: int n: n * by

void main() {
	Op next = int n: n + 1
	Box[Op] one = Box{v: next}
	Box[Maybe] none_yet = Box{v: none}
	map[str]Op named = {\"next\": next}
	map[Op]int counts = {next: 7}
	print(pick([one.v], none_yet.v)(1))
	print(named.len() + counts.len())
	print(maker()(3)(4))
	print([next].map(Op f: f(1)))
}
";
    let new = "\
struct Box[T] {
	T v
}

int(int) pick([](int(int)) all, ?(int(int)) first): first ?? all[0]

int(int)(int) maker(): int by: int n: n * by

void main() {
	int(int) next = int n: n + 1
	Box[int(int)] one = Box{v: next}
	Box[?(int(int))] none_yet = Box{v: none}
	map[str](int(int)) named = {\"next\": next}
	map[(int(int))]int counts = {next: 7}
	print(pick([one.v], none_yet.v)(1))
	print(named.len() + counts.len())
	print(maker()(3)(4))
	print([next].map(int(int) f: f(1)))
}
";
    becomes(old, new, "2\n2\n12\n[2]\n");
}

#[test]
fn a_result_gets_parentheses_where_it_needs_them() {
    let old = "typedef int!str Res\n\nRes odd(): err \"no\"\n\nvoid main() {\n\t[]Res all = [odd(), 1]\n\t?Res first = none\n\tmap[Res]int m = {odd(): 2}\n\tprint(all)\n\tprint(first)\n\tprint(m)\n}\n";
    let new = "int!str odd(): err \"no\"\n\nvoid main() {\n\t[](int!str) all = [odd(), 1]\n\t?(int!str) first = none\n\tmap[(int!str)]int m = {odd(): 2}\n\tprint(all)\n\tprint(first)\n\tprint(m)\n}\n";
    becomes(old, new, "[err(\"no\"), ok(1)]\nnone\n{err(\"no\"): 2}\n");
}

#[test]
fn a_use_in_a_generic_argument_and_in_a_literal_is_replaced() {
    let old = "typedef int Id\ntypedef []Id Ids\n\nstruct Pair[A, B] {\n\tA left\n\tB right\n}\n\nvoid main() {\n\tPair[Id, map[str]Ids] p = Pair{left: 1, right: {\"a\": [2]}}\n\tprint(p)\n\tprint([3].map(Id n: n + p.left))\n}\n";
    let new = "struct Pair[A, B] {\n\tA left\n\tB right\n}\n\nvoid main() {\n\tPair[int, map[str][]int] p = Pair{left: 1, right: {\"a\": [2]}}\n\tprint(p)\n\tprint([3].map(int n: n + p.left))\n}\n";
    becomes(old, new, "Pair{left: 1, right: {\"a\": [2]}}\n[4]\n");
}

#[test]
fn a_use_inside_a_string_is_replaced_and_its_text_stays() {
    let old = "typedef int Id\n\nvoid main() {\n\tprint(\"Id {[1].map(Id n: n + 1)} Id(x) {Id(3)}\")\n}\n";
    let new = "void main() {\n\tprint(\"Id {[1].map(int n: n + 1)} Id(x) {int(3)}\")\n}\n";
    becomes(old, new, "Id [2] Id(x) 3\n");
}

#[test]
fn a_comment_behind_the_declaration_stays() {
    let old = "// all numbers\ntypedef int Id // of a guest\n\ntype Ids = []Id // of a table\n\nvoid main() {\n\tIds all = [1]\n\tprint(all)\n}\n";
    let new = "// all numbers\n// of a guest\n\n// of a table\n\nvoid main() {\n\t[]int all = [1]\n\tprint(all)\n}\n";
    becomes(old, new, "[1]\n");
}

#[test]
fn the_declaration_takes_one_empty_line_with_it() {
    for (old, new) in [
        ("typedef int Id\n\nint f(): 1\n", "int f(): 1\n"),
        (
            "int f(): 1\n\ntypedef int Id\n\nint g(): 2\n",
            "int f(): 1\n\nint g(): 2\n",
        ),
        (
            "int f(): 1\n\ntypedef int Id\nint g(): 2\n",
            "int f(): 1\n\nint g(): 2\n",
        ),
        ("int f(): 1\n\ntypedef int Id", "int f(): 1\n\n"),
    ] {
        assert_eq!(fixed(old), new);
    }
}

/// `main` with a name in front of `{`, `.` or `(`, and after the fix.
#[test]
fn a_plain_name_takes_the_place_of_a_name_before_a_value() {
    let declared = "typedef Point P\ntypedef P Q\ntypedef Color C\ntypedef int Id\n\n";
    let types = "struct Point {\n\tint x\n}\n\nenum Color {\n\tRed\n\tRgb(int r)\n}\n\n";
    let old = "int P.twice(): self.x * 2\n\nvoid main() {\n\tprint(Q{x: 2}.twice())\n\tC c = C.Rgb(3)\n\tswitch c {\n\tcase C.Red: print(0)\n\tcase C.Rgb(r): print(r)\n\t}\n\tint n = 4\n\tprint(Id(n))\n}\n";
    let new = "int Point.twice(): self.x * 2\n\nvoid main() {\n\tprint(Point{x: 2}.twice())\n\tColor c = Color.Rgb(3)\n\tswitch c {\n\tcase Color.Red: print(0)\n\tcase Color.Rgb(r): print(r)\n\t}\n\tint n = 4\n\tprint(int(n))\n}\n";
    let old = format!("{declared}{types}{old}");
    let out = fixed(&old);
    assert_eq!(out, format!("{types}{new}"));
    let folder = Folder::new(&[("main.dif", &out)]);
    let (said, code) = folder.dif(&["run", "main.dif"]);
    assert_eq!((said.as_str(), code), ("4\n3\n4\n", 0));
}

/// Names of other things keep their text: variants, fields and methods have names of their own.
#[test]
fn a_variant_a_field_and_a_method_of_the_same_name_stay() {
    let rest = "struct Point {\n\tint P\n}\n\nenum E {\n\tP(int n)\n\tQ\n}\n\nint Point.Q(): self.P\n\nvoid main() {\n\tPoint p = Point{P: 1}\n\tprint(p.P + p.Q())\n\tE e = E.P(3)\n\tswitch e {\n\tcase E.P(n): print(n)\n\tcase E.Q: print(0)\n\t}\n}\n";
    let old = format!("typedef Point P\ntypedef int(int) Q\n\n{rest}");
    becomes(&old, rest, "2\n3\n");
}

#[test]
fn a_type_that_cannot_stand_there_has_only_a_hint() {
    for (declared, used, hint) in [
        ("typedef ?int Oi", "?Oi a", "?int cannot stand here; declare a struct with a field of this type, or change the type"),
        ("typedef int!str Res", "[]int!Res a", "int!str cannot stand here; declare a struct with a field of this type, or change the type"),
        ("typedef []B A\ntypedef A B", "A a", "write the type itself"),
        ("typedef int A\ntypedef str A", "A a", "write the type itself"),
        ("typedef int P\n\nstruct P {\n\tint x\n}", "P a", "write the type itself"),
    ] {
        let src = format!("{declared}\n\nvoid f({used}) {{\n\tprint(1)\n}}\n");
        let found = dif::check_source(&src);
        let of_use = found.iter().rfind(|d| d.id == USED).unwrap();
        assert_eq!(of_use.hint.as_deref(), Some(hint), "{src}");
        stays(&src);
    }
}

/// `int(int)(int a) { … }` is no literal, and without the type the value inside may mean another one.
#[test]
fn a_literal_that_returns_a_function_has_only_a_hint() {
    for (head, hint) in [
        (
            "Op(int a) {",
            "a function literal names no return type: write int a { … }",
        ),
        (
            "Op() {",
            "a function literal names no return type: write () { … }",
        ),
    ] {
        let src = format!("typedef int(int) Op\n\nvoid main() {{\n\tprint([1].map({head} return int b {{ return b }} }}).len())\n}}\n");
        let found = dif::check_source(&src);
        assert_eq!(found[1].hint.as_deref(), Some(hint));
        stays(&src);
    }
    let listed = "typedef []int L\n\nvoid main() {\n\tprint([1].map(L(int a) { return [a] }))\n}\n";
    becomes(
        listed,
        "void main() {\n\tprint([1].map(int a { return [a] }))\n}\n",
        "[[1]]\n",
    );
}

/// In `first[T]` a `T` is its parameter, never the second name.
#[test]
fn a_type_parameter_of_the_same_name_keeps_the_program_as_it_is() {
    let src = "typedef int T\n\nT first[T](T a, T b): a\n\nvoid main() {\n\tprint(first(\"a\", \"b\"))\n}\n";
    assert_eq!(ids(src), [DECLARED, USED, USED, USED]);
    stays(src);
}

#[test]
fn the_declaration_stays_while_a_use_is_left() {
    let src = "typedef ?int Oi\n\nvoid main() {\n\tOi a = 1\n\t[]?Oi b = []\n\tprint(a)\n\tprint(b.len())\n}\n";
    let (out, left, _) = dif::fix_source("main.dif", src, false);
    assert_eq!(out, src.replace("\tOi a", "\t?int a"));
    let left: Vec<_> = left.iter().map(|d| d.id).collect();
    assert_eq!(left, [DECLARED, USED]);
}

#[test]
fn typedef_and_type_are_names_like_any_other() {
    let src = "struct S {\n\tint typedef\n}\n\nint twice(int typedef): typedef * 2\n\nint S.type(): self.typedef\n\nvoid main() {\n\tint typedef = 1\n\tint type = 2\n\tS s = S{typedef: 3}\n\tint() f = (): typedef + type\n\tprint(\"{typedef} {type} {twice(typedef)} {s.type()} {f()}\")\n}\n";
    let folder = Folder::new(&[("main.dif", src)]);
    assert_eq!(folder.dif(&["run", "main.dif"]), ("1 2 2 3 3\n".into(), 0));
}

const GEO: &str = "\
pub typedef Point Spot
pub typedef int(Point) Measure // of a point
pub typedef map[str]Measure Measures
typedef int Id

pub struct Point {
	Id x
}

pub Measures all(): {\"x\": Spot p: p.x}
";

const GEO_FIXED: &str = "\
// of a point

pub struct Point {
	int x
}

pub map[str](int(Point)) all(): {\"x\": Point p: p.x}
";

const MAIN: &str = "\
use geo

typedef geo.Spot Here

int ask(?geo.Measure m, Here at): (m ?? (geo.Spot p: 0))(at)

void main() {
	geo.Measures ms = geo.all()
	print(ask(ms[\"x\"], geo.Spot{x: 7}))
}
";

const MAIN_FIXED: &str = "\
use geo

int ask(?(int(geo.Point)) m, geo.Point at): (m ?? (geo.Point p: 0))(at)

void main() {
	map[str](int(geo.Point)) ms = geo.all()
	print(ask(ms[\"x\"], geo.Point{x: 7}))
}
";

#[test]
fn a_run_over_a_folder_replaces_the_uses_in_every_file() {
    let folder = Folder::new(&[("geo.dif", GEO), ("main.dif", MAIN)]);
    folder.is_fixed_and_prints("7\n");
    assert_eq!(folder.read("main.dif"), MAIN_FIXED);
    assert_eq!(folder.read("geo.dif"), GEO_FIXED);
}

#[test]
fn a_run_over_one_file_keeps_its_public_names() {
    let folder = Folder::new(&[("geo.dif", GEO), ("main.dif", MAIN)]);
    let (said, code) = folder.dif(&["fix", "geo.dif"]);
    assert_eq!(code, 1, "{said}");
    assert_eq!(
        said.matches("dif fix with the folder does it").count(),
        3,
        "{said}"
    );
    let kept = folder.read("geo.dif");
    for name in ["Spot", "Measure", "Measures"] {
        assert!(kept.contains(&format!(" {name}")), "{kept}");
    }
    assert!(!kept.contains("Id"), "{kept}");
    // the other file still finds them
    folder.is_fixed_and_prints("7\n");
}

/// What a broken file uses is not known, so the public names stay until it can be read.
#[test]
fn a_file_with_a_syntax_error_keeps_the_public_names_it_may_use() {
    let public = "pub typedef int(int) Op\n\npub int one(): 1\n";
    for broken in [
        "\tgeo.Op f = (int n: n\n",
        "\tgeo.Op f = int n: n @ 1\n",
        "\tgeo.Op f = int n: n\n\tint x\n",
    ] {
        let user = format!("use geo\n\nvoid helper() {{\n{broken}\tprint(f(1))\n}}\n");
        let main = "use geo\n\nvoid main() {\n\tprint(geo.one())\n}\n";
        let folder = Folder::new(&[("geo.dif", public), ("main.dif", main), ("user.dif", &user)]);
        let (said, code) = folder.dif(&["fix", "."]);
        assert_eq!(code, 1, "{said}");
        assert_eq!(folder.read("geo.dif"), public, "{broken}");
    }
}

#[test]
fn a_function_with_the_head_of_another_language_keeps_the_public_names_too() {
    let public = "pub typedef int Id\n\npub int one(): 1\n";
    let user = "use geo\n\nfn helper(n: geo.Id) -> geo.Id {\n\treturn n\n}\n";
    let folder = Folder::new(&[("geo.dif", public), ("user.dif", user)]);
    assert_eq!(folder.dif(&["fix", "."]).1, 1);
    assert_eq!(folder.read("geo.dif"), public);
}

/// The type of the name cannot be written in the other file: it is not public there, or its
/// module is not in use.
#[test]
fn a_type_the_other_file_cannot_name_has_only_a_hint() {
    let far = "pub struct Far {\n\tint a = 1\n}\n";
    let hidden = "struct Hidden {\n\tint a = 1\n}\n\npub typedef []Hidden Name\n";
    let third = "use far\n\npub typedef []far.Far Name\n";
    let main = "use geo\n\nvoid main() {\n\tgeo.Name n = []\n\tprint(n.len())\n}\n";
    for geo in [hidden, third] {
        let files = [("far.dif", far), ("geo.dif", geo), ("main.dif", main)];
        let folder = Folder::new(&files);
        let (said, code) = folder.dif(&["fix", "."]);
        assert_eq!(code, 1, "{said}");
        for (name, text) in files {
            assert_eq!(folder.read(name), text, "{said}");
        }
    }
    let uses_both = main.replace("use geo\n", "use far as f\nuse geo\n");
    let folder = Folder::new(&[
        ("far.dif", far),
        ("geo.dif", third),
        ("main.dif", &uses_both),
    ]);
    folder.is_fixed_and_prints("0\n");
    assert!(folder.read("main.dif").contains("\t[]f.Far n = []\n"));
}

#[test]
fn the_messages_name_the_type_and_the_way_out() {
    let src = "pub typedef int(int) Step\ntype Id = int\n\nvoid f([]Step a, Id b) {\n\tprint(a.len() + b)\n}\n";
    let found: Vec<_> = (dif::check_source(src).into_iter())
        .map(|d| (d.id, d.pos.line, d.pos.col, d.msg, d.hint.unwrap()))
        .collect();
    let no_typedef = "`typedef` does not exist: a type has no second name".to_string();
    let no_type = "`type Id = …` does not exist: a type has no second name".to_string();
    let public = "write int(int) instead of `Step`, in other files too, and remove this line; dif fix with the folder does it";
    assert_eq!(
        found,
        [
            (PUBLIC, 1, 1, no_typedef, public.to_string()),
            (
                DECLARED,
                2,
                1,
                no_type,
                "write int instead of `Id` and remove this line".into()
            ),
            (
                USED,
                4,
                10,
                "`Step` is only a second name for `int(int)`".into(),
                "write (int(int))".into()
            ),
            (
                USED,
                4,
                18,
                "`Id` is only a second name for `int`".into(),
                "write int".into()
            ),
        ]
    );
}
