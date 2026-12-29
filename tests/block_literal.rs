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

/// The block becomes a literal. One with a return type gets it written, and the next round
/// removes it again.
fn fixed(src: &str) -> String {
    let (out, left, n) = dif::fix_source("main.dif", src, false);
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(n, 1 + usize::from(src.contains("int!E()")));
    assert_eq!(dif::check_source(&out), vec![], "{out}");
    out
}

#[test]
fn statement() {
    let src = format!("{HEAD}void main() {{\n\ttimes(2) {{\n\t\tprint(\"hi\")\n\t}}\n}}\n");
    let d = one(&src);
    assert_eq!((d.id, d.pos.line, d.pos.col), ("R26.block_argument", 8, 11));
    assert_eq!(
        d.msg,
        "the block after the call of `times` is not an argument"
    );
    assert_eq!(
        d.hint.as_deref(),
        Some("pass a function literal: times(2, () { … })")
    );
    let want = format!("{HEAD}void main() {{\n\ttimes(2, () {{\n\t\tprint(\"hi\")\n\t}})\n}}\n");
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
        out.contains("\tsum += try retry(2, () {\n\t\treturn 1\n\t})\n"),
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
        Some("pass a function literal: run(() { … })")
    );
    let out = fixed(src);
    assert!(
        out.contains("\trun(() {\n\t\tprint(\"hi\")\n\t})\n"),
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
    assert!(f.text.starts_with(", () {"), "{f:?}");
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
        out.contains("\ttimes(2, () {\n\t\tprint(1)\n\t})\n"),
        "{out}"
    );
}

// ---- a call with a block gives the messages of the same call without it, and R26 once ----

const BODY: &str = "{\n\t\tprint(777)\n\t}";

const NO_FIX: &str = "pass a function literal: R(T x) { … }";

/// What a block after a call changes besides the one `R26.block_argument` (spec R26).
#[derive(Clone, Copy)]
enum Block {
    /// Nothing: the other messages are exactly those of the call without the block, and the
    /// block has no fix.
    Same,
    /// The call lacks just its last parameter, which has a function type: the literal for the
    /// block fills it. The other messages have these ids; the hint of the fix, if there is one.
    Fills(&'static [&'static str], Option<&'static str>),
    /// `Name() { … }` of a type is a function literal, not a call: no `R26`.
    Literal,
}
use Block::*;

/// A kind of callee: declarations (`\tGO` marks where the call goes if not in `main`), lines in
/// `main` before the call, the call with `{A}` for its arguments, then the arguments for the
/// right count, too many and too few, the last with what the block changes there.
type Row = (
    &'static str,
    &'static str,
    Option<&'static str>,
    &'static str,
    Option<&'static str>,
    Option<&'static str>,
    Option<(&'static str, Block)>,
);

const SHOW: &str = "void show(int n) {\n\tprint(n)\n}\n\n";
const GET: &str = "struct P {\n\tint x\n}\n\nint P.get(int k) {\n\treturn self.x + k\n}\n\n";
const P: &str = "struct P {\n\tint x\n}\n\n";
const E: &str = "enum E {\n\tA(int n)\n\tB\n}\n\n";
const PICK: &str = "T pick[T](T a) {\n\treturn a\n}\n\n";
const PICK2: &str = "T pick[T](T a, T b) {\n\treturn a\n}\n\n";
const TWO: &str = "void f(int a, int b) {\n\tprint(a + b)\n}\n\n";
const TIMES: &str = "void times(int n, void() body) {\n\tbody()\n}\n\n";
const APPLY: &str = "T apply[T](T() f) {\n\treturn f()\n}\n\n";
const XS: &str = "\t[]int xs = []\n";

#[rustfmt::skip]
const ROWS: &[Row] = &[
    // callee kinds
    ("user function", SHOW, Some(""), "show({A})", Some("1"), Some("1, 2"), Some(("", Same))),
    ("method", GET, Some("\tP p = P{x: 1}\n"), "int r = p.get({A})", Some("1"), Some("1, 2"), Some(("", Same))),
    ("print", "", Some(""), "print({A})", Some("1"), Some("1, 2"), Some(("", Same))),
    ("assert", "", Some(""), "assert({A})", Some("true"), Some("true, true"), Some(("", Same))),
    ("expect", "test \"t\" {\n\tGO\n}\n\n", None, "expect({A})", Some("true"), Some("true, true"), Some(("", Same))),
    ("repeat", "", Some(""), "[]int xs = repeat({A})", Some("0, 3"), Some("0, 3, 4"), Some(("0", Same))),
    ("conversion", "", Some(""), "int r = int({A})", Some("\"3\""), Some("\"3\", \"4\""), Some(("", Literal))),
    ("conversion to str", "", Some(""), "str r = str({A})", Some("3"), Some("3, 4"), Some(("", Literal))),
    ("struct constructor", P, Some(""), "P r = P({A})", Some("1"), Some("1, 2"), Some(("", Literal))),
    ("variant with values", E, Some(""), "E r = E.A({A})", Some("1"), Some("1, 2"), Some(("", Same))),
    ("variant without values", E, Some(""), "E r = E.B({A})", None, Some("1"), Some(("", Same))),
    ("builtin method", "", Some(XS), "bool b = xs.contains({A})", Some("1"), Some("1, 2"), Some(("", Same))),
    ("builtin method that changes", "", Some(XS), "xs.push({A})", Some("1"), Some("1, 2"), Some(("", Same))),
    ("function without effect", "void nop() {\n}\n\n", Some(""), "nop({A})", Some(""), Some("1"), None),
    ("builtin method of a str", "", Some(""), "int r = \"ab\".len({A})", Some(""), Some("1"), None),
    ("builtin method with a function", "", Some(XS), "bool b = xs.any({A})", Some("bool(int x) { return x > 0 }"), Some("bool(int x) { return x > 0 }, 1"), Some(("", Fills(&[], None)))),
    ("builtin map", "", Some(XS), "[]int ys = xs.map({A})", Some("int(int x) { return x }"), Some("int(int x) { return x }, 1"), Some(("", Fills(&[], None)))),
    ("builtin filter", "", Some(XS), "[]int ys = xs.filter({A})", Some("bool(int x) { return x > 0 }"), Some("bool(int x) { return x > 0 }, 1"), Some(("", Fills(&[], None)))),
    ("expect_panic", "test \"t\" {\n\tGO\n}\n\n", None, "expect_panic({A})", Some("\"boom\", void() {}"), Some("\"boom\", void() {}, 1"), Some(("\"boom\"", Fills(&[], Some("pass a function literal: expect_panic(\"boom\", () { … })"))))),
    ("expect_panic without arguments", "test \"t\" {\n\tGO\n}\n\n", None, "expect_panic({A})", None, None, Some(("", Same))),
    ("expect_panic with an empty text", "test \"t\" {\n\tGO\n}\n\n", None, "expect_panic({A})", Some("\"\", void() {}"), None, Some(("\"\"", Fills(&["R18.panics_needs_text"], Some("pass a function literal: expect_panic(\"\", () { … })"))))),
    ("expect_panic outside a test", "", Some(""), "expect_panic({A})", Some("\"boom\", void() {}"), None, Some(("\"boom\"", Same))),
    ("module function os.exit", "use std.os\n\n", Some(""), "os.exit({A})", Some("1"), Some("1, 2"), Some(("", Same))),
    ("module function os.args", "use std.os\n\n", Some(""), "[]str a = os.args({A})", Some(""), Some("1"), None),
    ("module function io.eprint", "use std.io\n\n", Some(""), "io.eprint({A})", Some("\"a\""), Some("\"a\", \"b\""), Some(("", Same))),
    ("module function io.read_file", "use std.io\n\n", Some(""), "str s = try io.read_file({A})", Some("\"a\""), Some("\"a\", \"b\""), Some(("", Same))),
    ("module function io.write_lines", "use std.io\n\n", Some("\t[]str ls = []\n"), "try io.write_lines({A})", Some("\"a\", ls"), Some("\"a\", ls, ls"), Some(("\"a\"", Same))),
    ("function parameter", "void run(void(int) f) {\n\tGO\n}\n\n", None, "f({A})", Some("1"), Some("1, 2"), Some(("", Same))),
    ("function field", "struct S {\n\tvoid(int) f\n}\n\n", Some("\tS s = S{f: void(int k) { print(k) }}\n"), "s.f({A})", Some("1"), Some("1, 2"), Some(("", Same))),
    ("function value", "", Some("\tvoid(int) f = void(int k) { print(k) }\n"), "f({A})", Some("1"), Some("1, 2"), Some(("", Same))),
    ("function value with a function type last", "void run(void(int, void()) f) {\n\tGO\n}\n\n", None, "f({A})", Some("1, void() {}"), Some("1, void() {}, 2"), Some(("1", Fills(&[], Some("pass a function literal: f(1, () { … })"))))),
    ("generic function", PICK, Some(""), "int r = pick({A})", Some("1"), Some("1, 2"), Some(("", Same))),
    ("generic function told by the place", "[]T none_of[T](int n) {\n\treturn []\n}\n\n", Some(""), "[]int r = none_of({A})", Some("1"), Some("1, 2"), Some(("", Same))),
    ("generic function of two", PICK2, Some(""), "int r = pick({A})", Some("1, 2"), Some("1, 2, 3"), Some(("1", Same))),
    ("generic function with a list of functions last", "void g[T](T x, [](void()) fs) {\n\tprint(1)\n}\n\n", Some("\t[](void()) fs = []\n"), "g({A})", Some("1, fs"), Some("1, fs, 2"), Some(("1", Same))),
    ("generic function with an optional function last", "void g[T](T x, ?(void()) f) {\n\tprint(1)\n}\n\n", Some(""), "g({A})", Some("1, none"), Some("1, none, 2"), Some(("1", Same))),
    ("function with two parameters", TWO, Some(""), "f({A})", Some("1, 2"), Some("1, 2, 3"), Some(("1", Same))),
    ("unknown name", "", Some(""), "nothing({A})", Some("1"), Some("1, 2"), Some(("", Same))),
    ("function written as a method", "", Some(""), "int r = len({A})", Some("\"ab\""), Some("\"ab\", 1"), Some(("", Same))),
    ("constant", "const int K = 1\n\n", Some(""), "K({A})", None, Some("1"), Some(("", Same))),
    ("variable", "", Some("\tint k = 1\n"), "k({A})", None, Some("1"), Some(("", Same))),
    ("unknown method", P, Some("\tP p = P{x: 1}\n"), "p.zap({A})", Some("1"), None, Some(("", Same))),
    ("parameter of an unknown type", "void show(Foo f) {\n}\n\n", Some(""), "show({A})", Some("1"), Some("1, 2"), Some(("", Same))),
    // a last parameter of a function type
    ("function type last", TIMES, Some(""), "times({A})", Some("2, void() {}"), Some("2, void() {}, 3"), Some(("2", Fills(&[], Some("pass a function literal: times(2, () { … })"))))),
    ("function type last, two missing", TIMES, Some(""), "times({A})", None, None, Some(("", Same))),
    ("function type with parameters last", "void each(int n, void(int) body) {\n\tbody(n)\n}\n\n", Some(""), "each({A})", Some("2, void(int k) {}"), Some("2, void(int k) {}, 3"), Some(("2", Fills(&[], None)))),
    ("function type only", "void run(void() body) {\n\tbody()\n}\n\n", Some(""), "run({A})", Some("void() {}"), Some("void() {}, 1"), Some(("", Fills(&[], Some("pass a function literal: run(() { … })"))))),
    ("method with a function type last", "struct S {\n\tint n\n}\n\nvoid S.each(void() f) {\n\tf()\n}\n\n", Some("\tS s = S{n: 1}\n"), "s.each({A})", Some("void() {}"), Some("void() {}, 1"), Some(("", Fills(&[], Some("pass a function literal: s.each(() { … })"))))),
    ("variant with a function value", "enum V {\n\tA(void() f)\n}\n\n", Some(""), "V r = V.A({A})", Some("void() {}"), Some("void() {}, 1"), Some(("", Fills(&[], Some("pass a function literal: V.A(() { … })"))))),
    // the place tells the type parameter the literal would tell
    ("generic function of a function type", APPLY, Some(""), "int r = apply({A})", Some("int() { return 1 }"), Some("int() { return 1 }, 2"), Some(("", Fills(&[], Some("pass a function literal: apply(int() { … })"))))),
    ("generic function of a function type without a place", APPLY, Some(""), "print(apply({A}))", Some("int() { return 1 }"), Some("int() { return 1 }, 2"), Some(("", Same))),
    ("generic function told by a first argument", "T apply[T](T x, T() f) {\n\treturn f()\n}\n\n", Some(""), "int r = apply({A})", Some("1, int() { return 1 }"), None, Some(("1", Fills(&[], Some("pass a function literal: apply(1, int() { … })"))))),
    ("generic variant with a function value", "enum G[T] {\n\tA(T() f)\n}\n\n", Some(""), "G[int] r = G.A({A})", Some("int() { return 1 }"), Some("int() { return 1 }, 2"), Some(("", Fills(&[], Some("pass a function literal: G.A(int() { … })"))))),
    ("generic variant with a function value without a place", "enum G[T] {\n\tA(T() f)\n}\n\n", Some(""), "print(G.A({A}))", Some("int() { return 1 }"), Some("int() { return 1 }, 2"), Some(("", Same))),
    // the block belongs to the outer call: the inner one lacks its function all the same
    ("call in the arguments of the call", TIMES, Some(""), "print(times({A}))", None, None, Some(("2", Same))),
    // the literal goes before the named arguments: no fix writes it there
    // errors in the arguments
    ("unknown name as argument", SHOW, Some(""), "show({A})", Some("nope"), Some("nope, 2"), None),
    ("unknown name as argument of print", "", Some(""), "print({A})", Some("nope"), None, None),
    ("unknown name as value of a variant", E, Some(""), "E r = E.A({A})", Some("nope"), None, None),
    ("unknown name next to a function type", TIMES, Some(""), "times({A})", Some("nope, void() {}"), None, Some(("nope", Fills(&["R4.unknown_name"], Some("pass a function literal: times(nope, () { … })"))))),
    ("wrong type", SHOW, Some(""), "show({A})", Some("\"x\""), None, None),
    ("wrong type for a method", GET, Some("\tP p = P{x: 1}\n"), "int r = p.get({A})", Some("\"x\""), None, None),
    ("wrong type for a variant", E, Some(""), "E r = E.A({A})", Some("\"x\""), None, None),
    ("wrong type for a module function", "use std.os\n\n", Some(""), "os.exit({A})", Some("\"x\""), None, None),
    ("conflicting type arguments", PICK2, Some(""), "int r = pick({A})", Some("1, \"x\""), None, None),
    ("inexact conversion", "", Some(""), "int r = int({A})", Some("3.5"), None, None),
    ("mut missing", "void inc(mut int n) {\n\tn += 1\n}\n\n", Some("\tint k = 1\n"), "inc({A})", Some("k"), None, None),
];

fn program(decls: &str, pre: Option<&str>, call: &str, args: &str, block: bool) -> String {
    let after = if block {
        format!(" {BODY}")
    } else {
        String::new()
    };
    let call = format!("\t{}{after}", call.replace("{A}", args));
    match pre {
        None => format!("{}void main() {{\n}}\n", decls.replace("\tGO", &call)),
        Some(pre) => format!("{decls}void main() {{\n{pre}{call}\n}}\n"),
    }
}

/// Checks one cell of the table; the reason why it does not hold.
fn cell(row: &Row, args: &str, block: Block) -> Option<String> {
    let (_, decls, pre, call, ..) = *row;
    let without = dif::check_source(&program(decls, pre, call, args, false));
    let src = program(decls, pre, call, args, true);
    let with = dif::check_source(&src);
    let (r26, rest): (Vec<_>, Vec<_>) = with.iter().partition(|d| d.id == "R26.block_argument");
    let at = src.find(BODY).unwrap() as u32;
    let wrong = match block {
        Literal if r26.is_empty() => return None,
        Literal => "a literal reports no R26",
        _ if r26.len() != 1 => "not exactly one R26",
        _ if r26[0].pos.offset != at => "R26 not at the block",
        Same if rest != without.iter().collect::<Vec<_>>() => "not the messages without the block",
        Same if r26[0].hint.as_deref() != Some(NO_FIX) || r26[0].fix.is_some() => "R26 with a fix",
        Fills(ids, _) if rest.iter().map(|d| d.id).ne(ids.iter().copied()) => "other messages",
        Fills(_, hint) if r26[0].hint.as_deref() != Some(hint.unwrap_or(NO_FIX)) => "R26 hint",
        Fills(_, hint) if r26[0].fix.is_some() != hint.is_some() => "R26 fix",
        _ => return None,
    };
    Some(format!(
        "{wrong}\n{src}\nwithout: {without:#?}\nwith: {with:#?}"
    ))
}

#[test]
fn block_changes_nothing_but_its_own_message() {
    let mut cells = 0;
    let mut failed = Vec::new();
    for row in ROWS {
        let (name, .., right, many, few) = *row;
        let counts = [
            ("right", right.map(|a| (a, Same))),
            ("too many", many.map(|a| (a, Same))),
            ("too few", few),
        ];
        for (count, args) in counts {
            let Some((args, block)) = args else { continue };
            cells += 1;
            if let Some(why) = cell(row, args, block) {
                failed.push(format!("{name}, {count}: {why}"));
            }
        }
    }
    assert!(
        failed.is_empty(),
        "{} of {cells} cells:\n{}",
        failed.len(),
        failed.join("\n\n")
    );
}

/// Type arguments at the call and a block after it are two old forms, each with its message
/// and fix (R27, R26); `dif fix` writes the new form of both.
#[test]
fn name_of_a_generic_function_with_type_arguments() {
    let src = format!("{APPLY}void main() {{\n\tint n = apply[int]() {BODY}\n}}\n");
    let ds = dif::check_source(&src);
    let got: Vec<_> = ds
        .iter()
        .map(|d| (d.id, d.pos.line, d.pos.col, d.fix.is_some()))
        .collect();
    let want = [
        ("R27.type_arg_inferred", 6, 15, true),
        ("R26.block_argument", 6, 23, true),
    ];
    assert_eq!(got, want);
    // the block has no `return`: the literal says so, nothing else stays
    let new = format!("{APPLY}void main() {{\n\tint n = apply(int() {BODY})\n}}\n");
    let (out, left, n) = dif::fix_source("main.dif", &src, false);
    let left: Vec<_> = left.iter().map(|d| d.id).collect();
    assert_eq!((out, left, n), (new, vec!["R8.missing_return"], 2));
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

// ---- details of the fix and of what is no block ----

#[test]
fn name_of_a_type_is_a_literal_in_a_value_position_too() {
    let src = "struct P {\n\tint x\n}\n\nvoid main() {\n\tP() f = P() {\n\t\treturn P{x: 1}\n\t}\n\tprint(f().x)\n}\n";
    assert_eq!(dif::check_source(src), vec![]);
}

#[test]
fn a_tab_between_the_parenthesis_and_the_block_goes_away() {
    let src = format!("{HEAD}void main() {{\n\ttimes(2)\t{{\n\t\tprint(1)\n\t}}\n}}\n");
    let want = format!("{HEAD}void main() {{\n\ttimes(2, () {{\n\t\tprint(1)\n\t}})\n}}\n");
    assert_eq!(fixed(&src), want);
}

#[test]
fn hint_of_a_call_over_several_lines_names_the_callee() {
    let src = format!("{HEAD}void main() {{\n\ttimes(\n\t\t2\n\t) {{\n\t\tprint(1)\n\t}}\n}}\n");
    assert_eq!(
        one(&src).hint.as_deref(),
        Some("pass a function literal: times(…, () { … })")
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
        Some("pass a function literal: times(…, () { … })")
    );
    let want =
        format!("{HEAD}void main() {{\n\ttimes(\n\t\t2,\n\t() {{\n\t\tprint(1)\n\t}})\n}}\n");
    assert_eq!(fixed(&src), want);
}

#[test]
fn trailing_comma_and_a_space_before_the_parenthesis() {
    let src = format!("{HEAD}void main() {{\n\ttimes(2, ) {{\n\t\tprint(1)\n\t}}\n}}\n");
    assert_eq!(
        one(&src).hint.as_deref(),
        Some("pass a function literal: times(2, () { … })")
    );
    let want = format!("{HEAD}void main() {{\n\ttimes(2, () {{\n\t\tprint(1)\n\t}})\n}}\n");
    assert_eq!(fixed(&src), want);
}

#[test]
fn name_of_a_generic_function_with_type_arguments_as_an_argument() {
    let src = format!(
        "T apply[T](T() f) {{\n\treturn f()\n}}\n\nvoid show(int() f) {{\n\tprint(f())\n}}\n\nvoid main() {{\n\tshow(apply[int]() {BODY})\n}}\n"
    );
    // the call has the type `int`, which `show` does not take: one message for the call; the
    // place tells `int()`, not the written `int`, so the type arguments get no fix
    let ds = dif::check_source(&src);
    let ids: Vec<_> = ds.iter().map(|d| d.id).collect();
    assert_eq!(ids, ["R27.type_arg_inferred", "R26.block_argument"]);
    assert!(ds[0].fix.is_none());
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
    let src = format!("void main() {{\n\t[]int xs = repeat(0, 3) {body}\n}}\n");
    assert_eq!(one(&src).id, "R26.block_argument");
    let src = format!("{HEAD}void main() {{\n\ttimes(2) {body}\n}}\n");
    assert_eq!(one(&src).id, "R26.block_argument");
}
