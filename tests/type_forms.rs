//! Types, pointers and prototypes written the way of C, C++, Java or Go: each gives exactly one
//! diagnostic, and a fix keeps every part of the type the author wrote, or there is no fix.

use dif::diag::{Diag, Pos};
use std::path::PathBuf;
use std::process::Command;

/// Messages without the code they name in front.
const LIST: &str = "` is not how a list is written: `[]` goes in front of the element type";
const MAP: &str = "` is not how a map is written: a map type starts with `map`";
const ARRAY: &str = "` is an array of fixed size, which does not exist";
const POINTER: &str = ", and pointers do not exist";
const PROTOTYPE: &str = "` is declared twice, and here it has no body";
const PROTOTYPE_HINT: &str = "remove this line: functions may be used before they are declared";

/// The position of byte `offset`; the sources are ASCII.
fn pos(src: &str, offset: usize) -> Pos {
    let before = &src[..offset];
    Pos {
        line: before.matches('\n').count() as u32 + 1,
        col: (offset - before.rfind('\n').map_or(0, |i| i + 1)) as u32 + 1,
        offset: offset as u32,
    }
}

fn diag(src: &str, id: &'static str, at: usize, msg: &str, hint: &str) -> Diag {
    let mut d = Diag::new(id, pos(src, at), msg).hint(hint);
    d.file = "main.dif".into();
    d
}

/// `want` with the code that the only message of `got` names, when the rest of it is the same.
fn named(got: &[Diag], mut want: Diag) -> Diag {
    let same = |d: &&Diag| d.msg.starts_with('`') && d.msg.ends_with(&want.msg);
    if let Some(d) = got.first().filter(same) {
        want.msg = d.msg.clone();
    }
    want
}

/// Exactly `want`, and `dif fix` turns the program into `after`, which is then free of errors.
/// Without a fix (`after` is `src`) the file is left alone.
fn check(src: &str, want: Diag, after: &str) {
    let has_fix = want.fix.is_some();
    let got = dif::check_source(src);
    let want = named(&got, want);
    assert_eq!(got, std::slice::from_ref(&want), "{src}");
    let (out, rest, _) = dif::fix_source("main.dif", src, false);
    assert_eq!(out, after, "{src}");
    if has_fix {
        assert_eq!(rest, [], "{out}");
    } else {
        assert_eq!(rest, [want], "{out}");
    }
}

/// Every place a type can stand; `$T` is the type, `$V` a value of it.
const PLACES: &[(&str, &str)] = &[
    ("local", "void main() {\n\t$T a = $V\n\tprint(a)\n}\n"),
    (
        "field",
        "struct S {\n\t$T a = $V\n}\n\nvoid main() {\n\tprint(S{}.a)\n}\n",
    ),
    (
        "parameter",
        "void show($T a) {\n\tprint(a)\n}\n\nvoid main() {\n\tshow($V)\n}\n",
    ),
    (
        "return",
        "$T make() {\n\treturn $V\n}\n\nvoid main() {\n\tprint(make())\n}\n",
    ),
    (
        "method",
        "struct S {}\n\n$T S.make() {\n\treturn $V\n}\n\nvoid main() {\n\tprint(S{}.make())\n}\n",
    ),
    ("element", "void main() {\n\t[]$T a = [$V]\n\tprint(a)\n}\n"),
    (
        "map value",
        "void main() {\n\tmap[str]$T a = {\"k\": $V}\n\tprint(a)\n}\n",
    ),
    (
        "constant",
        "const $T A = $V\n\nvoid main() {\n\tprint(A)\n}\n",
    ),
    (
        "typedef",
        "typedef $T Name\n\nvoid main() {\n\tName a = $V\n\tprint(a)\n}\n",
    ),
    (
        "variant",
        "enum E {\n\tV($T a)\n}\n\nvoid main() {\n\tprint(E.V($V))\n}\n",
    ),
    (
        "loop variable",
        "void main() {\n\tfor $T a in [$V] {\n\t\tprint(a)\n\t}\n}\n",
    ),
    (
        "type argument",
        "struct B[T] {\n\tT a\n}\n\nvoid main() {\n\tB[$T] b = B{a: $V}\n\tprint(b.a)\n}\n",
    ),
];

/// (written, what it is in difficulty, a value)
const LIST_FORMS: &[(&str, &str, &str)] = &[
    ("[bool]", "[]bool", "[true]"),
    ("[int]", "[]int", "[1]"),
    ("[Seat]", "[]Seat", "[Seat{}]"),
    ("str[]", "[]str", "[\"x\"]"),
    ("int[]", "[]int", "[1]"),
    ("Seat[]", "[]Seat", "[Seat{}]"),
    ("bool[][]", "[][]bool", "[[true]]"),
    ("[[bool]]", "[][]bool", "[[true]]"),
    ("[bool[]]", "[][]bool", "[[true]]"),
    ("[[]int]", "[][]int", "[[1]]"),
    ("[?int]", "[]?int", "[1, none]"),
    ("[map[str]int]", "[]map[str]int", "[{\"a\": 1}]"),
];

const SEAT: &str = "\nstruct Seat {\n\tint n = 0\n}\n";

#[test]
fn every_list_form_at_every_place_is_one_message_whose_fix_keeps_the_type() {
    for (written, list, value) in LIST_FORMS {
        for (place, template) in PLACES {
            // a struct literal is no compile time value
            if *place == "constant" && value.contains("Seat{") {
                continue;
            }
            // the list after `in` takes no element type from the loop variable
            if *place == "loop variable" && *written == "[?int]" {
                continue;
            }
            // behind a map value a `[]` suffix reads two ways (its own test)
            if *place == "map value" && written.ends_with("[]") {
                continue;
            }
            // a type argument list is where `[T]` already means the argument itself
            if *place == "type argument" && written.ends_with("[]") {
                continue;
            }
            let src = template.replace("$T", written).replace("$V", value) + SEAT;
            let at = src.find(written).unwrap_or_else(|| panic!("{place}"));
            let open = at + written.find('[').unwrap();
            // the message is about the whole type, wrapper included
            let (before, behind) = match *place {
                "element" => ("[]", ""),
                "map value" => ("map[str]", ""),
                "type argument" => ("B[", "]"),
                _ => ("", ""),
            };
            let (from, end) = (at - before.len(), at + written.len() + behind.len());
            let hint = format!("{before}{list}{behind}");
            let mut after = src.clone();
            after.replace_range(from..end, &hint);
            let want = diag(&src, "R5.list_form", open, LIST, &hint).fix(
                from as u32,
                end as u32,
                hint.as_str(),
            );
            check(&src, want, &after);
        }
    }
}

#[test]
fn an_optional_or_result_list_keeps_its_mark() {
    // (written, position of the first `[` in it, the whole type)
    for (written, open, whole) in [
        ("?[int]", 1, "?[]int"),
        ("[int]!E", 0, "[]int!E"),
        ("int[]!E", 3, "[]int!E"),
        ("?[str]!E", 1, "?[]str!E"),
        ("[int][]", 0, "[][]int"),
        ("[?str][]", 0, "[][]?str"),
        ("[]int[]", 5, "[][]int"),
        ("[[int!E]]", 0, "[][](int!E)"),
        ("[?int[]]", 5, ""),
    ] {
        let src = format!(
            "enum E {{\n\tBad\n}}\n\n{written} make() {{\n\treturn []\n}}\n\nvoid main() {{\n\t_ = make()\n}}\n"
        );
        if whole.is_empty() {
            let (out, _, n) = dif::fix_source("main.dif", &src, false);
            assert_eq!((out, n), (src, 0));
            continue;
        }
        let at = src.find(written).unwrap();
        let want = diag(&src, "R5.list_form", at + open, LIST, whole).fix(
            at as u32,
            (at + written.len()) as u32,
            whole,
        );
        check(&src, want, &src.replace(written, whole));
    }
}

/// `?int[]` is an optional list or a list of optionals, `map[str]int[]` a list of maps or a map
/// of lists: both are named and neither is chosen.
#[test]
fn an_ambiguous_suffix_has_no_fix() {
    for (written, hint) in [
        ("?int[]", "?[]int or []?int"),
        ("map[str]int[]", "map[str][]int or []map[str]int"),
        ("?[]int[]", "?[][]int or []?[]int"),
        ("?[3]int[]", ""),
        ("[]?[]int[]", "[]?[][]int or [][]?[]int"),
        ("[?[]int[]]", ""),
        ("[map[str]int[]]", ""),
    ] {
        let src = format!("void main() {{\n\t{written} a = none\n\tprint(a)\n}}\n");
        let (out, diags, n) = dif::fix_source("main.dif", &src, false);
        assert_eq!((out.as_str(), n), (src.as_str(), 0), "{diags:?}");
        if hint.is_empty() {
            continue;
        }
        let at = src.rfind("[]").unwrap();
        check(&src, diag(&src, "R5.list_form", at, LIST, hint), &src);
    }
}

#[test]
fn a_function_or_result_type_keeps_its_parentheses_as_an_element() {
    for (written, fixed) in [
        ("void f([void(int)] g)", "void f([](void(int)) g)"),
        ("void f([[int](int)] g)", "void f([]([]int(int)) g)"),
        ("void f([int!E] g)", "void f([](int!E) g)"),
        ("void f(int(int) g[])", "void f([](int(int)) g)"),
    ] {
        let src = format!("{written} {{\n}}\n");
        let (out, _, _) = dif::fix_source("main.dif", &src, false);
        assert_eq!(out, format!("{fixed} {{\n}}\n"), "{src}");
    }
}

#[test]
fn a_list_form_in_the_return_type_of_a_literal_is_one_message() {
    let src = "void main() {\n\tprint([1].map([int(int)](int i) {\n\t\treturn []\n\t}).len())\n}\n";
    let want = diag(
        src,
        "R5.list_form",
        src.find("[int").unwrap(),
        "`[int][]` is not how a list is written: `[]` goes in front of the element type",
        "[](int(int))",
    );
    let got = dif::check_source(src);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(
        (got[0].id, got[0].pos, &got[0].hint),
        (want.id, want.pos, &want.hint)
    );
}

#[test]
fn a_parenthesis_that_reads_as_no_parameter_list_is_no_part_of_a_function_type() {
    let src = "void f(int(int)(int i)) {\n}\n\nvoid main() {\n}\n";
    let got: Vec<_> = dif::check_source(src)
        .into_iter()
        .map(|d| (d.pos.col, d.msg))
        .collect();
    assert_eq!(got, [(16, "expected a name, found `(`".to_string())]);
}

/// A second `?` or `!E` is an error of its own: no fix drops it.
#[test]
fn a_doubled_mark_inside_a_type_leaves_no_fix() {
    for written in ["[??int] a", "[int!A!B] a", "?[??str] a", "??int a[]"] {
        let src = format!("void f({written}) {{\n}}\n");
        let (out, diags, n) = dif::fix_source("main.dif", &src, false);
        assert_eq!((out.as_str(), n), (src.as_str(), 0), "{diags:?}");
    }
}

#[test]
fn a_comment_inside_a_type_leaves_no_fix() {
    for src in [
        "void f([ // rows\n\t\t3]int a) {\n}\n",
        "void f([3 // rows\n\t\t]int a) {\n}\n",
        "void f(int xs[ // rows\n\t\t]) {\n}\n",
    ] {
        let (out, diags, n) = dif::fix_source("main.dif", src, false);
        assert_eq!((out.as_str(), n), (src, 0), "{diags:?}");
    }
    let src =
        "void show([ // seats\n\t\tbool] a) {\n\tprint(a)\n}\n\nvoid main() {\n\tshow([true])\n}\n";
    let want = diag(src, "R5.list_form", src.find('[').unwrap(), LIST, "[]bool");
    check(src, want, src);
}

#[test]
fn map_forms_name_the_map_type_and_have_no_fix() {
    for (written, hint) in [
        ("[str]int", "map[str]int"),
        ("[int]str", "map[int]str"),
        ("[Seat]int", "map[Seat]int"),
        ("[str]?int", "map[str]?int"),
        ("[str][]int", "map[str][]int"),
        ("[str][int]", "map[str][]int"),
    ] {
        for (place, template) in PLACES {
            if *place == "type argument" {
                continue;
            }
            let src = template.replace("$T", written).replace("$V", "{}") + SEAT;
            let at = src.find(written).unwrap_or_else(|| panic!("{place}"));
            let wrapper = match *place {
                "element" => "[]",
                "map value" => "map[str]",
                _ => "",
            };
            let hint = format!("{wrapper}{hint}");
            check(&src, diag(&src, "R5.map_form", at, MAP, &hint), &src);
        }
    }
}

/// `[K]V` with a key the file does not declare reads like `[N]T`: no fix drops it.
#[test]
fn a_bracket_name_that_is_neither_type_nor_const_is_never_dropped() {
    for (head, name) in [("", "string"), ("int n = 3\n\t", "n")] {
        let src = format!("void main() {{\n\t{head}[{name}]int a = {{}}\n\tprint(a)\n}}\n");
        let hint = format!("use a list: []int, or a map: map[{name}]int");
        let at = src.find('[').unwrap();
        check(&src, diag(&src, "R5.array_type", at, ARRAY, &hint), &src);
    }
    // a length without an element type is no array
    for src in ["void f([3] xs) {\n}\n", "struct S {\n\t[3] xs\n}\n"] {
        let (out, diags, n) = dif::fix_source("main.dif", src, false);
        assert_eq!((out.as_str(), n), (src, 0), "{diags:?}");
        assert_eq!(diags[0].id, "R5.array_type", "{src}");
    }
}

/// One `R5.array_type` at the first length; `dif fix` writes `after`, and nothing without a fix.
fn array(src: &str, length: &str, list: &str, fixed: bool) {
    let at = src.find(length).unwrap_or_else(|| panic!("{src}"));
    let mut want = diag(
        src,
        "R5.array_type",
        at,
        ARRAY,
        &format!("use a list: {list}"),
    );
    let mut after = src.to_string();
    if fixed {
        want = want.fix(at as u32, (at + length.len()) as u32, "[]");
        after = src.replacen(length, "[]", 1);
    }
    check(src, want, &after);
}

fn local(declaration: &str) -> String {
    format!("void main() {{\n\t{declaration}\n\tprint(a)\n}}\n")
}

#[test]
fn an_array_is_fixed_when_the_literal_has_as_many_elements_as_the_length() {
    for (declaration, length, list) in [
        ("[3]int a = [1, 2, 3]", "[3]", "[]int"),
        ("[2]int a = [\n\t\t1,\n\t\t2,\n\t]", "[2]", "[]int"),
        ("[0]int a = []", "[0]", "[]int"),
        ("?[2]int a = [1, 2]", "[2]", "[]int"),
        ("[2][]int a = [[1, 2], []]", "[2]", "[][]int"),
        ("[2](int!str) a = [1, 2]", "[2]", "[](int!str)"),
        (
            "[2]map[str]int a = [{\"a\": 1, \"b\": 2}, {}]",
            "[2]",
            "[]map[str]int",
        ),
    ] {
        array(&local(declaration), length, list, true);
    }
    let constant = "const [2]int A = [1, 2]\n\nvoid main() {\n\tprint(A)\n}\n";
    array(constant, "[2]", "[]int", true);
}

#[test]
fn an_array_is_not_fixed_when_the_literal_counts_differently_or_is_missing() {
    for value in [
        "[1, 2]",
        "[1, 2, 3, 4]",
        "[]",
        "repeat(0, 3)",
        "[1, 2] + [3]",
        "other",
    ] {
        let src = local(&format!("[3]int a = {value}"));
        let at = src.find("[3]").unwrap();
        let want = diag(&src, "R5.array_type", at, ARRAY, "use a list: []int");
        let got = dif::check_source(&src);
        assert_eq!(got[..1], [named(&got, want)], "{src}");
        let (out, _, n) = dif::fix_source("main.dif", &src, false);
        assert_eq!((out, n), (src, 0));
    }
    let src = "void main() {\n\t[3]int a\n}\n";
    let (out, diags, n) = dif::fix_source("main.dif", src, false);
    assert_eq!((out.as_str(), n), (src, 0), "{diags:?}");
    let constant = local("[N]int a = [1, 2, 3]") + "\nconst int N = 3\n";
    array(&constant, "[N]", "[]int", false);
}

#[test]
fn an_array_outside_a_variable_or_constant_is_not_fixed() {
    for (place, template) in PLACES {
        if matches!(*place, "local" | "constant" | "element" | "map value") {
            continue;
        }
        let value = if *place == "type argument" {
            "[1]"
        } else {
            "[7]"
        };
        let src = template.replace("$T", "[1]int").replace("$V", value);
        array(&src, "[1]", "[]int", false);
    }
    // the value of a function type is no list
    let src = local("[2]int(int) a = [1, 2]");
    let (out, diags, n) = dif::fix_source("main.dif", &src, false);
    assert_eq!((out.as_str(), n), (src.as_str(), 0), "{diags:?}");
}

#[test]
fn an_array_with_an_inner_or_second_length_is_not_fixed() {
    for (declaration, length, list) in [
        ("[2][3]int a = [[1, 2, 3], [4, 5, 6]]", "[3]", "[]int"),
        ("[][3]int a = [[1, 2, 3]]", "[3]", "[]int"),
        ("[][1]int a = [[1, 2]]", "[1]", "[]int"),
        ("map[str][1]int a = {\"k\": [1]}", "[1]", "[]int"),
    ] {
        array(&local(declaration), length, list, false);
    }
    // a suffix behind the elements is a second length, also next to an outer one that counts
    for declaration in ["[2]int[2] a = [1, 2]", "[3][int] a = [[1], [2]]"] {
        let src = local(declaration);
        let (out, diags, n) = dif::fix_source("main.dif", &src, false);
        assert_eq!((out.as_str(), n), (src.as_str(), 0), "{diags:?}");
        assert_eq!(diags.len(), 1, "{diags:?}");
    }
    let src = local("[2][int] a = [[1], [2]]");
    let (out, rest, _) = dif::fix_source("main.dif", &src, false);
    assert_eq!((out, rest), (src.replace("[2][int]", "[][]int"), vec![]));
}

#[test]
fn a_const_in_brackets_before_a_parenthesis_is_a_length() {
    for declaration in ["[N](int!str) a = []", "[][N](int!str) a = []"] {
        let src = local(declaration) + "\nconst int N = 0\n";
        array(&src, "[N]", "[](int!str)", false);
    }
    // a type or an unknown name in brackets stays the list of another language
    for declaration in ["[int](int!str) a = []", "[x](int!str) a = []"] {
        let src = local(declaration) + "\nconst int N = 0\n";
        assert_eq!(dif::check_source(&src)[0].id, "R5.list_form", "{src}");
    }
    // so does a `const` with no `(` behind it
    let src = "void f([N] xs) {\n}\n\nconst int N = 0\n";
    assert_eq!(dif::check_source(src)[0].id, "R5.list_form");
}

#[test]
fn a_const_length_before_a_parenthesis_is_no_type_parameter_at_any_place() {
    for (_, template) in PLACES {
        let src =
            template.replace("$T", "[N](int!str)").replace("$V", "[]") + "\nconst int N = 0\n";
        array(&src, "[N]", "[](int!str)", false);
    }
    // such a header must not turn `N` into a type for the rest of the file
    let src = "[N](int!str) f() {\n\treturn []\n}\n\nvoid main() {\n\t[N]int b = []\n\tprint(\"{f()} {b}\")\n}\n\nconst int N = 0\n";
    let ids: Vec<_> = dif::check_source(src).iter().map(|d| d.id).collect();
    assert_eq!(ids, ["R5.array_type", "R5.array_type"]);
}

#[test]
fn a_field_behind_a_constant_is_not_fixed() {
    let src = "const int K = 1\n\nstruct R {\n\t[2]int c = [1, 2]\n}\n\nvoid main() {\n\tprint(R{c: [K]})\n}\n";
    array(src, "[2]", "[]int", false);
}

#[test]
fn a_fix_never_glues_the_type_to_the_next_word() {
    for (written, after) in [
        ("int []P.f", "[]int P.f"),
        ("int[]P.f", "[]int P.f"),
        ("[int]P.f", "[]int P.f"),
    ] {
        let src = format!("struct P {{\n\tint x\n}}\n\n{written}() {{\n\treturn [self.x]\n}}\n\nvoid main() {{\n\tprint(P{{x: 1}}.f())\n}}\n");
        let (out, rest, _) = dif::fix_source("main.dif", &src, false);
        assert_eq!((out, rest), (src.replace(written, after), vec![]));
    }
    let src = "void f(int xs[]y) {\n}\n";
    let fix = dif::check_source(src)[0].fix.clone().unwrap();
    assert_eq!(fix.text, "[]int xs ");
    let src = local("int[]a = [1]");
    let (out, rest, _) = dif::fix_source("main.dif", &src, false);
    assert_eq!((out, rest), (local("[]int a = [1]"), vec![]));
}

#[test]
fn a_java_length_is_fixed_only_when_the_elements_count_it() {
    for (place, head) in [("local", "void main() {\n\t"), ("constant", "const ")] {
        let tail = match place {
            "local" => "\n\tprint(a)\n}\n",
            _ => "\n\nvoid main() {\n\tprint(a)\n}\n",
        };
        for (value, fixed) in [
            ("[1, 2, 3]", true),
            ("[1, f(2, 3), 4,]", true),
            ("[[1, 2], [3], []]", true),
            ("[1, 2]", false),
            ("[1, 2, 3, 4]", false),
            ("[]", false),
            ("[1, 2, 3] + [4]", false),
            ("other", false),
        ] {
            let src = format!("{head}int[3] a = {value}{tail}");
            let at = src.find("int[3]").unwrap();
            let mut want = diag(&src, "R5.list_form", at + 3, LIST, "[]int");
            if fixed {
                want = want.fix(at as u32, at as u32 + 6, "[]int");
            }
            let got = dif::check_source(&src);
            assert_eq!(got[..1], [named(&got, want)], "{src}");
        }
    }
    // no initialiser counts a length, and two lengths are never compared
    for src in [
        "void show(int[3] a) {\n\tprint(a)\n}\n",
        "int[3] make() {\n\treturn [1, 2, 3]\n}\n",
        "struct S {\n\tint[3] a\n}\n",
        "void main() {\n\tint[1][1] a = [1]\n\tprint(a)\n}\n",
        "void main() {\n\t[int[3]] a = [[1, 2, 3]]\n\tprint(a)\n}\n",
        "void main() {\n\tint[N] a = [1, 2, 3]\n\tprint(a)\n}\n\nconst int N = 3\n",
    ] {
        let (out, diags, n) = dif::fix_source("main.dif", src, false);
        assert_eq!((out.as_str(), n), (src, 0), "{diags:?}");
        assert_eq!(diags[0].id, "R5.list_form", "{src}");
    }
}

#[test]
fn c_array_parameters_become_lists() {
    for (written, list) in [
        ("int xs[]", "[]int xs"),
        ("int xs[10]", "[]int xs"),
        ("str xs[][]", "[][]str xs"),
    ] {
        let src = format!("void show(mut {written}) {{\n\txs = []\n\tprint(xs)\n}}\n\nvoid main() {{\n\t[]int a = []\n\tshow(mut a)\n\tprint(a)\n}}\n");
        let src = if written.starts_with("str") {
            src.replace("[]int a", "[][]str a")
        } else {
            src
        };
        let at = src.find(written).unwrap();
        let open = at + written.find('[').unwrap();
        let want = diag(&src, "R5.list_form", open, LIST, list).fix(
            at as u32,
            (at + written.len()) as u32,
            list,
        );
        check(&src, want, &src.replace(written, list));
    }
    // the second length is part of the C type
    let src = "void show(int xs[3][4]) {\n\tprint(xs)\n}\n";
    let want = diag(
        src,
        "R5.list_form",
        src.find('[').unwrap(),
        LIST,
        "[][]int xs",
    );
    check(src, want, src);
}

/// Exactly one diagnostic at the first `mark`, and no fix.
fn pointer(src: &str, mark: &str, hint: &str) {
    let want = diag(src, "R17.pointer", src.find(mark).unwrap(), POINTER, hint);
    check(src, want, src);
}

const BY_REFERENCE: &str = " if the function changes the caller's variable (called with mut)";

#[test]
fn pointer_declarations_say_what_to_write_at_their_place() {
    let param = |t: &str, n: &str| format!("{t} {n}, or mut {t} {n}{BY_REFERENCE}");
    pointer("void f(int *p) {\n}\n", "*", &param("int", "p"));
    pointer("void f(mut int* pos) {\n}\n", "*", &param("int", "pos"));
    pointer(
        "void f(int a, int *p, int *q) {\n}\n",
        "*",
        &param("int", "p"),
    );
    pointer("void f([]int *p) {\n}\n", "*", &param("[]int", "p"));
    pointer("void f(?int *p) {\n}\n", "*", &param("?int", "p"));
    let own = "a variable holds its own value: int p";
    pointer("void main() {\n\tint *p\n}\n", "*", &format!("{own} = …"));
    pointer(
        "void main() {\n\tint n = 1\n\tint *p = &n\n\tprint(n)\n}\n",
        "*",
        &format!("{own} = n"),
    );
    pointer(
        "void main() {\n\tint *p = other()\n}\n",
        "*",
        &format!("{own} = other()"),
    );
    pointer("int *p = 0\n", "*", &format!("{own} = 0"));
    for (value, hint) in [
        ("&xs[0]", "int p = xs[0]"),
        ("&s.x", "int p = s.x"),
        ("&f(1, {\"a\": 2})", "int p = f(1, {\"a\": 2})"),
        ("NULL", "?int p = none"),
    ] {
        let src = format!("void main() {{\n\tint *p = {value}\n}}\n");
        pointer(
            &src,
            "*",
            &format!("a variable holds its own value: {hint}"),
        );
    }
    let list = "keep linked values in a list: []Node next = []";
    pointer("struct Node {\n\t?Node *next\n}\n", "*", list);
    // braces in a default do not close the struct
    pointer(
        "struct Node {\n\tmap[str]int m = {}\n\tNode *next\n}\n",
        "*",
        list,
    );
    pointer(
        "int *next(int n) {\n\treturn n\n}\n",
        "*",
        "return the value: int next(…)",
    );
    pointer(
        "int *Node.next() {\n}\n",
        "*",
        "return the value: int Node.next(…)",
    );
    pointer(
        "struct Node {\n\tint v\n\tNode *next\n}\n",
        "*",
        "keep linked values in a list: []Node next = []",
    );
    pointer("struct Node {\n\tint *v\n}\n", "*", "int v");
    pointer("struct A {}\n\nstruct B {\n\tA *a\n}\n", "*", "A a");
    pointer("void main() {\n\tchar *s = \"x\"\n}\n", "*", "str s");
    pointer("void f(char *s) {\n}\n", "*", "str s");
    for src in [
        "void f(void *p) {\n}\n",
        "void f(int **p) {\n}\n",
        "void f(char **argv) {\n}\n",
        "void main() {\n\tvoid *p = 0\n}\n",
    ] {
        pointer(src, "*", "pass the value itself");
    }
}

#[test]
fn address_and_dereference_are_one_message_per_statement() {
    let address = "mut n if the function changes it, else n";
    pointer("void main() {\n\tint n = 1\n\tf(&n)\n}\n", "&", address);
    pointer(
        "struct S {}\n\nvoid S.g() {\n\tf(&self)\n}\n",
        "&",
        "mut self if the function changes it, else self",
    );
    pointer("void main() {\n\tint n = 1\n\tf(&mut n)\n}\n", "&", address);
    pointer(
        "void main() {\n\tint n = 1\n\tf(1, &n, &n)\n}\n",
        "&",
        address,
    );
    pointer("void main() {\n\tint p = 1\n\t*p = 3\n}\n", "*", "write p");
    pointer("void main() {\n\tint p = 1\n\t*p += 3\n}\n", "*", "write p");
    pointer(
        "void main() {\n\tint p = 1\n\tif true { *p = 3 }\n}\n",
        "*",
        "write p",
    );
    pointer(
        "void main() {\n\tint p = 1\n\tint r = *p\n}\n",
        "*",
        "write p",
    );
    pointer(
        "void main() {\n\tint p = 1\n\tint r = 2 * *p\n}\n",
        "*p",
        "write p",
    );
    pointer(
        "void main() {\n\tint p = 1\n\tprint(**p)\n}\n",
        "*",
        "write p",
    );
}

/// Exactly these messages, as `line:col hint`, and `dif fix` leaves the file alone.
fn pointer_messages(src: &str, want: &[&str]) {
    let got: Vec<String> = (dif::check_source(src).iter())
        .map(|d| {
            let hint = d.hint.as_deref().unwrap_or_default();
            format!("{}:{} {hint}", d.pos.line, d.pos.col)
        })
        .collect();
    assert_eq!(got, want, "{src}");
    let (out, _, n) = dif::fix_source("main.dif", src, false);
    assert_eq!((out.as_str(), n), (src, 0));
}

const BODY_P: &str = "; in the body write p, not *p";
const ADDRESS_N: &str = "mut n if the function changes it, else n";

#[test]
fn a_reported_pointer_parameter_silences_its_dereferences() {
    let src = "void inc(int *p) {\n\t*p = *p + 1\n\tint r = *p\n\tprint(*p)\n\tnope(r)\n}\nvoid main() {\n\tint n = 1\n\tinc(&n)\n}\n";
    let at_p = format!("1:14 int p, or mut int p{BY_REFERENCE}{BODY_P}");
    let at_n = format!("9:6 {ADDRESS_N}");
    pointer_messages(src, &[&at_p, &at_n]);
    // other errors of the same statements stay
    let other = src.replace("print(*p)", "print(*p, &r)");
    let at_r = "4:12 mut r if the function changes it, else r";
    pointer_messages(&other, &[&at_p, at_r, &at_n]);
}

#[test]
fn a_reported_pointer_variable_is_one_message() {
    let src = "void main() {\n\tint n = 1\n\tif true {\n\t\tint *p = &n\n\t\t*p = 2\n\t\tprint(**p)\n\t}\n}\n";
    let want = format!("4:7 a variable holds its own value: int p = n{BODY_P}");
    pointer_messages(src, &[&want]);
}

#[test]
fn only_the_names_declared_with_a_star_are_silent() {
    // another function, a second parameter that was not reported, a field
    let src = "void f(int *p, int *q) {\n\t*p = 1\n\t*p = *q\n}\nvoid g(int p) {\n\t*p = 1\n}\nstruct S {\n\tint v\n}\nvoid S.h(int *o) {\n\tprint(*self.v)\n\tprint(*o.v)\n}\n";
    let f = format!("1:12 int p, or mut int p{BY_REFERENCE}{BODY_P}");
    let h = format!("11:14 int o, or mut int o{BY_REFERENCE}");
    let want = [
        &f,
        "3:7 write q",
        "6:2 write p",
        &h,
        "12:8 write self.v",
        "13:8 write o.v",
    ];
    pointer_messages(src, &want);
}

#[test]
fn a_function_literal_belongs_to_its_function() {
    let src = "void f(int *p) {\n\tvoid() g = void() {\n\t\t*p = 1\n\t}\n\tg()\n}\n";
    let want = format!("1:12 int p, or mut int p{BY_REFERENCE}{BODY_P}");
    pointer_messages(src, &[&want]);
}

#[test]
fn without_a_dereference_the_hint_is_unchanged_and_without_the_star_each_one_is_reported() {
    let at_p = format!("1:12 int p, or mut int p{BY_REFERENCE}");
    pointer_messages("void f(int *p) {\n\tprint(p)\n}\n", &[&at_p]);
    let without = "void f(int p) {\n\t*p = 1\n\tprint(*p)\n}\n";
    pointer_messages(without, &["2:2 write p", "3:8 write p"]);
    // a return type with a star declares no pointer variable
    let ret = "int *p() {\n\treturn *p\n}\n";
    pointer_messages(ret, &["1:5 return the value: int p(…)", "2:9 write p"]);
}

#[test]
fn following_the_parameter_hint_changes_the_callers_variable() {
    let src = "void bump(mut int b, mut int pos) {\n\tb += 1\n\tpos += 2\n}\n\nvoid main() {\n\tint b = 1\n\tint pos = 2\n\tbump(mut b, mut pos)\n\tprint(\"{b} {pos}\")\n}\n";
    assert_eq!(run("mut_hint", src), "2 4\n");
}

#[test]
fn following_the_field_hint_compiles() {
    let src = "struct Node {\n\tint v = 0\n\t[]Node next = []\n}\n\nvoid main() {\n\tNode n = Node{next: [Node{v: 7}]}\n\tprint(n.next[0].v)\n}\n";
    assert_eq!(run("field_hint", src), "7\n");
}

#[test]
fn fixed_lists_compile_and_run() {
    let src = "struct S {\n\t[bool] seats\n}\n\nint[] twice(int xs[]) {\n\treturn [xs[0] * 2]\n}\n\nvoid main() {\n\tS s = S{seats: [true]}\n\t[[int]] g = [[1]]\n\tint[2] a = [3, 4]\n\tprint(\"{s.seats} {twice(a)} {g}\")\n}\n";
    let (out, rest, _) = dif::fix_source("main.dif", src, false);
    assert_eq!(rest, [], "{out}");
    let want = src
        .replace("[bool] seats", "[]bool seats")
        .replace("int[] twice(int xs[])", "[]int twice([]int xs)")
        .replace("[[int]]", "[][]int")
        .replace("int[2]", "[]int");
    assert_eq!(out, want);
    assert_eq!(run("lists", &out), "[true] [6] [[1]]\n");
}

/// The prototype line of `src` as the one message, at the name `name`.
fn prototype(src: &str, name: &str) -> Diag {
    let at = src.find(name).unwrap();
    diag(src, "R3.prototype", at, PROTOTYPE, PROTOTYPE_HINT)
}

const TWICE: &str =
    "void main() {\n\tprint(twice(2))\n}\n\nint twice(int n) {\n\treturn n * 2\n}\n";

#[test]
fn a_prototype_is_one_message_whose_fix_removes_the_line() {
    for line in [
        "int twice(int n);",
        "int twice(int n)",
        "int twice(int);",
        "int twice(int m);",
        "int twice(\n\tint n\n);",
    ] {
        let src = format!("{line}\n\n{TWICE}");
        let want = prototype(&src, "twice").fix(0, line.len() as u32 + 1, "");
        let after = format!("\n{TWICE}");
        check(&src, want, &after);
        assert_eq!(run("prototype", &after), "4\n");
    }
    // a prototype as the last line of the file, without a newline
    let src = format!("{TWICE}int twice(int n);");
    let want = prototype(&src, "twice(int n);").fix(TWICE.len() as u32, src.len() as u32, "");
    check(&src, want, TWICE);
}

#[test]
fn prototypes_of_methods_generics_and_other_types_are_found() {
    for (proto, name, definition) in [
        (
            "int S.get(mut self, mut int n);",
            "get",
            "int S.get(mut self, mut int n) {\n\treturn n\n}",
        ),
        (
            "T first[T]([]T xs);",
            "first",
            "T first[T]([]T xs) {\n\treturn xs[0]\n}",
        ),
        (
            "[]int all(map[str]int, int(int) f);",
            "all",
            "[]int all(map[str]int m, int(int) g)\n{\n\treturn []\n}",
        ),
        ("void show(int x = 1);", "show", "void show(int x = 1) {\n}"),
        ("void show();", "show", "void show() {\n}"),
    ] {
        let src = format!("struct S {{}}\n\n{proto}\n\n{definition}\n");
        let start = src.find(proto).unwrap();
        let at = start + proto.find(name).unwrap();
        let want = diag(&src, "R3.prototype", at, PROTOTYPE, PROTOTYPE_HINT).fix(
            start as u32,
            (start + proto.len() + 1) as u32,
            "",
        );
        let got = dif::check_source(&src);
        assert_eq!(got[..1], [named(&got, want)], "{src}");
    }
}

#[test]
fn a_prototype_that_would_lose_something_has_no_fix() {
    for line in [
        "int twice(f64 n);",
        "int twice(mut int n);",
        "f64 twice(int n);",
        "int twice(int n, int k);",
        "int twice();",
        "int twice(int n = 3);",
        "int twice(int n); // doubles",
        "int twice(int n) // doubles",
        "int twice(int n /* two */);",
        "int twice(int n); int x",
    ] {
        let src = format!("{line}\n\n{TWICE}");
        let (out, diags, n) = dif::fix_source("main.dif", &src, false);
        assert_eq!((out.as_str(), n), (src.as_str(), 0), "{line}");
        let found: Vec<_> = diags.iter().filter(|d| d.id == "R3.prototype").collect();
        let want = named(&diags[..1], prototype(&src, "twice"));
        assert_eq!(found, [&want], "{line}: {diags:?}");
    }
    // the receiver is part of the name: no definition of this one
    for line in ["int T.twice(int n);", "int thrice(int n);"] {
        let src = format!("{line}\n\n{TWICE}");
        assert_eq!(
            dif::check_source(&src)[0].id,
            "R3.body_expected_brace",
            "{line}"
        );
    }
}

#[test]
fn neighbours_keep_their_messages() {
    let ids = |src: &str| -> Vec<(&str, u32, u32, Option<String>)> {
        dif::check_source(src)
            .into_iter()
            .map(|d| (d.id, d.pos.line, d.pos.col, d.hint))
            .collect()
    };
    let main = |body: &str| format!("void main() {{\n\tint x = 1\n\t{body}\n}}\n");
    let used = Some("use the value: assign it, pass it to a function, or return it".to_string());
    for body in ["x * x", "x * f(1)"] {
        assert_eq!(
            ids(&main(body)),
            [("S4.no_effect", 3, 2, used.clone())],
            "{body}"
        );
    }
    for body in [
        "print(x & x)\n\tprint(print2(x & x))\n\tprint(x * x)",
        "[]int xs = [x]\n\txs[0] = 1\n\tmap[str]int m = {}\n\tm[\"a\"] = xs[0] * x\n\tprint(\"{m} {xs[x]}\")",
        "[][]int g = [[x]]\n\tprint([g[0]][0])",
    ] {
        let src = main(body) + "\nint print2(int a) {\n\treturn a\n}\n";
        assert_eq!(ids(&src), [], "{src}");
    }
    let continues = Some("a line that starts with an operator does not continue the line above; put the operator at the end of that line".to_string());
    for body in [
        "int y = x\n\t* 3",
        "int y = x\n\t* x",
        "int y = x\n\t& x",
        "int y = x\n\t*x",
        "int y = x\n\t* x == 1",
    ] {
        assert_eq!(
            ids(&main(body)),
            [("S1.expected_expr", 4, 2, continues.clone())],
            "{body}"
        );
    }
    // `**` is another language's power, not a dereference
    assert_eq!(ids(&main("print(x ** x)"))[0].0, "S1.expected_expr");
    let src = "int twice(int n)\n\treturn n * 2\n\nvoid main() {\n\tprint(twice(2))\n}\n";
    assert_eq!(ids(src)[0].0, "R3.body_expected_brace");
    let src = "int twice(int n);\nint twice(int n);\n";
    assert_eq!(ids(src)[0].0, "R3.body_expected_brace");
    let src = "void main()\n{\n}\n";
    assert_eq!(
        ids(src),
        [("R3.body_next_line", 1, 12, Some("void main() {".into()))]
    );
    assert!(dif::check_source(src)[0].fix.is_some());
}

/// The look ahead into `[X] Y` is bounded: a long line of brackets ends at once.
#[test]
fn a_long_line_of_brackets_is_checked_quickly() {
    for (part, n) in [
        ("[?x]", 30),
        ("[x]", 2000),
        ("[int][", 2000),
        ("[[x, ", 2000),
    ] {
        let src = format!("void main() {{\n\t{} y\n}}\n", part.repeat(n));
        let start = std::time::Instant::now();
        assert!(!dif::check_source(&src).is_empty());
        let took = start.elapsed();
        assert!(took.as_secs() < 20, "{part}: {took:?}");
    }
}

/// A type as written and as it is in difficulty.
#[derive(Clone)]
struct Written {
    text: String,
    whole: String,
    /// Byte of the first `[` of another language.
    foreign: Option<usize>,
    /// A `?` or a map outside all brackets: a `[]` behind it reads two ways.
    open: bool,
    ambiguous: bool,
    optional: bool,
    /// A `[]` suffix outside all brackets: a `?` or a map in front of it reads two ways.
    suffixed: bool,
    suffixes: u8,
}

/// `t` wrapped once, in every way there is.
fn wrapped(t: &Written) -> Vec<Written> {
    let at = |shift: usize| t.foreign.map(|f| f + shift);
    let mut out = vec![
        Written {
            text: format!("[]{}", t.text),
            whole: format!("[]{}", t.whole),
            foreign: at(2),
            optional: false,
            ..t.clone()
        },
        Written {
            text: format!("[{}]", t.text),
            whole: format!("[]{}", t.whole),
            foreign: Some(0),
            open: false,
            suffixed: false,
            optional: false,
            ..t.clone()
        },
        Written {
            text: format!("{}[]", t.text),
            whole: format!("[]{}", t.whole),
            foreign: t.foreign.or(Some(t.text.len())),
            ambiguous: t.ambiguous || t.open,
            suffixed: true,
            suffixes: t.suffixes + 1,
            optional: false,
            ..t.clone()
        },
        Written {
            text: format!("map[str]{}", t.text),
            whole: format!("map[str]{}", t.whole),
            foreign: at(8),
            open: true,
            ambiguous: t.ambiguous || t.suffixed,
            optional: false,
            ..t.clone()
        },
    ];
    if !t.optional {
        out.push(Written {
            text: format!("?{}", t.text),
            whole: format!("?{}", t.whole),
            foreign: at(1),
            open: true,
            ambiguous: t.ambiguous || t.suffixed,
            optional: true,
            ..t.clone()
        });
    }
    out
}

/// Every type up to four levels deep, at three places: one message, whose fix is the type of
/// difficulty, or no fix where the type reads two ways.
#[test]
fn every_nested_type_is_fixed_to_its_own_tree_or_not_at_all() {
    let mut level = vec![Written {
        text: "int".into(),
        whole: "int".into(),
        foreign: None,
        open: false,
        ambiguous: false,
        optional: false,
        suffixed: false,
        suffixes: 0,
    }];
    let mut checked = 0;
    for _ in 0..4 {
        level = level.iter().flat_map(wrapped).collect();
        for t in level.iter().filter(|t| t.foreign.is_some()) {
            for place in [
                "void f($T a) {\n}\n",
                "struct S {\n\t$T a\n}\n",
                "typedef $T N\n",
            ] {
                let src = place.replace("$T", &t.text);
                let start = place.find("$T").unwrap();
                let diags = dif::check_source(&src);
                assert_eq!(diags.len(), 1, "{src}{diags:?}");
                let d = &diags[0];
                assert_eq!(d.pos.offset as usize, start + t.foreign.unwrap(), "{src}");
                assert_eq!(d.id, "R5.list_form", "{src}");
                let hint = d.hint.clone().unwrap();
                if t.ambiguous {
                    let (inner, outer) = hint.split_once(" or ").expect(&src);
                    assert_ne!(inner, outer, "{src}");
                    // with two places to bind there are readings in between; the hint names
                    // the ends
                    let marks = t.text.matches('?').count() + t.text.matches("map[").count();
                    if t.suffixes == 1 && marks == 1 {
                        assert!(inner == t.whole || outer == t.whole, "{src}{hint}");
                    }
                    assert_eq!(d.fix, None, "{src}");
                } else {
                    assert_eq!(hint, t.whole, "{src}");
                    let fixed = dif::fix_source("main.dif", &src, false);
                    let want = place.replace("$T", &t.whole);
                    assert_eq!(fixed, (want, vec![], 1), "{src}");
                }
                checked += 1;
            }
        }
    }
    assert!(checked > 1000, "{checked}");
}

/// A `?` or a map behind which a `[]` stands does not reach out of a map key.
#[test]
fn a_map_key_bounds_the_reading_of_its_suffix() {
    let src = "void f(map[int[]]str m) {\n}\n";
    let at = src.find("map").unwrap();
    let want = diag(
        src,
        "R5.list_form",
        src.find("[]").unwrap(),
        LIST,
        "map[[]int]str",
    );
    let want = want.fix(at as u32, at as u32 + 13, "map[[]int]str");
    let got = dif::check_source(src);
    assert_eq!(got, [named(&got, want)]);
}

/// The unknown name outweighs a suffix behind it: the two readings, not a list of lists.
#[test]
fn an_unknown_name_before_a_suffix_keeps_both_readings() {
    let src = "void f([string]int[] a) {\n}\n";
    let hint = "use a list: [][]int, or a map: map[string][]int";
    let want = diag(src, "R5.array_type", src.find('[').unwrap(), ARRAY, hint);
    check(src, want, src);
}

/// A `[]` behind a parameter name or a `[T]` is no element type of a map.
#[test]
fn a_bracket_before_a_suffix_is_a_list_of_lists() {
    for (src, hint) in [
        ("void f([int][] xs) {\n}\n", "[][]int"),
        ("enum E {\n\tV([int][] xs)\n}\n", "[][]int"),
    ] {
        let at = src.find('[').unwrap();
        let want = diag(src, "R5.list_form", at, LIST, hint).fix(at as u32, at as u32 + 7, hint);
        check(src, want, &src.replace("[int][]", hint));
    }
}

/// Each hint, written where it points, compiles and does what the line meant.
#[test]
fn every_hint_without_a_fix_compiles_when_followed() {
    let head = "struct Node {\n\tint v = 0\n\t[]Node next = []\n}\n\n";
    for (old, followed, out) in [
        (
            "map[str]int m = {\"a\": 1}",
            "map[str]int m = {\"a\": 1}",
            "",
        ),
        ("int *p = &xs[0]", "int p = xs[0]", "1"),
        ("int *p = &n.v", "int p = n.v", "0"),
        ("?int *p = NULL", "?int p = none", "none"),
        ("char *p = \"x\"", "str p = \"x\"", "x"),
        ("map[str][]int p = {}", "map[str][]int p = {}", "{}"),
        ("[]?int p = []", "[]?int p = []", "[]"),
        ("?[]int p = none", "?[]int p = none", "none"),
    ] {
        let name = if old.starts_with("map[str]int") {
            "m"
        } else {
            "p"
        };
        let body = format!(
            "void main() {{\n\t[]int xs = [1]\n\tNode n = Node{{}}\n\tprint(\"{{xs}} {{n.v}}\")\n\t{followed}\n\tprint({name})\n}}\n"
        );
        let printed = run("hint", &format!("{head}{body}"));
        assert!(printed.ends_with(&format!("{out}\n")), "{old}: {printed}");
    }
    let parameter = "int next(int n) {\n\treturn n + 1\n}\n\nint Node.value() {\n\treturn self.v\n}\n\nvoid f(?int p, mut []int q) {\n\tq.push(1)\n\tprint(p)\n}\n\nvoid main() {\n\t[]int q = []\n\tNode n = Node{}\n\tf(next(1), mut q)\n\tprint(\"{q} {n.value()}\")\n}\n";
    assert_eq!(
        run("param_hint", &format!("{head}{parameter}")),
        "some(2)\n[1] 0\n"
    );
}

/// A header inside a body is no definition.
#[test]
fn a_function_inside_a_block_does_not_make_a_prototype() {
    let src = "int twice(int n);\n\nvoid main() {\nint twice(int n) {\n\treturn n\n}\n}\n";
    assert!(dif::check_source(src)
        .iter()
        .all(|d| d.id != "R3.prototype"));
}

/// A local call through an index is no generic header: `i * k` stays an expression.
#[test]
fn an_index_in_a_call_does_not_declare_a_type() {
    let src = "void main() {\n\t[]int() fs = []\n\tint i = 1\n\tprint(fs[i](3))\n\ti * k\n}\n";
    let ids: Vec<_> = dif::check_source(src).iter().map(|d| d.id).collect();
    assert_eq!(ids, ["S4.no_effect"]);
}

fn work(name: &str) -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let k = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dif-forms-{}-{k}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Compiles with all warnings as errors, runs, and returns stdout.
fn run(name: &str, src: &str) -> String {
    let c = dif::compile("main.dif", src.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}"));
    let dir = work(name);
    let (c_file, exe) = (dir.join("main.c"), dir.join("main"));
    std::fs::write(&c_file, c).unwrap();
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let out = Command::new(cc)
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-o"])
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
    assert_eq!(r.status.code(), Some(0));
    String::from_utf8_lossy(&r.stdout).into_owned()
}

/// A type parameter of the head counts as a type in the forms of other languages.
#[test]
fn a_type_parameter_is_a_type_in_a_map_form() {
    let src = "int f[T]([T]int m, T k) {\n\treturn m[k] ?? 0\n}\n\nvoid main() {\n\tprint(f({\"a\": 1}, \"a\"))\n}\n";
    let at = src.find("[T]int").unwrap();
    check(src, diag(src, "R5.map_form", at, MAP, "map[T]int"), src);
}

#[test]
fn a_suffix_behind_a_parenthesised_map_value_names_both_readings() {
    for (written, inner, outer) in [
        (
            "map[str](int!Err)[]",
            "map[str][](int!Err)",
            "[]map[str](int!Err)",
        ),
        (
            "map[str](int(int))[]",
            "map[str][](int(int))",
            "[]map[str](int(int))",
        ),
        ("map[str](int)[]", "map[str][]int", "[]map[str]int"),
        (
            "map[str](map[str](int))[]",
            "map[str]map[str][]int",
            "[]map[str]map[str]int",
        ),
    ] {
        let program = |t: &str, value: &str| {
            format!(
                "enum Err {{\n\tBad\n}}\n\nvoid main() {{\n\t{t} a = {value}\n\tprint(a.len())\n}}\n"
            )
        };
        let src = program(written, "{}");
        let at = src.rfind("[]").unwrap();
        let hint = format!("{inner} or {outer}");
        check(&src, diag(&src, "R5.list_form", at, LIST, &hint), &src);
        assert_eq!(run("reading", &program(inner, "{}")), "0\n");
        assert_eq!(run("reading", &program(outer, "[]")), "0\n");
    }
}

#[test]
fn a_suffix_behind_parentheses_that_hold_no_bare_map_value_is_fixed() {
    for (written, fixed) in [
        ("[](int!Err)[]", "[][](int!Err)"),
        ("[](map[str](int))[]", "[][]map[str]int"),
    ] {
        let src = format!(
            "enum Err {{\n\tBad\n}}\n\nvoid main() {{\n\t{written} a = []\n\tprint(a.len())\n}}\n"
        );
        let at = src.find(written).unwrap() + written.len() - 2;
        let after = src.replace(written, fixed);
        let want = diag(&src, "R5.list_form", at, LIST, fixed);
        let start = src.find(written).unwrap() as u32;
        check(
            &src,
            want.fix(start, start + written.len() as u32, fixed),
            &after,
        );
    }
}

#[test]
fn a_length_behind_a_list_is_never_fixed() {
    for declaration in [
        "[]int[2] a = [[1, 2, 3], [4, 5, 6]]",
        "[]int[2] a = [[1, 2], [4, 5]]",
    ] {
        let src = local(declaration);
        let at = src.find("[2]").unwrap();
        check(&src, diag(&src, "R5.list_form", at, LIST, "[][]int"), &src);
    }
    for (declaration, written, fixed) in [
        ("int[2] a = [1, 2]", "int[2]", "[]int"),
        ("[]int[] a = [[1], [2]]", "[]int[]", "[][]int"),
    ] {
        let src = local(declaration);
        let start = src.find(written).unwrap();
        let at = start + written.rfind('[').unwrap();
        let want = diag(&src, "R5.list_form", at, LIST, fixed).fix(
            start as u32,
            (start + written.len()) as u32,
            fixed,
        );
        check(&src, want, &src.replace(written, fixed));
    }
}

#[test]
fn a_prototype_behind_other_text_keeps_its_line() {
    for stray in ["}", "$"] {
        let src = format!("{TWICE}\n{stray} int twice(int n);\n");
        let (out, diags, n) = dif::fix_source("main.dif", &src, false);
        assert_eq!((out.as_str(), n), (src.as_str(), 0), "{stray}");
        let found: Vec<_> = diags
            .iter()
            .map(|d| (d.id, d.pos, d.fix.is_some()))
            .collect();
        let first = match stray {
            "}" => "S1.stray_rbrace",
            _ => "L1.unexpected_char",
        };
        let line = src.rfind(stray).unwrap();
        let name = src.rfind("twice").unwrap();
        assert_eq!(
            found,
            [
                (first, pos(&src, line), false),
                ("R3.prototype", pos(&src, name), false)
            ]
        );
    }
}

#[test]
fn an_indented_prototype_is_still_removed() {
    let line = "\tint twice(int n);";
    let src = format!("{line}\n\n{TWICE}");
    let want = prototype(&src, "twice").fix(0, line.len() as u32 + 1, "");
    check(&src, want, &format!("\n{TWICE}"));
}

#[test]
fn a_pointer_hint_shows_one_value_on_one_line() {
    for (line, hint) in [
        ("int *p = &a, *q = &b", "int p = a"),
        ("int *r = &a,\n\t*s = &a", "int r = a"),
        ("int *r = f(1,\n\t2)", "int r = …"),
        ("int *p = f(1, 2), *q = 3", "int p = f(1, 2)"),
        ("int *p = f(1, 2)", "int p = f(1, 2)"),
    ] {
        let src = format!("void main() {{\n\t{line}\n}}\n");
        let hint = format!("a variable holds its own value: {hint}");
        pointer(&src, "*", &hint);
    }
}

#[test]
fn one_array_form_without_a_fix_outweighs_one_with_a_fix() {
    let src = local("[3][string]int a = []");
    let at = src.find("[string]").unwrap();
    let hint = "use a list: []int, or a map: map[string]int";
    check(&src, diag(&src, "R5.array_type", at, ARRAY, hint), &src);
}

#[test]
fn a_call_of_an_element_declares_no_type_name() {
    let src = "typedef int(int) Op\ntypedef []Op Ops\n\n\
               void g(Ops fs, int i, int k) { print(fs[i](3)) }\n\n\
               void h(int i, int k) {\n\ti * k\n}\n";
    let ids: Vec<_> = dif::check_source(src).iter().map(|d| d.id).collect();
    assert_eq!(ids, ["S4.no_effect"]);
}

#[test]
fn an_element_type_in_parentheses_gets_no_second_pair() {
    let src = local("[[](int!str)] a = [[1]]");
    let start = src.find("[[]").unwrap();
    let written = "[[](int!str)]";
    let want = diag(&src, "R5.list_form", start, LIST, "[][](int!str)").fix(
        start as u32,
        (start + written.len()) as u32,
        "[][](int!str)",
    );
    check(&src, want, &src.replace(written, "[][](int!str)"));
}
