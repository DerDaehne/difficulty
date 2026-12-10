//! A block after a call is not an argument (R26.block_argument): id, position, hint and the
//! fix to the function literal, applied by `dif fix` (spec §0.3a, R26).

use dif::diag::Diag;

const HEAD: &str =
    "void times(int n, void() body) {\n\tfor int i in range(n) {\n\t\tbody()\n\t}\n}\n\n";

fn one(src: &str) -> Diag {
    let ds = dif::check_source(src);
    assert_eq!(ds.len(), 1, "{src}\n{ds:#?}");
    ds.into_iter().next().unwrap()
}

fn fixed(src: &str) -> String {
    let (out, left, n) = dif::fix_source("main.dif", src, false);
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(n, 1);
    assert_eq!(dif::check_source(&out), vec![], "{out}");
    out
}

#[test]
fn statement() {
    let src = format!("{HEAD}void main() {{\n\ttimes(2) {{\n\t\tprint(\"hi\")\n\t}}\n}}\n");
    let d = one(&src);
    assert_eq!((d.id, d.pos.line, d.pos.col), ("R26.block_argument", 8, 11));
    assert_eq!(d.msg, "a block after a call is not an argument");
    assert_eq!(
        d.hint.as_deref(),
        Some("pass a function literal: times(2, void() { … })")
    );
    let want =
        format!("{HEAD}void main() {{\n\ttimes(2, void() {{\n\t\tprint(\"hi\")\n\t}})\n}}\n");
    assert_eq!(fixed(&src), want);
}

#[test]
fn expression_with_a_result_type() {
    let src = "enum E {\n\tBad\n}\n\nint!E retry(int n, int!E() body) {\n\treturn body()\n}\n\nint!E total() {\n\tint sum = 0\n\tsum += try retry(2) {\n\t\treturn 1\n\t}\n\treturn sum\n}\n";
    let d = one(src);
    assert_eq!(
        (d.id, d.pos.line, d.pos.col),
        ("R26.block_argument", 11, 22)
    );
    assert_eq!(
        d.hint.as_deref(),
        Some("pass a function literal: retry(2, int!E() { … })")
    );
    let out = fixed(src);
    assert!(
        out.contains("\tsum += try retry(2, int!E() {\n\t\treturn 1\n\t})\n"),
        "{out}"
    );
}

#[test]
fn call_without_arguments_has_no_comma() {
    let src = "void run(void() body) {\n\tbody()\n}\n\nvoid main() {\n\trun() {\n\t\tprint(\"hi\")\n\t}\n}\n";
    let d = one(src);
    assert_eq!((d.id, d.pos.line, d.pos.col), ("R26.block_argument", 6, 8));
    assert_eq!(
        d.hint.as_deref(),
        Some("pass a function literal: run(void() { … })")
    );
    let out = fixed(src);
    assert!(
        out.contains("\trun(void() {\n\t\tprint(\"hi\")\n\t})\n"),
        "{out}"
    );
}

#[test]
fn a_method_takes_the_literal_too() {
    let src = "struct S {\n\tint n\n}\n\nvoid S.each(S s, void() f) {\n\tf()\n}\n\nvoid main() {\n\tS s = S{n: 1}\n\ts.each(s) {\n\t\tprint(1)\n\t}\n}\n";
    let ds = dif::check_source(src);
    assert_eq!(ds.len(), 1, "{ds:#?}");
    assert_eq!(ds[0].id, "R26.block_argument");
    let f = ds[0].fix.as_ref().expect("a fix");
    assert!(f.text.starts_with(", void() {"), "{f:?}");
}

#[test]
fn no_fix_when_the_type_is_unknown() {
    // the last parameter is not a function without parameters
    let src = "void show(int n, int m) {\n\tprint(n + m)\n}\n\nvoid main() {\n\tshow(1) {\n\t\tprint(2)\n\t}\n}\n";
    let d = one(src);
    assert_eq!((d.id, d.pos.line, d.pos.col), ("R26.block_argument", 6, 10));
    assert!(d.fix.is_none());
    assert!(d.hint.is_some());
    // the callee does not exist: its own error comes with it, the block gets no fix
    let src = "void main() {\n\tnothing(1) {\n\t\tprint(2)\n\t}\n}\n";
    let ds = dif::check_source(src);
    let block: Vec<_> = ds.iter().filter(|d| d.id == "R26.block_argument").collect();
    assert_eq!(block.len(), 1, "{ds:#?}");
    assert!(block[0].fix.is_none());
}

#[test]
fn name_of_a_type_is_a_literal_name_of_a_function_is_not() {
    let ok = "struct P {\n\tint x\n}\n\nP make(P() f) {\n\treturn f()\n}\n\nvoid main() {\n\tP p = make(P() { return P{x: 1} })\n\tprint(p.x)\n}\n";
    assert_eq!(dif::check_source(ok), vec![]);
    let src =
        "void run(void() body) {\n\tbody()\n}\n\nvoid main() {\n\trun() {\n\t\tprint(1)\n\t}\n}\n";
    assert_eq!(one(src).id, "R26.block_argument");
}

#[test]
fn a_literal_inside_the_parentheses_of_a_header_is_fine() {
    let src = "int apply(int n, int(int) f) {\n\treturn f(n)\n}\n\nvoid main() {\n\tif apply(3, int(int v) { return v * 2 }) == 6 {\n\t\tprint(1)\n\t}\n}\n";
    assert_eq!(dif::check_source(src), vec![]);
}

#[test]
fn removed_ids_are_gone() {
    let spec =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/spec.md")).unwrap();
    for id in [
        "R26.block_not_accepted",
        "R3.block_next_line",
        "S1.after_block",
    ] {
        assert!(!spec.contains(id), "{id}");
    }
}

#[test]
fn a_block_that_breaks_the_argument_count_is_the_one_message() {
    let src =
        "void show(int n) {\n\tprint(n)\n}\n\nvoid main() {\n\tshow(1) {\n\t\tprint(2)\n\t}\n}\n";
    let d = one(src);
    assert_eq!((d.id, d.pos.line, d.pos.col), ("R26.block_argument", 6, 10));
    assert!(d.fix.is_none());
}

#[test]
fn no_fix_for_a_function_type_with_parameters() {
    let src =
        "void each(void(int) f) {\n\tf(1)\n}\n\nvoid main() {\n\teach() {\n\t\tprint(2)\n\t}\n}\n";
    let d = one(src);
    assert_eq!((d.id, d.pos.line, d.pos.col), ("R26.block_argument", 6, 9));
    assert!(d.fix.is_none());
}

#[test]
fn trailing_comma_gets_no_second_comma() {
    let src = "void times(int n, void() body) {\n\tbody()\n}\n\nvoid main() {\n\ttimes(2,) {\n\t\tprint(1)\n\t}\n}\n";
    let out = fixed(src);
    assert!(
        out.contains("\ttimes(2, void() {\n\t\tprint(1)\n\t})\n"),
        "{out}"
    );
}
