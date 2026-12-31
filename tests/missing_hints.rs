//! The hints where a value may be missing (`?T`, `T!E`) or two `rune` are calculated.
//! Every suggestion a hint makes is written back into the program, built and run.

mod dif_command;

use dif::check_source;
use dif::diag::Diag;

/// `dif <command> main.dif` in a fresh directory: stdout, stderr and exit code.
#[track_caller]
fn dif(command: &str, src: &str) -> (String, String, Option<i32>, String) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dif-missing-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.dif"), src).unwrap();
    let r = dif_command::dif()
        .current_dir(&dir)
        .args([command, "main.dif"])
        .output()
        .unwrap();
    let after = std::fs::read_to_string(dir.join("main.dif")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (text(&r.stdout), text(&r.stderr), r.status.code(), after)
}

#[track_caller]
fn prints(src: &str, stdout: &str) {
    assert_eq!(check_source(src), [], "{src}");
    let (out, err, code, _) = dif("run", src);
    assert_eq!(
        (out, err, code),
        (stdout.into(), String::new(), Some(0)),
        "{src}"
    );
}

/// Id, line, column and hint of every diagnostic.
fn told(src: &str) -> Vec<(&'static str, u32, u32, Option<String>)> {
    let line = |d: Diag| (d.id, d.pos.line, d.pos.col, d.hint);
    check_source(src).into_iter().map(line).collect()
}

/// `body` in `void main()` gives exactly one diagnostic, on the last line of `body`.
#[track_caller]
fn one(body: &str, id: &str, col: u32, hint: Option<&str>) {
    let src = format!("void main() {{\n\t{}\n}}\n", body.replace('\n', "\n\t"));
    let line = 2 + body.matches('\n').count() as u32;
    let got = told(&src);
    let got: Vec<_> = got
        .iter()
        .map(|(i, l, c, h)| (*i, *l, *c, h.as_deref()))
        .collect();
    assert_eq!(got, [(id, line, col, hint)], "{src}");
}

// ---- where `try` is named: every place, type and surrounding function ----

#[derive(Clone, Copy, PartialEq)]
enum Try {
    Plain,
    Or,
    Invalid,
}

/// A type with a missing value, its `T`, a value that has one and a value for `…`.
const TYPES: [(&str, &str, &str, &str); 5] = [
    ("?int", "int", "2", "1"),
    ("?bool", "bool", "true", "true"),
    ("?str", "str", "\"a\"", "\"s\""),
    ("int!str", "int", "2", "1"),
    ("bool!str", "bool", "true", "true"),
];

const CONTEXTS: [&str; 9] = [
    "optional",
    "same error",
    "other error",
    "plain",
    "void",
    "test",
    "literal void",
    "literal optional",
    "literal same error",
];

/// Written down here, not derived from the compiler: how `try` may be used.
fn try_in(context: &str, ty: &str) -> Try {
    let optional = ty.starts_with('?');
    match context {
        "test" => Try::Plain,
        "optional" | "literal optional" if optional => Try::Plain,
        "same error" | "literal same error" if !optional => Try::Plain,
        "same error" | "literal same error" | "other error" => Try::Or,
        _ => Try::Invalid,
    }
}

/// A place: the `T`s it takes, the statements with the replaced part between `§`, and the
/// form the hint gives for it. `{X}` is the operand, `{x}` its unwrapped form, `{p}` the
/// same as an operand of an operator, `{Z}` a plain value.
const PLACES: [(&str, &str, &str, &str); 25] = [
    ("declaration", "int bool str", "{T} v = §{X}§\n_ = v", "{x}"),
    (
        "branch of if",
        "int bool str",
        "{T} v = if true { §{X}§ } else { {Z} }\n_ = v",
        "{x}",
    ),
    (
        "assignment",
        "int bool str",
        "{T} v = {Z}\nv = §{X}§\n_ = v",
        "{x}",
    ),
    ("argument", "int bool str", "use_{T}(§{X}§)", "{x}"),
    (
        "push",
        "int bool str",
        "[]{T} l = [{Z}]\nl.push(§{X}§)\n_ = l",
        "{x}",
    ),
    (
        "list element",
        "int bool str",
        "[]{T} l = [{Z}, §{X}§]\n_ = l",
        "{x}",
    ),
    (
        "map value",
        "int bool str",
        "map[str]{T} m = {}\nm[\"k\"] = §{X}§\n_ = m",
        "{x}",
    ),
    (
        "field",
        "int bool str",
        "Of_{T} b = Of_{T}{v: §{X}§}\n_ = b",
        "{x}",
    ),
    (
        "right of ??",
        "int bool str",
        "?{T} o = none\n{T} v = o ?? §{X}§\n_ = v",
        "{x}",
    ),
    (
        "index",
        "int",
        "[]int l = [0, 1, 2]\nint v = l[§{X}§]\n_ = v",
        "{x}",
    ),
    ("plus", "int str", "{T} v = §{X} + {Z}§\n_ = v", "{p} + {Z}"),
    (
        "plus right",
        "int str",
        "{T} v = §{Z} + {X}§\n_ = v",
        "{Z} + {p}",
    ),
    (
        "plus both",
        "int str",
        "{T} v = §{X} + {X}§\n_ = v",
        "{p} + {p}",
    ),
    ("times", "int", "int v = §{X} * 3§\n_ = v", "{p} * 3"),
    ("and bits", "int", "int v = §{X} & 3§\n_ = v", "{p} & 3"),
    (
        "less",
        "int str",
        "bool v = §{X} < {Z}§\n_ = v",
        "{p} < {Z}",
    ),
    (
        "compound",
        "int str",
        "{T} t = {Z}\n§t += {X}§\n_ = t",
        "t += {x}",
    ),
    (
        "wrap_add",
        "int",
        "int v = 1\nint w = §v.wrap_add({X})§\n_ = w",
        "v.wrap_add({x})",
    ),
    ("negation", "int", "int v = §-{X}§\n_ = v", "-{p}"),
    ("complement", "int", "int v = §~{X}§\n_ = v", "~{p}"),
    ("int()", "int", "int v = int(§{X}§)\n_ = v", "{x}"),
    ("i32()", "int", "i32 v = i32(§{X}§)\n_ = v", "{x}"),
    // two steps: with its value the `str` conversion says what comes next
    ("str()", "int bool str", "str v = str(§{X}§)\n_ = v", "{x}"),
    (
        "range",
        "int",
        "for int i in range(§{X}§) {\n\t_ = i\n}",
        "{x}",
    ),
    (
        "some()",
        "int bool str",
        "?{T} v = some(§{X}§)\n_ = v",
        "{x}",
    ),
];

const OPERANDS: [&str; 3] = ["x", "same(x)", "if true { x } else { x }"];

const HEADER: &str = "enum Bad {
\tB
}
Bad bad() {
\treturn Bad.B
}
str text() {
\treturn \"e\"
}
struct Of_int {
\tint v
}
struct Of_bool {
\tbool v
}
struct Of_str {
\tstr v
}
void use_int(int v) {
\tprint(v)
}
void use_bool(bool v) {
\tprint(v)
}
void use_str(str v) {
\tprint(v)
}
";

fn indent(s: &str, tabs: usize) -> String {
    let t = "\t".repeat(tabs);
    let lines: Vec<String> = s.split('\n').map(|l| format!("{t}{l}")).collect();
    lines.join("\n")
}

/// The function (or test) number `n` around `body` with `x` of type `ty`, and its call.
fn wrapped(context: &str, ty: &str, value: &str, body: &str, n: usize) -> (String, String) {
    if context == "test" {
        let body = indent(body, 1);
        return (
            format!("test \"c{n}\" {{\n\t{ty} x = {value}\n{body}\n}}\n"),
            String::new(),
        );
    }
    let call = format!("c{n}({value})");
    let returns = |ret: &str| {
        let body = indent(body, 1);
        let f = format!("{ret} c{n}({ty} x) {{\n{body}\n\treturn 0.5\n}}\n");
        (f, format!("_ = {call}"))
    };
    let literal = |outer: &str, ret: &str, tail: &str, used: &str, end: &str| {
        let body = indent(body, 2);
        format!(
            "{outer} c{n}({ty} x) {{\n\t{ret}() g = () {{\n{body}\n{tail}\t}}\n\t{used}\n{end}}}\n"
        )
    };
    match context {
        "optional" => returns("?f64"),
        "same error" => returns("f64!str"),
        "other error" => returns("f64!Bad"),
        "plain" => returns("f64"),
        "void" => {
            let body = indent(body, 1);
            (
                format!("void c{n}({ty} x) {{\n{body}\n\tprint(0)\n}}\n"),
                call,
            )
        }
        "literal void" => {
            let f = literal("?f64", "void", "\t\tprint(0)\n", "g()", "\treturn 0.5\n");
            (f, format!("_ = {call}"))
        }
        "literal optional" => (
            literal("void", "?f64", "\t\treturn 0.5\n", "_ = g()", ""),
            call,
        ),
        _ => (
            literal("void", "f64!str", "\t\treturn 0.5\n", "_ = g()", ""),
            call,
        ),
    }
}

/// One cell of the matrix: what stands around the replaced part.
struct Cell<'a> {
    ty: &'a str,
    value: &'a str,
    context: &'a str,
    before: String,
    after: String,
}

impl Cell<'_> {
    /// The declarations and the call with `middle` in the replaced part.
    fn program(&self, middle: &str, operand: &str, n: usize) -> (String, String) {
        let body = format!("{}{middle}{}", self.before, self.after).replace("same(", "same_N(");
        let body = body.replace("same_N(", &format!("same{n}("));
        let helper = if operand.starts_with("same") {
            format!("{0} same{n}({0} v) {{\n\treturn v\n}}\n", self.ty)
        } else {
            String::new()
        };
        let (f, call) = wrapped(self.context, self.ty, self.value, &body, n);
        (helper + &f, call)
    }
}

fn alone(context: &str, f: &str, call: &str) -> String {
    if context == "test" {
        format!("{HEADER}{f}")
    } else {
        format!("{HEADER}{f}void main() {{\n\t{call}\n}}\n")
    }
}

/// The unwrapped forms of `operand` the hint must offer, in its order.
fn forms(operand: &str, tried: Try) -> Vec<(String, String)> {
    let x = if operand.starts_with("if") {
        format!("({operand})")
    } else {
        operand.to_string()
    };
    let fallback = (format!("{x} ?? …"), format!("({x} ?? …)"));
    match tried {
        Try::Plain => vec![(format!("try {x}"), format!("try {x}")), fallback],
        Try::Or => vec![
            (format!("try {x} or …"), format!("(try {x} or …)")),
            fallback,
        ],
        Try::Invalid => vec![fallback],
    }
}

/// The programs that are valid once a form of the hint is written in.
#[derive(Default)]
struct Accepted {
    run: Vec<(String, String)>,
    test: Vec<String>,
}

impl Accepted {
    fn add(&mut self, context: &str, (f, call): (String, String)) {
        assert_eq!(check_source(&alone(context, &f, &call)), [], "{f}");
        if context == "test" {
            self.test.push(f);
        } else {
            self.run.push((f, call));
        }
    }

    /// Builds them in a few programs and runs those.
    fn run_all(&self) {
        for chunk in self.run.chunks(300) {
            let funcs: String = chunk.iter().map(|(f, _)| f.as_str()).collect();
            let calls: String = chunk.iter().map(|(_, c)| format!("\t{c}\n")).collect();
            let src = format!("{HEADER}{funcs}void main() {{\n{calls}}}\n");
            let (_, err, code, _) = dif("run", &src);
            assert_eq!((err.as_str(), code), ("", Some(0)));
        }
        for chunk in self.test.chunks(300) {
            let (out, err, code, _) = dif("test", &format!("{HEADER}{}", chunk.concat()));
            assert_eq!(code, Some(0), "{out}{err}");
        }
    }
}

#[derive(Default)]
struct Matrix {
    accepted: Accepted,
    n: usize,
}

impl Matrix {
    fn next(&mut self) -> usize {
        self.n += 1;
        self.n
    }

    /// The broken program gives one diagnostic with exactly this hint; every form of it,
    /// with a value for `…`, is then accepted.
    fn place(&mut self, cell: &Cell, operand: &str, place: (&str, &str), fill: &str) {
        let (broken, form) = place;
        let tried = try_in(cell.context, cell.ty);
        let offered = forms(operand, tried);
        let written: Vec<String> = offered
            .iter()
            .map(|(x, p)| form.replace("{x}", x).replace("{p}", p))
            .collect();
        let n = self.next();
        let (f, call) = cell.program(broken, operand, n);
        let src = alone(cell.context, &f, &call);
        let hints: Vec<_> = check_source(&src).into_iter().map(|d| d.hint).collect();
        if form == "{x}" && broken.starts_with(operand) && cell.before.contains("some(") {
            // `some(x)` of a `?T` asks for no value inside, it says to drop the `some`
            if cell.ty.starts_with('?') {
                assert_eq!(hints.len(), 1, "{src}");
                return;
            }
        }
        let offered = written.join(", or ").replace("same(", &format!("same{n}("));
        let hint = format!("a value may be missing: {offered}, or switch");
        assert_eq!(hints, [Some(hint)], "{src}");
        for line in written {
            let other = if cell.context == "other error" {
                "bad()"
            } else {
                "text()"
            };
            let line = line
                .replace("or …", &format!("or {other}"))
                .replace('…', fill);
            self.accept(cell, operand, &line);
        }
    }

    fn accept(&mut self, cell: &Cell, operand: &str, line: &str) {
        let n = self.next();
        let (f, call) = cell.program(line, operand, n);
        let found = check_source(&alone(cell.context, &f, &call));
        if found.is_empty() {
            return self.accepted.add(cell.context, (f, call));
        }
        // only `str(…)` needs a second step, which its next hint gives
        let [d] = &found[..] else {
            panic!("{found:?} in {f}")
        };
        assert_eq!(d.id, "R31.convert", "{f}");
        let hint = d.hint.clone().unwrap_or_else(|| panic!("no hint in {f}"));
        // the hint names the helper of the program it was given for
        let text_of = |hint: &str| hint.replace(&format!("same{n}("), "same(");
        let hint = text_of(&hint);
        let n = self.next();
        let next = if let Some(text) = hint.strip_prefix("build text with interpolation: ") {
            let cell = Cell {
                before: "str v = ".into(),
                after: "\n_ = v".into(),
                ..*cell
            };
            cell.program(text, operand, n)
        } else {
            assert_eq!(hint, "store it in a variable first, then \"{name}\"", "{f}");
            let t = cell.ty.trim_start_matches('?').split('!').next().unwrap();
            let cell = Cell {
                before: format!("{t} name = "),
                after: "\nstr v = \"{name}\"\n_ = v".into(),
                ..*cell
            };
            cell.program(line, operand, n)
        };
        self.accepted.add(cell.context, next);
    }
}

fn fill_in(template: &str, t: &str, x: &str, plain: &str) -> String {
    template
        .replace("{T}", t)
        .replace("{X}", x)
        .replace("{Z}", plain)
}

fn plain_value(t: &str) -> &'static str {
    match t {
        "int" => "1",
        "bool" => "true",
        _ => "\"z\"",
    }
}

#[test]
fn test_every_form_a_hint_offers_compiles_and_runs() {
    let mut m = Matrix::default();
    for (ty, t, value, fill) in TYPES {
        for operand in OPERANDS {
            for (name, takes, statements, form) in PLACES {
                let often = ["declaration", "plus", "less", "negation", "str()"];
                if !takes.contains(t) || operand != "x" && !often.contains(&name) {
                    continue;
                }
                if name == "declaration" && operand.starts_with("if ") {
                    continue; // the hint stands in the branch: "branch of if"
                }
                let x = if operand == "same(x)" {
                    "same(x)"
                } else {
                    operand
                };
                let body = fill_in(statements, t, x, plain_value(t));
                let parts: Vec<&str> = body.split('§').collect();
                let form = form.replace("{Z}", plain_value(t));
                for context in CONTEXTS {
                    let cell = Cell {
                        ty,
                        value,
                        context,
                        before: parts[0].into(),
                        after: parts[2].into(),
                    };
                    m.place(&cell, x, (parts[1], &form), fill);
                }
            }
        }
    }
    m.accepted.run_all();
}

// ---- conditions ----

/// `body` uses a `?bool` `b`, an `?int` `x` and a `bool!str` `r`: its hints.
fn conditions(body: &str) -> Vec<(&'static str, String)> {
    let src = format!(
        "bool!str r() {{\n\treturn true\n}}\n\nint!str n() {{\n\treturn 1\n}}\n\nvoid main() {{\n\t?bool b = none\n\t?int x = 1\n\t{body}\n}}\n"
    );
    let hint = |d: Diag| (d.id, d.hint.unwrap_or_default());
    check_source(&src).into_iter().map(hint).collect()
}

#[test]
fn test_conditions_name_the_form_that_works_for_their_type() {
    let cond = "R9.condition";
    let op = "R9.operand";
    let none = "if none counts as false: ";
    let error = "if an error counts as false: ";
    let cases = [
        ("if b {\n\t}", cond, format!("{none}b ?? false")),
        ("while b {\n\t}", cond, format!("{none}b ?? false")),
        ("assert(b)", cond, format!("{none}b ?? false")),
        ("bool y = !b\n\t_ = y", op, format!("{none}!(b ?? false)")),
        (
            "bool y = true && b\n\t_ = y",
            op,
            format!("{none}(b ?? false)"),
        ),
        (
            "bool y = false || b\n\t_ = y",
            op,
            format!("{none}(b ?? false)"),
        ),
        ("if x {\n\t}", cond, "test for a value: x != none".into()),
        (
            "bool y = !x\n\t_ = y",
            op,
            "test for a value: x == none".into(),
        ),
        (
            "if if true { x } else { x } {\n\t}",
            cond,
            "test for a value: (if true { x } else { x }) != none".into(),
        ),
        ("if r() {\n\t}", cond, format!("{error}r() ?? false")),
        (
            "bool y = !r()\n\t_ = y",
            op,
            format!("{error}!(r() ?? false)"),
        ),
        (
            "if n() {\n\t}",
            cond,
            "use switch: an int!str has the cases ok(n) and err(e)".into(),
        ),
        (
            "bool y = !n()\n\t_ = y",
            op,
            "use switch: an int!str has the cases ok(n) and err(e)".into(),
        ),
    ];
    for (body, id, hint) in cases {
        assert_eq!(conditions(body), [(id, hint)], "{body}");
    }
}

#[test]
fn test_the_forms_of_a_condition_hint_run() {
    prints(
        "bool!str r() {\n\treturn err(\"no\")\n}\n\nvoid main() {\n\t?bool b = none\n\t?int x = 1\n\tprint(b ?? false)\n\tprint(!(b ?? false))\n\tprint(true && (b ?? false))\n\tprint(x != none)\n\tprint(x == none)\n\tprint(r() ?? false)\n\tprint(!(r() ?? false))\n}\n",
        "false\ntrue\nfalse\ntrue\nfalse\nfalse\ntrue\n",
    );
}

#[test]
fn test_a_result_without_a_value_in_a_condition_gets_no_hint() {
    let src = "void!str f() {\n}\n\nvoid main() {\n\tif f() {\n\t}\n}\n";
    assert_eq!(told(src), [("R9.condition", 5, 5, None)]);
}

// ---- rune ----

/// A `rune` `c`, a `rune` `a` and an `int` `n`, then `line`.
fn runes(line: &str) -> String {
    format!("rune c = 'c'\nrune a = 'a'\nint n = 99\n{line}")
}

#[test]
fn test_calculating_with_rune_names_the_conversion() {
    let number = "\"{a}{c}\" for text, int(a) + int(c) for a number";
    for (line, col, hint) in [
        ("print(c - a)", 10, "int(c) - int(a)"),
        ("print(a + c)", 10, number),
        ("print(1 + c)", 10, "rune(1 + int(c))"),
        ("print(c + 1)", 10, "rune(int(c) + 1)"),
        ("print(n - '0')", 10, "n - int('0')"),
        ("print(c == n)", 10, "int(c) == n"),
        ("print(n == c)", 10, "n == int(c)"),
        ("print(c != n)", 10, "int(c) != n"),
        ("print(n < c)", 10, "n < int(c)"),
        ("print(c <= n)", 10, "int(c) <= n"),
        ("print(n > c)", 10, "n > int(c)"),
        ("print(c >= 48)", 10, "int(c) >= 48"),
        ("print(48 != c)", 11, "48 != int(c)"),
    ] {
        one(&runes(line), "R8.binary_types", col, Some(hint));
    }
}

#[test]
fn test_the_forms_of_the_rune_hints_run() {
    prints(
        "void main() {\n\trune c = 'c'\n\trune a = 'a'\n\tint n = 99\n\tprint(int(c) - int(a))\n\tprint(\"{a}{c}\")\n\tprint(int(a) + int(c))\n\tprint(rune(1 + int(c)))\n\tprint(n - int('0'))\n\tprint(int(c) == n)\n\tprint(n == int(c))\n}\n",
        "2\nac\n196\nd\n51\ntrue\ntrue\n",
    );
}

#[test]
fn test_a_rune_case_without_a_form_that_works_gets_no_hint() {
    for (line, col) in [
        // no text between braces can hold a string
        ("print(\"x\".runes()[0] + c)", 22),
        ("print(n * c)", 9),
        ("i32 w = 1\nprint(w - c)", 9),
        ("i32 w = 1\nprint(c == w)", 9),
    ] {
        let src = format!(
            "void main() {{\n\t{}\n}}\n",
            runes(line).replace('\n', "\n\t")
        );
        let hints: Vec<_> = told(&src).into_iter().map(|d| (d.0, d.3)).collect();
        assert_eq!(hints, [("R8.binary_types", None)], "col {col}: {src}");
    }
}

#[test]
fn test_fix_writes_the_difference_of_two_rune() {
    let src = "void main() {\n\trune c = '7'\n\tprint(c - '0')\n\tprint((c - '0') - (c - '1'))\n\tprint(\"{c}\".runes()[0] -\n\t\t'0')\n}\n";
    let (out, _, code, fixed) = dif("fix", src);
    assert_eq!(code, Some(0), "{out}");
    let want = "void main() {\n\trune c = '7'\n\tprint(int(c) - int('0'))\n\tprint((int(c) - int('0')) - (int(c) - int('1')))\n\tprint(int(\"{c}\".runes()[0]) - int('0'))\n}\n";
    assert_eq!(fixed, want);
    prints(&fixed, "7\n1\n7\n");
}

#[test]
fn test_no_fix_would_delete_a_comment_between_the_rune() {
    let src = "void main() {\n\trune c = '7'\n\tprint(c - // the digit\n\t\t'0')\n}\n";
    let found = check_source(src);
    let [d] = &found[..] else { panic!("{found:?}") };
    assert_eq!(
        (d.hint.as_deref(), &d.fix),
        (Some("int(c) - int('0')"), &None)
    );
}

#[test]
fn test_subtracting_in_place_has_no_fix() {
    let src = "void main() {\n\trune c = '7'\n\tc -= '0'\n\tprint(c)\n}\n";
    let found = check_source(src);
    let [d] = &found[..] else { panic!("{found:?}") };
    assert_eq!((d.hint.as_deref(), &d.fix), (None, &None));
}

// ---- hints that were wrong ----

#[test]
fn test_str_of_runes_names_a_form_that_gives_the_text() {
    let body = |line: &str| format!("[]rune rs = \"añb\".runes()\n{line}");
    let hint = "rs.map(rune r: str(r)).join(\"\")";
    one(&body("print(str(rs))"), "R31.convert", 8, Some(hint));
    prints(
        &format!("void main() {{\n\t[]rune rs = \"añb\".runes()\n\tprint({hint})\n}}\n"),
        "añb\n",
    );
}

#[test]
fn test_str_of_runes_between_braces_stores_the_text_first() {
    let join = "rs.map(rune r: str(r)).join(\"\")";
    let hint = format!("store it in a variable first: str text = {join}, then \"{{text}}\"");
    one(
        "[]rune rs = \"añb\".runes()\nprint(\"v: {str(rs)}\")",
        "R31.convert",
        13,
        Some(&hint),
    );
    prints(
        &format!("void main() {{\n\t[]rune rs = \"añb\".runes()\n\tstr text = {join}\n\tprint(\"v: {{text}}\")\n}}\n"),
        "v: añb\n",
    );
}

#[test]
fn test_the_parameter_of_the_suggested_literal_is_a_free_name() {
    let hint = "rs.map(rune r2: str(r2)).join(\"\")";
    one(
        "[]rune rs = \"a\".runes()\nint r = 1\nprint(r)\nprint(str(rs))",
        "R31.convert",
        8,
        Some(hint),
    );
    prints(
        &format!("void main() {{\n\t[]rune rs = \"a\".runes()\n\tint r = 1\n\tprint(r)\n\tprint({hint})\n}}\n"),
        "1\na\n",
    );
}

#[test]
fn test_str_of_a_text_with_quotes_names_a_variable() {
    let hint = "store it in a variable first, then \"{name}\"";
    one(
        "print(str(\"abc\".runes()[0] == 'a'))",
        "R31.convert",
        8,
        Some(hint),
    );
    prints(
        "void main() {\n\tbool name = \"abc\".runes()[0] == 'a'\n\tprint(\"{name}\")\n}\n",
        "true\n",
    );
}

#[test]
fn test_a_missing_value_beside_text_is_not_put_between_braces() {
    one(
        "?str s = \"a\"\nprint(\"x\" + s)",
        "R8.binary_types",
        12,
        Some("a value may be missing: \"x\" + (s ?? …), or switch"),
    );
    one(
        "?int q = 3\nprint(str(q))",
        "R31.convert",
        8,
        Some("a value may be missing: q ?? …, or switch"),
    );
}

// ---- neighbours that keep their hint or stay without ----

#[test]
fn test_neighbouring_mistakes_keep_their_hint() {
    let q = "?int q = 3\n";
    one(
        &format!("{q}print(q == 3)"),
        "R8.binary_types",
        10,
        Some("q == some(3)"),
    );
    let map = "void main() {\n\tmap[str]int m = {}\n\tm[\"a\"] += 1\n\tprint(m)\n}\n";
    let hint = Some("m.add(\"a\", 1)".to_string());
    assert_eq!(told(map), [("R8.binary_types", 3, 9, hint)]);
    one(
        "int n = 1\ni32 w = 1\nprint(n + w)",
        "R8.binary_types",
        10,
        Some("n + int(w)"),
    );
    one(
        "int k = 1\nprint(\"n = \" + k)",
        "R8.binary_types",
        15,
        Some("build text with interpolation: \"{a}{b}\""),
    );
    let cond = "void main() {\n\tint k = 1\n\tif k {\n\t}\n}\n";
    let hint = Some("compare explicitly: if k != 0".to_string());
    assert_eq!(told(cond), [("R9.condition", 3, 5, hint)]);
}

#[test]
fn test_neighbouring_mistakes_stay_without_hint() {
    for line in [
        "print([1] + 1)",
        "print(true + 1)",
        "print(\"a\" * 2)",
        "?int q = 1\nprint(q + \"a\")",
        "?int q = \"a\"\nprint(q)",
        "int k = 1\nprint(k == none)",
    ] {
        let src = format!("void main() {{\n\t{}\n}}\n", line.replace('\n', "\n\t"));
        let hints: Vec<_> = told(&src).into_iter().map(|d| d.3).collect();
        assert_eq!(hints, [None], "{src}");
    }
}

#[test]
fn test_loop_variables_and_mut_arguments_get_no_fallback() {
    let src =
        "use std.io\n\nvoid main() {\n\tfor str line in io.lines() {\n\t\tprint(line)\n\t}\n}\n";
    let hints: Vec<_> = told(src).into_iter().map(|d| d.3).collect();
    let body = "for str!io.IoErr line in io.lines(), and in its body line ?? … or switch line";
    assert_eq!(hints, [Some(body.into())]);
    let src = "void main() {\n\t?int x = 1\n\tset(mut x)\n\tprint(x)\n}\n\nvoid set(mut int v) {\n\tv = 2\n}\n";
    assert_eq!(told(src), [("R8.type_mismatch", 3, 10, None)]);
}

/// The function `head` sums up what a loop with the head `each` gives to `sum`.
fn summing(head: &str, each: &str, body: &str) -> String {
    let end = if head.contains("int") {
        "\n\treturn 1"
    } else {
        ""
    };
    format!(
        "enum E {{ Bad }}\n\nenum F {{ Far }}\n\n\
         [](int!E) results(): [1, err Bad, 3]\n\n\
         []?int optionals(): [1, none, 3]\n\n\
         ?[](int!E) layers(): results()\n\n\
         {head} {{\n\tint sum = 0\n\t{each} {{\n\t\t{body}\n\t}}\n\tprint(sum)\n{end}}}\n"
    )
}

/// The hint of a loop over elements that may be missing, written into the program.
#[test]
fn test_the_hint_of_a_loop_compiles_in_every_function() {
    let result = "for int!E n in results(), and in its body n ?? … or switch n";
    let optional = "for ?int n in optionals(), and in its body n ?? … or switch n";
    let indexed = "for int i, int!E n in results(), and in its body n ?? … or switch n";
    let layer = "for int!E n in try layers(), and in its body n ?? … or switch n";
    let cases = [
        ("void main()", "for int n in results()", result),
        ("void main()", "for int n in optionals()", optional),
        ("void main()", "for int i, int n in results()", indexed),
        ("?int f()", "for int n in results()", result),
        (
            "?int f()",
            "for int n in optionals()",
            "for int n in try optionals()",
        ),
        ("?int f()", "for int n in try layers()", layer),
        (
            "int!E f()",
            "for int n in results()",
            "for int n in try results()",
        ),
        (
            "int!F f()",
            "for int n in results()",
            "for int n in try results() or …",
        ),
        (
            "int!E f()",
            "for int n in optionals()",
            "for int n in try optionals() or …",
        ),
        (
            "test \"t\"",
            "for int n in results()",
            "for int n in try results()",
        ),
    ];
    for (head, each, hint) in cases {
        let wrong = single(&summing(head, each, "sum += n"));
        assert_eq!(
            (wrong.0, wrong.3.as_deref()),
            ("R8.type_mismatch", Some(hint)),
            "{head} {each}"
        );

        let failure = if head.contains("F") { "F.Far" } else { "E.Bad" };
        let Some((unpacking, _)) = hint.split_once(", and in its body ") else {
            let whole = summing(head, &hint.replace('…', failure), "sum += n");
            assert_eq!(check_source(&whole), [], "{whole}");
            continue;
        };
        let (value, missing) = match unpacking.contains('?') {
            true => ("some(v)", "none"),
            false => ("ok(v)", "err(_)"),
        };
        let switch = format!(
            "switch n {{\n\t\tcase {value}: sum += v\n\t\tcase {missing}: sum += 5\n\t\t}}"
        );
        for body in ["sum += n ?? 5", &switch] {
            let whole = summing(head, unpacking, body);
            assert_eq!(check_source(&whole), [], "{whole}");
            if head == "void main()" {
                prints(&whole, "9\n");
            }
        }
    }
}

// ---- a `T!E` where a `?T` is expected, `== none`, `some` of a `?T` ----

/// `use` in a function of the given return type, or in a `test`, with `int!str f()`.
fn with_result(head: &str, statements: &str) -> String {
    format!("int!str f() {{\n\treturn 2\n}}\n\nvoid g(?int x) {{\n\tprint(x)\n}}\n\n{head} {{\n\t{statements}\n}}\n")
}

/// The one diagnostic of `src`: id, line, column and hint.
#[track_caller]
fn single(src: &str) -> (&'static str, u32, u32, Option<String>) {
    let mut got = told(src);
    assert_eq!(got.len(), 1, "{got:?}\n{src}");
    got.remove(0)
}

#[test]
fn test_a_result_at_an_optional_place_names_try_only_where_it_is_valid() {
    let without = "a value may be missing: f() ?? …, or switch";
    let plain = "a value may be missing: try f(), or f() ?? …, or switch";
    let other = "a value may be missing: try f() or …, or f() ?? …, or switch";
    let cases = [
        ("void main()", "?int x = f()\n\tprint(x)", 11, without),
        ("void main()", "g(f())", 4, without),
        ("?int h()", "return f()", 9, without),
        (
            "int!str h()",
            "?int x = f()\n\tprint(x)\n\treturn 1",
            11,
            plain,
        ),
        ("void!str h()", "g(f())", 4, plain),
        ("void!int h()", "g(f())", 4, other),
        ("test \"t\"", "g(f())", 4, plain),
    ];
    for (head, statements, col, hint) in cases {
        let src = with_result(head, statements);
        let got = single(&src);
        assert_eq!(
            got,
            ("R8.type_mismatch", 10, col, Some(hint.into())),
            "{src}"
        );
    }
    let literal = with_result(
        "void main()",
        "void!str() w = () {\n\t\t?int x = f()\n\t\tprint(x)\n\t}\n\tprint(w())",
    );
    assert_eq!(single(&literal).3.as_deref(), Some(plain), "{literal}");
}

#[test]
fn test_the_forms_of_a_result_at_an_optional_place_run() {
    let ok = "?int x = f() ?? 0\n\tprint(x)\n\tg(f() ?? 0)\n\tswitch f() {\n\t\tcase ok(n):\n\t\t\tg(n)\n\t\tcase err(e):\n\t\t\tprint(e)\n\t}";
    prints(
        &with_result("void main()", ok),
        "some(2)\nsome(2)\nsome(2)\n",
    );
    let tried = "int!str h() {\n\t?int x = try f()\n\tg(try f())\n\tprint(x)\n\treturn 1\n}\n\nvoid!int i() {\n\tg(try f() or 3)\n}\n\nvoid main() {\n\tprint(h())\n\tprint(i())\n}";
    let src = format!("{}{tried}\n", with_result("?int j()", "return f() ?? 0"));
    prints(&src, "some(2)\nsome(2)\nok(1)\nsome(2)\nok\n");
}

#[test]
fn test_an_optional_result_at_an_optional_place_takes_the_same_hint() {
    let src = "?int!str f() {\n\treturn 2\n}\n\nvoid main() {\n\t?int x = f()\n\tprint(x)\n\tprint(f() == none)\n}\n";
    let hint = "a value may be missing: f() ?? …, or switch";
    assert_eq!(single(src), ("R8.type_mismatch", 6, 11, Some(hint.into())));
    prints(&src.replace("= f()", "= f() ?? none"), "some(2)\nfalse\n");
}

#[test]
fn test_a_result_whose_value_does_not_fit_the_optional_gets_no_hint() {
    let src = with_result("void main()", "?str x = f()\n\tprint(x)");
    assert_eq!(single(&src), ("R8.type_mismatch", 10, 11, None));
    let void = "void!str w() {\n}\n\nvoid main() {\n\t?int x = w()\n\tprint(x)\n}\n";
    assert_eq!(single(void), ("R8.type_mismatch", 5, 11, None));
    let none = "void!str w() {\n}\n\nvoid main() {\n\tprint(w() == none)\n}\n";
    assert_eq!(single(none), ("R8.type_mismatch", 5, 15, None));
}

#[test]
fn test_comparing_a_result_with_none_names_the_switch() {
    for (compared, col) in [("f() == none", 15), ("f() != none", 15), ("none == f()", 8)] {
        let src = with_result("void main()", &format!("print({compared})"));
        let hint = "use switch: an int!str has the cases ok(n) and err(e)";
        let want = ("R8.type_mismatch", 10, col, Some(hint.into()));
        assert_eq!(single(&src), want, "{src}");
    }
}

#[test]
fn test_some_of_an_optional_at_a_generic_function_says_to_use_it_directly() {
    let src = "void f[T](?T x) {\n\tprint(x)\n}\n\nvoid main() {\n\t?int a = 1\n\tf(some(a))\n}\n";
    let want = ("R12.some_plain", 7, 4, Some("use a directly".into()));
    assert_eq!(single(src), want);
    prints(&src.replace("some(a)", "a"), "some(1)\n");
}

/// `??int` as `q`, `?int` as `a`, and `compared` printed.
fn nested(compared: &str) -> String {
    format!("typedef ?int Oi\n\nvoid main() {{\n\tOi a = 1\n\t?Oi q = a\n\tprint({compared})\n}}\n")
}

#[test]
fn test_comparing_a_nested_optional_names_the_switch_instead_of_some() {
    let hint = "use switch: in case some(n), compare n with a";
    for compared in ["q == a", "a == q", "q != a"] {
        let got = single(&nested(compared));
        assert_eq!((got.0, got.3.as_deref()), ("R8.binary_types", Some(hint)));
    }
    // `some(a)` leads to `a`, and `a` to the switch: nothing comes back
    assert_eq!(
        single(&nested("q == some(a)")).3.as_deref(),
        Some("use a directly")
    );
    let listed = "void main() {\n\t[]?int xs = [1]\n\t?int a = 1\n\tprint(xs.first() == a)\n}\n";
    assert_eq!(single(listed).3.as_deref(), Some(hint));
    let switched = "switch q {\n\t\tcase some(n):\n\t\t\tprint(n == a)\n\t\tcase none:\n\t\t\tprint(false)\n\t}";
    prints(&nested("q").replace("print(q)", switched), "true\n");
}

#[test]
fn test_the_switch_for_a_nested_optional_binds_a_free_name() {
    let src = nested("q == n").replace(" a", " n").replace("= a", "= n");
    let hint = "use switch: in case some(n2), compare n2 with n";
    assert_eq!(single(&src).3.as_deref(), Some(hint), "{src}");
}

#[test]
fn test_a_plain_value_beside_an_optional_still_takes_some() {
    let body = "?int a = 1\nprint(a == 1)";
    one(body, "R8.binary_types", 10, Some("a == some(1)"));
}
