//! `pub` stands only before a top-level declaration (R16): one message per misplaced word,
//! whose fix removes it and leaves everything else.

use std::collections::HashMap;

use dif::{check_source, fix_source, Memory, Start};

const INNER: (&str, &str, &str) = (
    "R16.pub_inner",
    ", but only a declaration at the top level can be public",
    "fields and methods of a pub type are visible; remove pub",
);
const TARGET: (&str, &str, &str) = (
    "R16.pub_target",
    ": only a struct, enum, function, const or typedef can be public",
    "remove pub",
);

/// `src` gives one message of `kind` per place in `at` (`line:column`) and nothing else; fixing
/// gives exactly `fixed`, which has no message left.
#[track_caller]
fn misplaced(src: &str, kind: (&str, &str, &str), at: &[(u32, u32)], fixed: &str) {
    let got: Vec<_> = check_source(src)
        .iter()
        .map(|d| {
            let hint = d.hint.clone().unwrap_or_default();
            let place = (d.pos.line, d.pos.col);
            // the message names the word behind `pub` in front of this part
            let names = ["this `pub` is before ", "`pub` cannot go before "];
            let same = names.iter().any(|n| d.msg.starts_with(n)) && d.msg.ends_with(kind.1);
            let msg = if same { kind.1 } else { &d.msg };
            (d.id.to_string(), msg.to_string(), hint, place)
        })
        .collect();
    let want: Vec<_> = at
        .iter()
        .map(|&place| (kind.0.into(), kind.1.into(), kind.2.into(), place))
        .collect();
    assert_eq!(got, want, "{src}");
    let (out, left, _) = fix_source("main.dif", src, false);
    assert_eq!((out.as_str(), left), (fixed, vec![]), "{src}");
}

/// `body` inside `void main`.
fn main_of(body: &str) -> String {
    format!("void main() {{\n{body}}}\n")
}

#[test]
fn pub_before_a_field_a_variant_or_a_payload_is_reported_at_each_word() {
    misplaced(
        "struct P {\n\tpub int x // a\n\tpub\tint y\n\tpub\n\tint z\n}\n\nvoid main() {\n}\n",
        INNER,
        &[(2, 2), (3, 2), (4, 2)],
        "struct P {\n\tint x // a\n\tint y\n\t\n\tint z\n}\n\nvoid main() {\n}\n",
    );
    misplaced(
        "enum E {\n\tpub A,\n\tpub B(pub int x, pub int y)\n}\n\nvoid main() {\n}\n",
        INNER,
        &[(2, 2), (3, 2), (3, 8), (3, 19)],
        "enum E {\n\tA,\n\tB(int x, int y)\n}\n\nvoid main() {\n}\n",
    );
}

#[test]
fn pub_before_a_method_is_reported_whatever_its_receiver_and_return_type() {
    for head in [
        "int P.get()",
        "int!str P.get()",
        "[]int P.get()",
        "void P.set(mut self)",
    ] {
        let body = match head {
            "void P.set(mut self)" => "\tself.x = 1\n",
            "[]int P.get()" => "\treturn []\n",
            _ => "\treturn 1\n",
        };
        let fixed =
            format!("struct P {{\n\tint x\n}}\n\n{head} {{\n{body}}}\n\nvoid main() {{\n}}\n");
        let src = fixed.replace(head, &format!("pub {head}"));
        misplaced(&src, INNER, &[(5, 1)], &fixed);
    }
    misplaced(
        "struct B[T] {\n\tT x\n}\n\npub T B[T].get() {\n\treturn self.x\n}\n\nvoid main() {\n}\n",
        INNER,
        &[(5, 1)],
        "struct B[T] {\n\tT x\n}\n\nT B[T].get() {\n\treturn self.x\n}\n\nvoid main() {\n}\n",
    );
}

#[test]
fn pub_inside_a_block_or_a_header_is_reported_at_each_statement() {
    misplaced(
        &main_of(
            "\tpub int v = 1 // v\n\tif v > 0 {\n\t\tpub print(v)\n\t\tpub\n\t}\n\tpub return\n",
        ),
        INNER,
        &[(2, 2), (4, 3), (5, 3), (7, 2)],
        &main_of("\tint v = 1 // v\n\tif v > 0 {\n\t\tprint(v)\n\t\t\n\t}\n\treturn\n"),
    );
    misplaced(
        &main_of("\tfor pub int i in range(2) {\n\t\tswitch i {\n\t\tpub case 0:\n\t\t\tprint(i)\n\t\tdefault:\n\t\t\tprint(1)\n\t\t}\n\t}\n"),
        INNER,
        &[(2, 6), (4, 3)],
        &main_of("\tfor int i in range(2) {\n\t\tswitch i {\n\t\tcase 0:\n\t\t\tprint(i)\n\t\tdefault:\n\t\t\tprint(1)\n\t\t}\n\t}\n"),
    );
    misplaced(
        "void f(pub int x) {\n\tprint(x)\n}\n\ntest \"a\" {\n\tpub f(1)\n}\n",
        INNER,
        &[(1, 8), (6, 2)],
        "void f(int x) {\n\tprint(x)\n}\n\ntest \"a\" {\n\tf(1)\n}\n",
    );
}

#[test]
fn pub_before_something_at_top_level_that_is_no_target_is_reported_once() {
    for rest in [
        "use std.os\n\nvoid main() {\n\tprint(os.args().len())\n}\n",
        "test \"a\" {\n\texpect(true)\n}\n",
    ] {
        misplaced(&format!("pub {rest}"), TARGET, &[(1, 1)], rest);
    }
    misplaced(
        "pub pub int f() {\n\treturn 1\n}\n",
        TARGET,
        &[(1, 1)],
        "pub int f() {\n\treturn 1\n}\n",
    );
}

#[test]
fn pub_before_extern_is_removed_and_the_broken_line_reported_next() {
    let rest = "extern \"x.h\"\n";
    let got: Vec<_> = check_source(&format!("pub {rest}"))
        .iter()
        .map(|d| d.id)
        .collect();
    assert_eq!(got, [TARGET.0]);
    let (out, left, _) = fix_source("main.dif", &format!("pub {rest}"), false);
    assert_eq!(out, rest);
    let left: Vec<_> = left.iter().map(|d| d.id).collect();
    assert_eq!(left, ["R1.stmt_outside_fn"]);
}

#[test]
fn pub_before_the_form_of_another_language_keeps_the_message_of_that_form() {
    for (rest, id) in [
        ("fn f() {\n}\n", "R2.foreign_fn_keyword"),
        ("let x = 1\n", "R2.decl_needs_type"),
        ("type A = int\n", "R2.typedef_form"),
    ] {
        let got: Vec<_> = check_source(&format!("pub {rest}"))
            .iter()
            .map(|d| d.id)
            .collect();
        assert_eq!(got, [id], "{rest}");
    }
    let (out, left, _) = fix_source("main.dif", "pub let x = 1\npub type A = int\n", false);
    assert_eq!(
        (out.as_str(), left),
        ("pub const int x = 1\npub typedef int A\n", vec![])
    );
}

#[test]
fn pub_before_a_function_behind_an_unclosed_block_is_not_reported_as_misplaced() {
    pubs_are_left_alone("void main() {\n\tprint(1)\n\npub int f() {\n\treturn 1\n}\n");
}

#[test]
fn fields_and_methods_of_a_pub_type_are_used_from_another_module() {
    let geo = "pub struct Point {\n\tint x\n}\n\npub int Point.twice() {\n\treturn self.x * 2\n}\n";
    let main = "use geo\n\nvoid main() {\n\tgeo.Point p = geo.Point{x: 3}\n\tp.x += 1\n\tprint(p.twice())\n}\n";
    let fixed = geo.replace("\npub int Point", "\nint Point");
    let check = |module: &str| {
        let files = HashMap::from([("geo.dif".to_string(), module.as_bytes().to_vec())]);
        let start = Start::single("main.dif", main.as_bytes());
        dif::check_program(&start, &Memory(files), false).diags
    };
    let got: Vec<_> = check(geo)
        .iter()
        .map(|d| (d.id, d.file.to_string()))
        .collect();
    assert_eq!(got, [(INNER.0, "geo.dif".to_string())]);
    assert_eq!(check(&fixed), vec![]);
}

#[test]
fn pub_before_an_indented_declaration_in_a_block_is_reported_and_removed() {
    misplaced(
        &main_of("\tpub const int N = 1\n"),
        INNER,
        &[(2, 2)],
        &main_of("\tconst int N = 1\n"),
    )
}

/// Every kind of declaration `pub` may stand before.
const PUB_DECLS: [&str; 6] = [
    "pub struct Q {\n\tint x\n}\n",
    "pub enum Q {\n\tA\n}\n",
    "pub const int N = 1\n",
    "pub typedef int Id\n",
    "pub int g() {\n\treturn 1\n}\n",
    "pub T g[T](T x) {\n\treturn x\n}\n",
];

/// A file whose brackets do not pair up gets its messages but none about `pub`, and `fix`
/// keeps every one.
#[track_caller]
fn pubs_are_left_alone(src: &str) {
    let got = check_source(src);
    let about_pub = got.iter().any(|d| [INNER.0, TARGET.0].contains(&d.id));
    assert!(!got.is_empty() && !about_pub, "{src}{got:?}");
    let (out, _, _) = fix_source("main.dif", src, false);
    assert_eq!(
        out.matches("pub ").count(),
        src.matches("pub ").count(),
        "{src}"
    );
}

#[test]
fn a_pub_declaration_behind_a_missing_brace_keeps_its_pub() {
    for open in [
        "void h() {\n\tprint(1)\n\n",
        "void h() {\n\tif true {\n\t\tprint(1)\n}\n\n",
        "struct S {\n\tint x\n\n",
        "enum S {\n\tA\n\n",
        "void h() {\n\tint i = 1\n\tswitch i {\n\tcase 0:\n\t\tprint(1)\n\n",
        "struct P {\n\tint x\n}\n\nvoid P.m() {\n\tprint(self.x)\n\n",
        "test \"a\" {\n\texpect(true)\n\n",
        "void h() {\n\tvoid() f = void() {\n\t\tprint(1)\n\n",
        "void a() {\n}\n}\n\nvoid h() {\n\n",
    ] {
        for between in ["", "void k() {\n\tprint(2)\n}\n\n"] {
            for decl in PUB_DECLS {
                pubs_are_left_alone(&format!(
                    "{open}{between}{decl}\nvoid main() {{\n\tprint(1)\n}}\n"
                ));
            }
        }
    }
}

#[test]
fn a_function_behind_the_gap_leaves_one_message_about_the_missing_brace() {
    for (open, line) in [
        ("void h() {\n\tprint(1)\n\n", 4),
        ("void h() {\n\tif true {\n\t\tprint(1)\n}\n\n", 6),
    ] {
        let src = format!(
            "{open}void k() {{\n\tprint(2)\n}}\n\npub const int N = 1\n\nvoid main() {{\n\tprint(1)\n}}\n"
        );
        let got: Vec<_> = check_source(&src)
            .into_iter()
            .map(|d| (d.id, (d.pos.line, d.pos.col), d.hint.unwrap_or_default()))
            .collect();
        let hint = format!("add `}}` before line {line}");
        assert_eq!(got, [("S1.block_unclosed", (1, 10), hint)], "{src}");
    }
}

#[test]
fn a_surplus_or_lost_brace_keeps_the_pub_of_a_generic_return_type() {
    let decls = "pub struct Maybe[T] {\n\tbool has\n\tT v\n}\n\npub Maybe[T] wrap[T](T x) {\n\treturn Maybe{has: true, v: x}\n}\n\npub Maybe[int] three() {\n\treturn wrap(3)\n}\n";
    let main = "use box\n\nvoid main() {\n\tprint(box.three().v)\n}\n";
    for one in [
        "int one() {\n\treturn 1\n}\n}\n\n",
        "int one()\n\treturn 1\n}\n\n",
    ] {
        let broken = format!("{one}{decls}");
        let (out, _, _) = fix_source("box.dif", &broken, false);
        assert_eq!(out, broken);
        let repaired = format!("int one() {{\n\treturn 1\n}}\n\n{decls}");
        let files = HashMap::from([("box.dif".to_string(), repaired.into_bytes())]);
        let start = Start::single("main.dif", main.as_bytes());
        assert_eq!(
            dif::check_program(&start, &Memory(files), false).diags,
            vec![]
        );
    }
}

/// Every form `pub` stands before, generic return types included.
const EVERY_PUB_FORM: &str = "pub struct P {\n\tint x\n}\n\npub struct Maybe[T] {\n\tbool has\n\tT v\n}\n\npub enum E {\n\tA(int n),\n\tB\n}\n\npub enum Opt[T] {\n\tSome(T v),\n\tNone\n}\n\npub const []int L = [1, 2]\n\npub typedef int Id\n\npub int f(int x) {\n\treturn (x + 1) * 2\n}\n\npub T g[T](T x) {\n\treturn x\n}\n\npub Maybe[T] wrap[T](T x) {\n\treturn Maybe{has: true, v: x}\n}\n\npub Maybe[int] three() {\n\treturn wrap(3)\n}\n\npub []int list() {\n\treturn [L[0]]\n}\n\npub map[str]int table() {\n\treturn {\"a\": 1}\n}\n\npub int!str may() {\n\treturn 1\n}\n\nint P.get() {\n\treturn self.x\n}\n";

/// Each bracket of each file deleted once and doubled once.
#[test]
fn one_bracket_too_few_or_too_many_never_costs_a_pub() {
    assert_eq!(check_source(EVERY_PUB_FORM), vec![]);
    for src in [
        EVERY_PUB_FORM,
        include_str!("modules/functions_across_files/net/geo.dif"),
        include_str!("modules/functions_across_files/util.dif"),
        include_str!("modules/generic_nested_types/geo.dif"),
        include_str!("modules/types_across_files/net/geo.dif"),
    ] {
        for (at, bracket) in src.match_indices(['{', '}', '(', ')', '[', ']']) {
            let (head, tail) = (&src[..at], &src[at + 1..]);
            pubs_are_left_alone(&format!("{head}{tail}"));
            pubs_are_left_alone(&format!("{head}{bracket}{bracket}{tail}"));
        }
    }
}

#[test]
fn pub_in_column_1_before_anything_else_is_reported_and_kept() {
    for src in [
        "pub int add int a {\n\treturn a\n}\n",
        "pub add(int a, int b) {\n\treturn a\n}\n",
        "pub cosnt int N = 1\n",
        "pub strcut P {\n\tint x\n}\n",
        "pub enmu E {\n\tA\n}\n",
        "pub int x = 1\n",
        "pub print(1)\n",
        "pub\nstruct P {\n}\n",
        "void main() {\n}\npub",
        "void h() {\n\tprint(1)\n\npub struct Maybe[T] {\n\tT v\n}\n\npub Maybe[int] two() { return Maybe{v: 3} }\n}\n",
    ] {
        let got = check_source(src);
        assert!(!got.is_empty(), "{src}");
        assert_eq!(fix_source("main.dif", src, false).0, src);
    }
}

#[test]
fn a_bracket_closed_by_another_kind_leaves_pub_alone() {
    for src in [
        "void main() {\n\tpub print(1)\n)\n",
        "void main() {\n\tpub print(1]\n}\n",
        "void main() {\n\tpub int x = [1)\n}\n",
    ] {
        pubs_are_left_alone(src);
    }
}

#[test]
fn pub_in_column_1_before_a_method_is_removed() {
    let method = "struct P {\n\tbool x\n}\n\nvoid P.m() {\n}\n\nvoid main() {\n}\n";
    misplaced(
        &method.replace("void P.m", "pub void P.m"),
        INNER,
        &[(5, 1)],
        method,
    );
}

#[test]
fn a_brace_missing_in_the_last_declaration_is_reported() {
    for decl in PUB_DECLS.iter().filter(|d| d.ends_with("}\n")) {
        let src = format!(
            "void main() {{\n}}\n\n{}",
            decl.strip_suffix("}\n").unwrap()
        );
        let (out, left, _) = fix_source("main.dif", &src, false);
        assert_eq!(out, src);
        assert!(
            !left.is_empty() && !left.iter().any(|d| d.code == "R16"),
            "{left:?}"
        );
    }
}

/// With every brace in place the `pub` in column 1 is reported, but never removed.
#[test]
fn a_top_level_pub_declaration_is_never_removed() {
    let src = main_of("pub const int N = 1\n\tprint(N)\n");
    let got = check_source(&src);
    assert_eq!(got.iter().map(|d| d.id).collect::<Vec<_>>(), [INNER.0]);
    assert!(got[0].fix.is_none());
    assert_eq!(fix_source("main.dif", &src, false).0, src);
}

#[test]
fn a_module_keeps_its_pubs_and_runs_once_the_brace_is_added() {
    let geo = "pub void show(int x) {\n\tif x > 0 {\n\t\tprint(x)\n}\n\npub struct Point {\n\tint x\n}\n\npub const int LIMIT = 3\n";
    let main =
        "use geo\n\nvoid main() {\n\tgeo.Point p = geo.Point{x: geo.LIMIT}\n\tgeo.show(p.x)\n}\n";
    let (fixed, _, applied) = fix_source("geo.dif", geo, false);
    assert_eq!((fixed.as_str(), applied), (geo, 0));
    let added = fixed.replace("}\n\npub struct", "}\n}\n\npub struct");
    let files = HashMap::from([("geo.dif".to_string(), added.into_bytes())]);
    let start = Start::single("main.dif", main.as_bytes());
    assert_eq!(
        dif::check_program(&start, &Memory(files), false).diags,
        vec![]
    );
}

#[test]
fn a_trailing_pub_in_a_parameter_list_is_the_only_message() {
    misplaced(
        "void f(int x, pub) {\n\tprint(x)\n}\n\nenum E {\n\tA(int x, pub)\n}\n\nvoid main() {\n}\n",
        INNER,
        &[(1, 15), (6, 11)],
        "void f(int x, ) {\n\tprint(x)\n}\n\nenum E {\n\tA(int x, )\n}\n\nvoid main() {\n}\n",
    );
}

#[test]
fn the_fix_removes_every_blank_behind_pub() {
    misplaced(
        "struct P {\n\tpub  int x\n\tpub \t int y\n}\n\nvoid main() {\n}\n",
        INNER,
        &[(2, 2), (3, 2)],
        "struct P {\n\tint x\n\tint y\n}\n\nvoid main() {\n}\n",
    );
}

#[test]
fn pub_in_the_middle_of_an_expression_stays_a_syntax_error() {
    let got = check_source(&main_of("\tint x = pub 1\n"));
    assert_eq!(got.iter().map(|d| d.code).collect::<Vec<_>>(), ["S1"]);
    assert!(got[0].fix.is_none());
}

#[test]
fn a_surplus_brace_behind_a_generic_method_with_pub_is_the_only_message() {
    let src = "struct B[T] {\n\tT x\n}\n\npub T B[T].get() {\n\treturn self.x\n}\n}\n\nvoid main() {\n}\n";
    let got: Vec<_> = check_source(src).iter().map(|d| d.id).collect();
    assert_eq!(got, ["S1.stray_rbrace"]);
}

/// The one diagnostic of `line` in front of an empty `main`; `dif fix` leaves the file alone.
fn only_of(line: &str) -> (&'static str, String) {
    let src = format!("{line}\n\n{}", main_of(""));
    let got = check_source(&src);
    assert_eq!(got.len(), 1, "{line}: {got:#?}");
    assert_eq!(fix_source("main.dif", &src, false).0, src, "{line}");
    assert_eq!(got[0].fix, None, "{line}");
    (got[0].id, got[0].hint.clone().unwrap_or_default())
}

#[test]
fn pub_before_a_mistyped_keyword_names_that_keyword() {
    for (typed, keyword, rest) in [
        ("cosnt", "const", "int N = 1"),
        ("typdef", "typedef", "int I"),
    ] {
        let want = ("R16.pub_target", format!("did you mean {keyword}?"));
        assert_eq!(only_of(&format!("pub {typed} {rest}")), want);
        let followed = format!("pub {keyword} {rest}\n\n{}", main_of(""));
        assert_eq!(check_source(&followed), [], "{followed}");
    }
}

#[test]
fn pub_before_a_word_that_is_no_mistyped_keyword_is_to_be_removed() {
    for line in ["pub foo", "pub int x = 1", "pub add(int a) {\n}"] {
        let want = ("R16.pub_target", "remove pub".to_string());
        assert_eq!(only_of(line), want);
    }
    // `Count` is as close to `const` as a typo, but it is a type of the file
    let src = "struct Count {}\n\npub Count x = Count{}\n\nvoid main() {\n}\n";
    let got = check_source(src);
    assert_eq!(got[0].hint.as_deref(), Some("remove pub"), "{got:#?}");
    let (id, hint) = only_of("pub strcut P {\n}");
    assert_eq!((id, hint.as_str()), ("S1.fn_needs_params", "strcut P() {"));
}
