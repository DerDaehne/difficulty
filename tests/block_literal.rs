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
    // the block fills no slot: the second argument is missing
    block_and_count(src, "R8.arg_count", "`show` takes 2 arguments, found 1");
    let d = dif::check_source(src)
        .into_iter()
        .find(|d| d.id == "R26.block_argument")
        .unwrap();
    assert_eq!((d.pos.line, d.pos.col), (6, 10));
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

// ---- every way to call something reports the block once ----

const BODY: &str = "{\n\t\tprint(777)\n\t}";

/// Messages that only exist because the block is counted as an argument.
const FOLLOW_UPS: [&str; 6] = [
    "R8.arg_count",
    "R8.variant_arity",
    "R8.variant_no_values",
    "R25.positional_default",
    "R25.name_after_position",
    "R27.type_arg_missing",
];

/// The diagnostics of `src`: exactly one `R26.block_argument`, and no message that is about the
/// argument count or the type arguments the block spoils, or that shows the block as argument.
fn block_once(src: &str) -> Vec<Diag> {
    let ds = dif::check_source(src);
    let blocks = ds.iter().filter(|d| d.id == "R26.block_argument").count();
    assert_eq!(blocks, 1, "{src}\n{ds:#?}");
    for d in &ds {
        assert!(!FOLLOW_UPS.contains(&d.id), "{ds:#?}");
        let shown = format!("{:?}{:?}", d.hint, d.fix.as_ref().map(|f| &f.text));
        let own_fix = d.id == "R26.block_argument";
        assert!(own_fix || !shown.contains("777"), "{ds:#?}");
        assert!(!shown.contains("({"), "{ds:#?}");
    }
    ds
}

fn alone(src: &str) -> Diag {
    let ds = block_once(src);
    assert_eq!(ds.len(), 1, "{src}\n{ds:#?}");
    let d = ds.into_iter().next().unwrap();
    assert_eq!(d.msg, "a block after a call is not an argument");
    assert_eq!(
        d.hint.as_deref(),
        Some("pass a function literal: R(T x) { … }")
    );
    assert!(d.fix.is_none());
    d
}

#[test]
fn builtin_print() {
    let src = format!("void main() {{\n\tprint(\"x\") {BODY}\n}}\n");
    assert_eq!((alone(&src).pos.line, alone(&src).pos.col), (2, 13));
}

#[test]
fn builtin_assert_and_expect() {
    alone(&format!("void main() {{\n\tassert(true) {BODY}\n}}\n"));
    alone(&format!(
        "test \"t\" {{\n\texpect(true) {BODY}\n}}\n\nvoid main() {{\n}}\n"
    ));
}

#[test]
fn builtin_repeat() {
    alone(&format!(
        "void main() {{\n\t[]int xs = repeat(0, 3) {BODY}\n}}\n"
    ));
}

#[test]
fn conversion() {
    alone(&format!(
        "void main() {{\n\tint n = int(\"3\") {BODY}\n}}\n"
    ));
}

#[test]
fn struct_constructor() {
    let src = format!("struct P {{\n\tint x\n}}\n\nvoid main() {{\n\tP p = P(1) {BODY}\n}}\n");
    alone(&src);
}

#[test]
fn enum_variant() {
    let e = "enum E {\n\tA(int x)\n\tB\n}\n\n";
    alone(&format!("{e}void main() {{\n\tE v = E.A(1) {BODY}\n}}\n"));
}

#[test]
fn builtin_method() {
    alone(&format!(
        "void main() {{\n\tint n = \"ab\".len() {BODY}\n}}\n"
    ));
    alone(&format!(
        "void main() {{\n\t[]int xs = []\n\txs.push(1) {BODY}\n}}\n"
    ));
}

#[test]
fn function_written_as_a_method() {
    let src = format!("void main() {{\n\tint n = len(\"ab\") {BODY}\n}}\n");
    let ds = block_once(&src);
    assert_eq!(ds.len(), 2, "{ds:#?}");
    let hint = ds[0].hint.as_deref().unwrap();
    assert_eq!(hint, "`len` is a method: (\"ab\").len()");
    assert!(ds[0].fix.is_none(), "{ds:#?}");
}

#[test]
fn generic_function() {
    let g = "T apply[T](T() f) {\n\treturn f()\n}\n\n";
    alone(&format!(
        "{g}void main() {{\n\tint n = apply() {BODY}\n}}\n"
    ));
}

#[test]
fn generic_function_with_type_arguments_that_the_arguments_tell() {
    // the type argument is a message of its own; its hint does not carry the block over
    let p = "T pick[T](T a, T b) {\n\treturn a\n}\n\n";
    let ds = block_once(&format!(
        "{p}void main() {{\n\tint n = pick[int](1, 2) {BODY}\n}}\n"
    ));
    let ids: Vec<_> = ds.iter().map(|d| d.id).collect();
    assert_eq!(ids, ["R27.type_arg_inferred", "R26.block_argument"]);
    assert_eq!(ds[0].hint.as_deref(), Some("pick(1, 2)"));
}

#[test]
fn generic_function_with_the_literal_it_wants() {
    let src = format!(
        "T apply[T](T x, T() f) {{\n\treturn f()\n}}\n\nvoid main() {{\n\tint n = apply(1) {BODY}\n}}\n"
    );
    let d = one(&src);
    assert_eq!(
        d.hint.as_deref(),
        Some("pass a function literal: apply(1, int() { … })")
    );
}

#[test]
fn module_function() {
    alone(&format!(
        "use std.io\n\nvoid main() {{\n\tstr s = try io.read_file(\"a\") {BODY}\n}}\n"
    ));
    alone(&format!(
        "use std.io\n\nvoid main() {{\n\tio.eprint(\"a\") {BODY}\n}}\n"
    ));
    alone(&format!(
        "use std.os\n\nvoid main() {{\n\tos.exit(1) {BODY}\n}}\n"
    ));
}

#[test]
fn function_with_a_default() {
    let src = format!(
        "void f(int a, int b = 2) {{\n\tprint(a + b)\n}}\n\nvoid main() {{\n\tf(1) {BODY}\n}}\n"
    );
    let ds = block_once(&src);
    assert!(
        ds.iter().all(|d| d.id != "R25.positional_default"),
        "{ds:#?}"
    );
}

#[test]
fn function_value_and_field() {
    alone(&format!(
        "void run(void(int) f) {{\n\tf(1) {BODY}\n}}\n\nvoid main() {{\n}}\n"
    ));
    alone(&format!(
        "struct S {{\n\tvoid() f\n}}\n\nvoid main() {{\n\tS s = S{{f: void() {{ print(1) }}}}\n\ts.f() {BODY}\n}}\n"
    ));
}

#[test]
fn callee_that_is_no_function() {
    let ds = block_once(&format!(
        "const int K = 1\n\nvoid main() {{\n\tK() {BODY}\n}}\n"
    ));
    assert_eq!(ds.len(), 2, "{ds:#?}");
    let ds = block_once(&format!("void main() {{\n\tint k = 1\n\tk() {BODY}\n}}\n"));
    assert_eq!(ds.len(), 2, "{ds:#?}");
    let ds = block_once(&format!(
        "struct S {{\n\tint n\n}}\n\nvoid main() {{\n\tS s = S{{n: 1}}\n\ts.zap() {BODY}\n}}\n"
    ));
    assert_eq!(ds.len(), 2, "{ds:#?}");
}

#[test]
fn name_of_a_generic_function_with_type_arguments() {
    let src = format!(
        "T apply[T](T() f) {{\n\treturn f()\n}}\n\nvoid main() {{\n\tint n = apply[int]() {BODY}\n}}\n"
    );
    // the block is the last argument: the fix writes the literal after the type arguments
    let d = alone_fix(&src);
    assert_eq!((d.pos.line, d.pos.col), (6, 23));
    assert_eq!(
        d.hint.as_deref(),
        Some("pass a function literal: apply[int](int() { … })")
    );
}

// ---- details of the fix and of what is no block ----

#[test]
fn name_of_a_type_is_a_literal_in_a_value_position_too() {
    let src = "struct P {\n\tint x\n}\n\nvoid main() {\n\tP() f = P() {\n\t\treturn P{x: 1}\n\t}\n\tprint(f().x)\n}\n";
    assert_eq!(dif::check_source(src), vec![]);
}

#[test]
fn a_tab_between_the_parenthesis_and_the_block_goes_away() {
    let src = format!("{HEAD}void main() {{\n\ttimes(2)\t{{\n\t\tprint(1)\n\t}}\n}}\n");
    let want = format!("{HEAD}void main() {{\n\ttimes(2, void() {{\n\t\tprint(1)\n\t}})\n}}\n");
    assert_eq!(fixed(&src), want);
}

#[test]
fn hint_of_a_call_over_several_lines_names_the_callee() {
    let src = format!("{HEAD}void main() {{\n\ttimes(\n\t\t2\n\t) {{\n\t\tprint(1)\n\t}}\n}}\n");
    assert_eq!(
        one(&src).hint.as_deref(),
        Some("pass a function literal: times(…, void() { … })")
    );
    fixed(&src);
}

#[test]
fn a_brace_on_the_next_line_is_no_argument() {
    // inside parentheses there is no line end between the `)` and the `{`
    for call in ["times(2)", "print(len(\"ab\")"] {
        let src = format!("{HEAD}void main() {{\n\t{call}\n\t{{\n\t\tprint(1)\n\t}})\n}}\n");
        let ds = dif::check_source(&src);
        assert!(ds.iter().all(|d| d.id != "R26.block_argument"), "{ds:#?}");
        assert!(ds[0].id.starts_with("S1."), "{ds:#?}");
    }
}

#[test]
fn closing_parenthesis_on_its_own_line_after_a_trailing_comma() {
    let src = format!("{HEAD}void main() {{\n\ttimes(\n\t\t2,\n\t) {{\n\t\tprint(1)\n\t}}\n}}\n");
    assert_eq!(
        one(&src).hint.as_deref(),
        Some("pass a function literal: times(…, void() { … })")
    );
    let want =
        format!("{HEAD}void main() {{\n\ttimes(\n\t\t2,\n\tvoid() {{\n\t\tprint(1)\n\t}})\n}}\n");
    assert_eq!(fixed(&src), want);
}

#[test]
fn trailing_comma_and_a_space_before_the_parenthesis() {
    let src = format!("{HEAD}void main() {{\n\ttimes(2, ) {{\n\t\tprint(1)\n\t}}\n}}\n");
    assert_eq!(
        one(&src).hint.as_deref(),
        Some("pass a function literal: times(2, void() { … })")
    );
    let want = format!("{HEAD}void main() {{\n\ttimes(2, void() {{\n\t\tprint(1)\n\t}})\n}}\n");
    assert_eq!(fixed(&src), want);
}

#[test]
fn block_after_a_named_argument() {
    let src = format!(
        "void f(int a, void() g, int b = 2) {{\n\tg()\n}}\n\nvoid main() {{\n\tf(1, b: 3) {BODY}\n}}\n"
    );
    alone(&src);
}

#[test]
fn name_of_a_generic_function_with_type_arguments_as_an_argument() {
    let src = format!(
        "T apply[T](T() f) {{\n\treturn f()\n}}\n\nvoid show(int() f) {{\n\tprint(f())\n}}\n\nvoid main() {{\n\tshow(apply[int]() {BODY})\n}}\n"
    );
    // the call has the type `int`, which `show` does not take: its own message
    let ds = block_once(&src);
    let ids: Vec<_> = ds.iter().map(|d| d.id).collect();
    assert_eq!(ids, ["R8.type_mismatch", "R26.block_argument"]);
    let d = &ds[1];
    assert_eq!((d.pos.line, d.pos.col), (10, 20));
    assert!(d.fix.is_some());
}

#[test]
fn name_of_a_generic_type_with_type_arguments_is_a_literal() {
    let src = "struct Box[T] {\n\tT v\n}\n\nvoid main() {\n\tBox[int]() f = Box[int]() {\n\t\treturn Box{v: 1}\n\t}\n\tprint(f().v)\n}\n";
    assert_eq!(dif::check_source(src), vec![]);
}

#[test]
fn the_body_of_a_block_is_not_checked() {
    let body = "{\n\t\tnothing_here()\n\t}";
    alone(&format!(
        "void main() {{\n\t[]int xs = repeat(0, 3) {body}\n}}\n"
    ));
    let src = format!("{HEAD}void main() {{\n\ttimes(2) {body}\n}}\n");
    assert_eq!(one(&src).id, "R26.block_argument");
}

// ---- a block hides only the messages it causes: a wrong count without it is reported too ----

/// `src` gives exactly one `R26.block_argument` and the one count message `(id, msg)`, which
/// counts the arguments without the block.
fn block_and_count(src: &str, id: &str, msg: &str) {
    let ds = dif::check_source(src);
    let ids: Vec<_> = ds.iter().map(|d| d.id).collect();
    assert_eq!(ds.len(), 2, "{src}\n{ds:#?}");
    assert_eq!(ids.iter().filter(|i| **i == id).count(), 1, "{ids:?}");
    assert_eq!(ids.iter().filter(|i| i.starts_with("R26")).count(), 1);
    let d = ds.iter().find(|d| d.id == id).unwrap();
    assert_eq!(d.msg, msg, "{src}");
    let shown = format!("{:?}{:?}", d.hint, d.fix.as_ref().map(|f| &f.text));
    assert!(!shown.contains("777"), "{ds:#?}");
}

#[test]
fn user_function_with_a_wrong_count_and_a_block() {
    let f = "void show(int n) {\n\tprint(n)\n}\n\n";
    let call = |args| format!("{f}void main() {{\n\tshow({args}) {BODY}\n}}\n");
    block_and_count(
        &call("1, 2"),
        "R8.arg_count",
        "`show` takes 1 argument, found 2",
    );
    // the block is no argument, so the slot it would fill stays empty
    block_and_count(
        &call("1, 2, 3"),
        "R8.arg_count",
        "`show` takes 1 argument, found 3",
    );
    // a right count without the block: the block is the one message
    alone(&call("1"));
}

#[test]
fn builtin_with_a_wrong_count_and_a_block() {
    let m = |body| format!("void main() {{\n\t{body} {BODY}\n}}\n");
    block_and_count(
        &m("print(\"x\", \"y\")"),
        "R8.arg_count",
        "`print` takes 1 argument, found 2",
    );
    block_and_count(
        &m("assert(true, true)"),
        "R8.arg_count",
        "`assert` takes 1 argument, found 2",
    );
    block_and_count(
        &m("[]int xs = repeat(0, 3, 4)"),
        "R8.arg_count",
        "`repeat` takes 2 arguments, found 3",
    );
    block_and_count(
        &m("int n = int(\"1\", \"2\")"),
        "R8.arg_count",
        "`int` takes 1 argument, found 2",
    );
    let e = "test \"t\" {\n\texpect(true, true) ";
    block_and_count(
        &format!("{e}{BODY}\n}}\n\nvoid main() {{\n}}\n"),
        "R8.arg_count",
        "`expect` takes 1 argument, found 2",
    );
}

#[test]
fn method_and_module_function_with_a_wrong_count_and_a_block() {
    block_and_count(
        &format!("void main() {{\n\t[]int xs = []\n\txs.push(1, 2) {BODY}\n}}\n"),
        "R8.arg_count",
        "`push` takes 1 argument, found 2",
    );
    block_and_count(
        &format!("use std.os\n\nvoid main() {{\n\tos.exit(1, 2) {BODY}\n}}\n"),
        "R8.arg_count",
        "`os.exit` takes 1 argument, found 2",
    );
    block_and_count(
        &format!("use std.io\n\nvoid main() {{\n\tio.eprint(\"a\", \"b\") {BODY}\n}}\n"),
        "R8.arg_count",
        "`io.eprint` takes 1 argument, found 2",
    );
}

#[test]
fn function_value_with_a_wrong_count_and_a_block() {
    block_and_count(
        &format!("void run(void(int) f) {{\n\tf(1, 2) {BODY}\n}}\n\nvoid main() {{\n}}\n"),
        "R8.arg_count",
        "`f` takes 1 argument, found 2",
    );
}

#[test]
fn function_with_a_default_with_a_wrong_count_and_a_block() {
    let f = "void f(int a, int b = 2) {\n\tprint(a + b)\n}\n\n";
    block_and_count(
        &format!("{f}void main() {{\n\tf(1, 2, 3) {BODY}\n}}\n"),
        "R8.arg_count",
        "`f` takes 1 argument, found 3",
    );
    alone(&format!("{f}void main() {{\n\tf(1, 2) {BODY}\n}}\n"));
}

#[test]
fn variant_with_a_wrong_count_and_a_block() {
    let e = "enum E {\n\tA(int n)\n\tB\n}\n\n";
    let call = |c| format!("{e}void main() {{\n\tE v = {c} {BODY}\n}}\n");
    // `E.B()` is wrong with or without the block
    block_and_count(
        &call("E.B()"),
        "R8.variant_no_values",
        "`E.B` has no values; write E.B",
    );
    block_and_count(
        &call("E.B(1)"),
        "R8.variant_no_values",
        "`E.B` has no values; write E.B",
    );
    block_and_count(
        &call("E.A(1, 2)"),
        "R8.variant_arity",
        "`E.A` takes 1 values, found 2",
    );
}

#[test]
fn constructor_generic_function_and_method_with_a_wrong_count_and_a_block() {
    block_and_count(
        &format!("struct P {{\n\tint x\n}}\n\nvoid main() {{\n\tP p = P(1, 2) {BODY}\n}}\n"),
        "R8.arg_count",
        "`P` takes 1 argument, found 2",
    );
    block_and_count(
        &format!(
            "T pick[T](T a) {{\n\treturn a\n}}\n\nvoid main() {{\n\tint n = pick(1, 2) {BODY}\n}}\n"
        ),
        "R8.arg_count",
        "`pick` takes 1 argument, found 2",
    );
    block_and_count(
        &format!(
            "struct P {{\n\tint x\n}}\n\nint P.get(int k) {{\n\treturn self.x + k\n}}\n\nvoid main() {{\n\tP p = P{{x: 1}}\n\tint n = p.get(1, 2) {BODY}\n}}\n"
        ),
        "R8.arg_count",
        "`P.get` takes 1 argument, found 2",
    );
}

// ---- a block does not fill the slot of a missing argument ----

#[test]
fn block_in_the_place_of_the_only_argument() {
    let f = "void show(int n) {\n\tprint(n)\n}\n\n";
    block_and_count(
        &format!("{f}void main() {{\n\tshow() {BODY}\n}}\n"),
        "R8.arg_count",
        "`show` takes 1 argument, found 0",
    );
    let m = |body| format!("void main() {{\n\t{body} {BODY}\n}}\n");
    block_and_count(
        &m("print()"),
        "R8.arg_count",
        "`print` takes 1 argument, found 0",
    );
    block_and_count(
        &m("assert()"),
        "R8.arg_count",
        "`assert` takes 1 argument, found 0",
    );
    block_and_count(
        &m("[]int xs = repeat(0)"),
        "R8.arg_count",
        "`repeat` takes 2 arguments, found 1",
    );
    let e = "test \"t\" {\n\texpect() ";
    block_and_count(
        &format!("{e}{BODY}\n}}\n\nvoid main() {{\n}}\n"),
        "R8.arg_count",
        "`expect` takes 1 argument, found 0",
    );
}

#[test]
fn block_in_the_place_of_a_missing_argument_on_every_call_path() {
    block_and_count(
        &format!("void main() {{\n\t[]int xs = []\n\txs.push() {BODY}\n}}\n"),
        "R8.arg_count",
        "`push` takes 1 argument, found 0",
    );
    block_and_count(
        &format!("use std.io\n\nvoid main() {{\n\tio.write_lines(\"a\") {BODY}\n}}\n"),
        "R8.arg_count",
        "`io.write_lines` takes 2 arguments, found 1",
    );
    block_and_count(
        &format!("void run(void(int) f) {{\n\tf() {BODY}\n}}\n\nvoid main() {{\n}}\n"),
        "R8.arg_count",
        "`f` takes 1 argument, found 0",
    );
    block_and_count(
        &format!(
            "T pick[T](T a) {{\n\treturn a\n}}\n\nvoid main() {{\n\tint n = pick() {BODY}\n}}\n"
        ),
        "R8.arg_count",
        "`pick` takes 1 argument, found 0",
    );
    block_and_count(
        &format!(
            "struct P {{\n\tint x\n}}\n\nint P.get(int k) {{\n\treturn self.x + k\n}}\n\nvoid main() {{\n\tP p = P{{x: 1}}\n\tint n = p.get() {BODY}\n}}\n"
        ),
        "R8.arg_count",
        "`P.get` takes 1 argument, found 0",
    );
    let f = "void f(int a, int b = 2) {\n\tprint(a + b)\n}\n\n";
    block_and_count(
        &format!("{f}void main() {{\n\tf() {BODY}\n}}\n"),
        "R8.arg_count",
        "`f` takes 1 argument, found 0",
    );
}

#[test]
fn variant_with_a_block_in_the_place_of_its_value() {
    let e = "enum E {\n\tA(int n)\n\tB\n}\n\n";
    block_and_count(
        &format!("{e}void main() {{\n\tE v = E.A() {BODY}\n}}\n"),
        "R8.variant_arity",
        "`E.A` takes 1 values, found 0",
    );
}

#[test]
fn block_that_fits_the_last_parameter_is_the_one_message_with_its_fix() {
    // a function type without parameters: the literal the fix writes makes the count right
    let src = format!("{HEAD}void main() {{\n\ttimes(2) {BODY}\n}}\n");
    let d = alone_fix(&src);
    assert_eq!(
        d.hint.as_deref(),
        Some("pass a function literal: times(2, void() { … })")
    );
    // the count is still wrong without the literal
    block_and_count(
        &format!("{HEAD}void main() {{\n\ttimes() {BODY}\n}}\n"),
        "R8.arg_count",
        "`times` takes 2 arguments, found 0",
    );
    // a function type with parameters takes a literal too, but the fix cannot write it
    let src = format!(
        "void each(int n, void(int) body) {{\n\tbody(n)\n}}\n\nvoid main() {{\n\teach(2) {BODY}\n}}\n"
    );
    assert!(alone(&src).fix.is_none());
}

fn alone_fix(src: &str) -> Diag {
    let ds = block_once(src);
    assert_eq!(ds.len(), 1, "{src}\n{ds:#?}");
    let d = ds.into_iter().next().unwrap();
    assert!(d.fix.is_some(), "{d:#?}");
    d
}

#[test]
fn generic_function_with_a_block_in_the_place_of_a_missing_argument() {
    block_and_count(
        &format!(
            "T pick[T](T a, T b) {{\n\treturn a\n}}\n\nvoid main() {{\n\tint n = pick(1) {BODY}\n}}\n"
        ),
        "R8.arg_count",
        "`pick` takes 2 arguments, found 1",
    );
}

// ---- `Name() {` is a literal or a call with a block: plain, dotted and generic names ----

#[test]
fn module_function_without_arguments_and_a_block() {
    block_and_count(
        &format!("use std.os\n\nvoid main() {{\n\tos.exit() {BODY}\n}}\n"),
        "R8.arg_count",
        "`os.exit` takes 1 argument, found 0",
    );
    block_and_count(
        &format!("use std.io\n\nvoid main() {{\n\tio.eprint() {BODY}\n}}\n"),
        "R8.arg_count",
        "`io.eprint` takes 1 argument, found 0",
    );
    block_and_count(
        &format!("use std.io\n\nvoid main() {{\n\tstr s = try io.read_file() {BODY}\n}}\n"),
        "R8.arg_count",
        "`io.read_file` takes 1 argument, found 0",
    );
    // the count is right without the block: the block is the one message
    alone(&format!(
        "use std.os\n\nvoid main() {{\n\t[]str a = os.args() {BODY}\n}}\n"
    ));
}

#[test]
fn module_type_with_a_body_is_still_a_literal() {
    let src = "use std.io\n\nvoid main() {\n\tio.IoErr() f = io.IoErr() {\n\t\treturn io.IoErr.NotFound(\"x\")\n\t}\n\tprint(\"a\")\n}\n";
    let ds = dif::check_source(src);
    assert!(
        ds.iter().all(|d| !d.id.starts_with("R26")),
        "{src}\n{ds:#?}"
    );
}

#[test]
fn generic_function_with_type_arguments_and_a_wrong_count() {
    let p = "T pick[T](T a) {\n\treturn a\n}\n\n";
    block_and_count(
        &format!("{p}void main() {{\n\tint n = pick[int]() {BODY}\n}}\n"),
        "R8.arg_count",
        "`pick` takes 1 argument, found 0",
    );
}
