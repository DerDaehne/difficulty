//! `pub` stands only before a top-level declaration (R16): one message per misplaced word,
//! whose fix removes it and leaves everything else.

use std::collections::HashMap;

use dif::{check_source, fix_source, Memory, Start};

const INNER: (&str, &str, &str) = (
    "R16.pub_inner",
    "`pub` goes only before a top-level declaration",
    "fields and methods of a pub type are visible; remove pub",
);
const TARGET: (&str, &str, &str) = (
    "R16.pub_target",
    "`pub` goes before a struct, enum, function, const or typedef",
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
            (d.id.to_string(), d.msg.clone(), hint, place)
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
    misplaced(
        "void main() {\n}\npub",
        TARGET,
        &[(3, 1)],
        "void main() {\n}\n",
    );
    misplaced(
        "pub\nstruct P {\n}\n\nvoid main() {\n}\n",
        TARGET,
        &[(1, 1)],
        "\nstruct P {\n}\n\nvoid main() {\n}\n",
    );
}

/// The `pub` is one message; what is wrong without it is reported once it is gone.
#[test]
fn pub_before_a_broken_top_level_line_reports_only_the_pub_first() {
    for (rest, after) in [
        ("int x = 1\n", "R4.var_outside_fn"),
        ("print(1)\n", "R1.stmt_outside_fn"),
        ("extern \"x.h\"\n", "R1.stmt_outside_fn"),
    ] {
        let got: Vec<_> = check_source(&format!("pub {rest}"))
            .iter()
            .map(|d| d.id)
            .collect();
        assert_eq!(got, [TARGET.0], "{rest}");
        let (out, left, _) = fix_source("main.dif", &format!("pub {rest}"), false);
        assert_eq!(out, rest);
        assert_eq!(left.iter().map(|d| d.id).collect::<Vec<_>>(), [after]);
    }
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
fn pub_before_a_function_behind_an_unclosed_block_reports_the_block() {
    let src = "void main() {\n\tprint(1)\n\npub int f() {\n\treturn 1\n}\n";
    let got: Vec<_> = check_source(src).iter().map(|d| d.id).collect();
    assert_eq!(got, ["S1.block_unclosed"]);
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
fn pub_before_a_declaration_inside_a_block_is_the_only_message() {
    let src = main_of("\tpub struct Q {\n\t}\n");
    let got: Vec<_> = check_source(&src).iter().map(|d| d.id).collect();
    assert_eq!(got, [INNER.0]);
}
