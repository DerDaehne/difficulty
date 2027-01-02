//! `R26.literal_return_type`: a function literal names no return type. Where its place or its value
//! tells the type, the fix takes it away and changes nothing; elsewhere there is no fix.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use dif::diag::Diag;

mod dif_command;

const LONG_LITERAL: &str = "R26.literal_return_type";

const HEAD: &str = "enum Seat { Free, Held(int n) }

typedef f64(int) Rate

struct Button {
	void(mut int) click
}

T gen[T](T() f): f()

T either[T](T a, T() f) {
	print(a)
	return f()
}

[]B conv[A, B]([]A xs, B(A) f) {
	[]B out = []
	for A x in xs { out.push(f(x)) }
	return out
}

int apply(int(int) f): f(3)

";

fn program(body: &str) -> String {
    let lines: String = body.lines().map(|l| format!("\t{l}\n")).collect();
    format!("{HEAD}void main() {{\n{lines}}}\n")
}

fn ids(diags: &[Diag]) -> Vec<&str> {
    diags.iter().map(|d| d.id).collect()
}

/// The errors of `src` with a fix.
fn fixable(src: &str) -> Vec<Diag> {
    with_fix(dif::check_source(src))
}

fn with_fix(mut found: Vec<Diag>) -> Vec<Diag> {
    found.retain(|d| d.fix.is_some());
    found
}

struct Dir(std::path::PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let name = format!("dif-literal-return-{}-{name}", std::process::id());
        let dir = Dir(std::env::temp_dir().join(name));
        std::fs::create_dir_all(&dir.0).unwrap();
        dir
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.0.join(file), text).unwrap();
    }

    fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.0.join(file)).unwrap()
    }

    /// The exit status, stdout and stderr of `dif`.
    fn dif(&self, args: &[&str]) -> (Option<i32>, String, String) {
        let out = dif_command::dif()
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        let text = |b| String::from_utf8(b).unwrap();
        (out.status.code(), text(out.stdout), text(out.stderr))
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What the program prints, or `None` where it does not compile.
fn printed(name: &str, src: &str) -> Option<String> {
    if !dif::check_source(src).is_empty() {
        return None;
    }
    let dir = Dir::new(name);
    dir.write("main.dif", src);
    let (code, out, err) = dir.dif(&["run", "main.dif"]);
    assert_eq!((code, err.as_str()), (Some(0), ""), "{src}");
    Some(out)
}

fn formatted(src: &str) -> String {
    let start = dif::Start::single("main.dif", src.as_bytes());
    dif::format_program(&start, &dif::Memory::default()).unwrap_or_else(|d| panic!("{d:#?}\n{src}"))
}

/// `src` after `dif fix`, which leaves nothing to do.
fn fixed(src: &str) -> String {
    let (out, left) = after_fix(src);
    assert_eq!(left, 0, "{out}");
    out
}

/// `src` after `dif fix`, and the number of literals left that have no fix.
fn after_fix(src: &str) -> (String, usize) {
    let (out, left, _) = dif::fix_source("main.dif", src, true);
    assert!(ids(&left).iter().all(|id| *id == LONG_LITERAL), "{left:#?}");
    assert_eq!(with_fix(left.clone()), vec![], "{out}");
    (out, left.len())
}

/// `src` with the literal of `d` written as the hint shows it.
fn as_hinted(src: &str, d: &Diag) -> Option<String> {
    let shown = d.hint.as_deref()?.strip_prefix("write ")?;
    let from = d.pos.offset as usize;
    let body = from + src[from..].find('{')?;
    let mut depth = 0;
    let end = src[body..].find(|c| {
        depth += i32::from(c == '{') - i32::from(c == '}');
        depth == 0
    })?;
    (!shown.contains('…')).then(|| format!("{}{shown}{}", &src[..from], &src[body + end + 1..]))
}

/// A statement with one type that its place or its value tells, the hint and what it prints.
const NEEDLESS: [(&str, &str, &str); 23] = [
	("bool(int) f = bool(int x) { return x > 1 }\nprint(f(2))", "int x: x > 1", "true\n"),
	("print(apply(int(int x) { return x + 1 }))", "int x: x + 1", "4\n"),
	("print([1, 2].filter(bool(int x) { return x > 1 }))", "int x: x > 1", "[2]\n"),
	("if [1].any(bool(int x) { return x > 0 }) { print(1) }", "int x: x > 0", "1\n"),
	("Button b = Button{click: void(mut int n) { n += 1 }}\nint c = 1\nb.click(mut c)\nprint(c)", "mut int n { … }", "2\n"),
	("[](int(int)) fs = [int(int x) { return -x }]\nprint(fs[0](1))", "int x: -x", "-1\n"),
	("map[str](int()) m = {\"a\": int() { return 1 }}\nprint(m.len())", "(): 1", "1\n"),
	("?int(int) f = ?int(int x) { return none }\nprint(f(1))", "int x: none", "none\n"),
	("int!str(int) f = int!str(int x) {\n\tif x > 1 { return err(\"big\") }\n\treturn x\n}\nprint(f(1))", "int x { … }", "ok(1)\n"),
	("f64(int) r = f64(int x) { return 1 / 2 }\nprint(r(2))", "int x: 1 / 2", "0.5\n"),
	("print([1].map(int(int x) { return x * 2 }))", "int x: x * 2", "[2]\n"),
	("print([1].map(?int(int x) { return some(x) }))", "int x: some(x)", "[some(1)]\n"),
	("print([1].map(Seat(int x) { return Seat.Held(x) }))", "int x: Seat.Held(x)", "[Seat.Held(1)]\n"),
	("print(gen(str() { return \"a\" }))", "(): \"a\"", "a\n"),
	// a whole number that stays an `int`
	("print(gen(int() { return 2 }))", "(): 2", "2\n"),
	("print([1].map(int(int x) { return 7 }))", "int x: 7", "[7]\n"),
	("print(either(1, int() { return 2 }))", "(): 2", "1\n2\n"),
	("print(conv([1], []?int(int x) { return [some(x)] }))", "int x: [some(x)]", "[[some(1)]]\n"),
	("print([1].map(int a { return f64(int b) { return 1.5 } })[0](5))", "int b: 1.5", "1.5\n"),
    // alone `none` has no type, so `dif fmt` must keep the `some` that tells it
    (
        "print(conv([1], ?int(int x) { return if x > 0 { some(x) } else { none } }))",
        "int x: if x > 0 { some(x) } else { none }",
        "[some(1)]\n",
    ),
	("[]f64 xs = [1].map(f64(int x) { return 1 })\nprint(xs[0] / 2)", "int x: 1", "0.5\n"),
	("[]?int xs = conv([1], ?int(int x) { return x })\nprint(xs)", "int x: x", "[some(1)]\n"),
	("f64 x = gen(f64() { return 1 })\nprint(x / 2)", "(): 1", "0.5\n"),
];

#[test]
fn a_needless_return_type_is_an_error_whose_fix_and_hint_change_nothing() {
    for (k, (body, hint, want)) in NEEDLESS.iter().enumerate() {
        let src = program(body);
        let found = dif::check_source(&src);
        assert_eq!(ids(&found), [LONG_LITERAL], "{body}");
        assert!(
            found[0].msg.ends_with(", but a literal never does"),
            "{:?}",
            found[0]
        );
        assert_eq!(found[0].hint, Some(format!("write {hint}")), "{body}");
        let new = fixed(&src);
        assert_eq!(
            printed(&format!("needless-{k}"), &new).as_deref(),
            Some(*want),
            "{new}"
        );
        if let Some(hinted) = as_hinted(&src, &found[0]) {
            assert_eq!(dif::check_source(&hinted), vec![], "{hinted}");
            assert_eq!(formatted(&hinted), formatted(&new));
        }
    }
}

#[test]
fn fix_and_fmt_end_in_the_same_text_in_both_orders() {
    for (body, ..) in NEEDLESS {
        let src = program(body);
        let first = formatted(&fixed(&src));
        assert_eq!(formatted(&fixed(&formatted(&src))), first);
        assert_eq!(dif::check_source(&first), vec![], "{first}");
    }
}

/// A statement with a type that nothing else tells, and the same without it.
const NEEDED: [(&str, &str); 10] = [
    (
        "print([1].map(f64(int x) { return 1 / 2 }))",
        "print([1].map(int x { return 1 / 2 }))",
    ),
    (
        "print([1].map(?int(int x) { return x }))",
        "print([1].map(int x { return x }))",
    ),
    (
        "print([1].map(int!str(int x) { return x }))",
        "print([1].map(int x { return x }))",
    ),
    (
        "print([1].map(?int(int x) { return none }))",
        "print([1].map(int x { return none }))",
    ),
    (
        "print([1].map([]int(int x) { return [] }))",
        "print([1].map(int x { return [] }))",
    ),
    (
        "print([1].map(map[str]int(int x) { return {} }))",
        "print([1].map(int x { return {} }))",
    ),
    (
        "print([1].map(int!str(int x) { return err(\"a\") }))",
        "print([1].map(int x { return err(\"a\") }))",
    ),
    (
        "print([1, 2].map(?int(int x) {\n\tif x > 1 { return x }\n\treturn none\n}))",
        "print([1, 2].map(int x {\n\tif x > 1 { return x }\n\treturn none\n}))",
    ),
    (
        "print(gen(?int() { return 2 }))",
        "print(gen(() { return 2 }))",
    ),
    (
        "print([1].map(int a { return f64(int b) { return 1 / 2 } })[0](5))",
        "print([1].map(int a { return int b { return 1 / 2 } })[0](5))",
    ),
];

#[test]
fn a_return_type_that_nothing_else_tells_has_no_fix_and_a_hint_at_a_variable() {
    for (with, without) in NEEDED {
        let (with, without) = (program(with), program(without));
        let found = dif::check_source(&with);
        assert_eq!(ids(&found), [LONG_LITERAL], "{with}");
        let hint = found[0].hint.as_deref().unwrap();
        assert!(
            hint.starts_with("declare a variable with the type first and write "),
            "{hint}"
        );
        assert_eq!(dif::fix_source("main.dif", &with, true).0, with);
        // without it the program is wrong or `dif fix` would have changed what it means
        assert_ne!(dif::check_source(&without), found);
    }
}

#[test]
fn a_program_with_another_error_does_not_get_this_one() {
    let long = "print([1].filter(bool(int x) { return x > 1 }))";
    for (other, id) in [
        ("print(gone)", "R4.unknown_name"),
        ("int n = \"a\"\nprint(n)", "R8.type_mismatch"),
        ("print(1);", "L3.semicolon"),
    ] {
        let found = dif::check_source(&program(&format!("{long}\n{other}")));
        assert_eq!(ids(&found), [id]);
    }
}

/// `?T` of an instance with `?int` is `??int`: one text, two meanings of `some`.
#[test]
fn a_literal_in_generic_text_is_judged_for_all_instances_together() {
    let generic = |literal: &str| {
        format!("[]?T wrap[T]([]T xs) {{\n\treturn xs.map({literal})\n}}\n\nvoid main() {{\n\t?int o = 3\n\tprint(wrap([1]))\n\tprint(wrap([o]))\n}}\n")
    };
    let needless = generic("?T(T x) { return some(x) }");
    let found = dif::check_source(&needless);
    assert_eq!(ids(&found), [LONG_LITERAL]);
    assert!(found[0].msg.contains("`?T`"), "{:?}", found[0]);
    let want = "[some(1)]\n[some(some(3))]\n";
    assert_eq!(printed("generic", &fixed(&needless)).as_deref(), Some(want));
    let by_place = generic("?T(T x) { return x }");
    assert_eq!(
        printed("generic-place", &fixed(&by_place)).as_deref(),
        Some(want)
    );
}

/// The outer type can go only while the inner one stays, so the inner literal is no error; with
/// many such pairs the search for them has an end and `dif fix` still gets everywhere.
#[test]
fn only_the_types_that_can_go_together_are_errors() {
    let pair = |outer: &str| {
        format!("print([1].map({outer} {{ return f64(int b) {{ return 1 }} }})[0](2))\n")
    };
    let one = program(&pair("Rate(int a)"));
    let found = fixable(&one);
    assert_eq!(ids(&found), [LONG_LITERAL]);
    assert!(found[0].msg.contains("`Rate`"), "{:?}", found[0]);
    assert_eq!(after_fix(&one), (program(&pair("int a")), 1));
    assert_eq!(
        after_fix(&program(&pair("Rate(int a)").repeat(40))),
        (program(&pair("int a").repeat(40)), 40)
    );
}

const NEEDS_IT: [&str; 2] = [
    "print(gen(f64() { return 1 }))",
    "print([1].map(?int(int x) { return none }))",
];
const NEEDS_IT_NOT: &str = "print(gen(int() { return 1 }))";

/// The lines of `main` with a type that the fix takes away.
fn lines_of(body: &str) -> Vec<u32> {
    let found = fixable(&program(body));
    let before = HEAD.lines().count() as u32 + 1;
    found.iter().map(|d| d.pos.line - before).collect()
}

#[test]
fn an_error_does_not_depend_on_the_literals_of_other_statements() {
    for needed in NEEDS_IT {
        let many = [needed; 100].join("\n");
        assert_eq!(lines_of(&format!("{many}\n{NEEDS_IT_NOT}")), [101]);
        assert_eq!(lines_of(&format!("{NEEDS_IT_NOT}\n{many}")), [1]);
    }
    let mixed = [NEEDS_IT[0], NEEDS_IT_NOT, NEEDS_IT[1]].join("\n");
    assert_eq!(lines_of(&mixed), [2]);
}

#[test]
fn one_run_of_fix_ends_with_all_needed_and_no_needless_types() {
    let with = |needless: &str| {
        let three = [NEEDS_IT[0], needless, NEEDS_IT[1], needless].join("\n");
        program(&[three.as_str(); 50].join("\n"))
    };
    let want = with("print(gen(() { return 1 }))");
    assert_eq!(after_fix(&with(NEEDS_IT_NOT)), (want, 100));
}

/// In one statement a type may be needed only because another one goes.
#[test]
fn a_needless_type_beside_a_needed_one_in_a_statement_is_an_error() {
    let chain = "print([1]\n\t.map(f64(int x) { return 1 })\n\t.map(f64(f64 y) { return y }))";
    assert_eq!(lines_of(chain), [3]);
    let ten = format!(
        "{}{}",
        "gen(f64() { return 1 }) > 0",
        " &&\n\tgen(int() { return 1 }) > 0".repeat(9)
    );
    assert_eq!(lines_of(&format!("print({ten})")), Vec::from_iter(2..=10));
    let inner = "print([1].map(?int(int a) {\n\tprint(gen(int() { return a }))\n\treturn a\n}))";
    assert_eq!(lines_of(inner), [2]);
    let needed = NEEDS_IT.join("\n");
    let block = format!("void() f = void() {{\n{needed}\n{NEEDS_IT_NOT}\n{needed}\n}}\nf()");
    assert_eq!(lines_of(&block), [1, 4]);
}

/// The value of an inner literal belongs to the statement around the outer one.
#[test]
fn a_needless_type_inside_a_needed_one_is_an_error() {
    let both = "print([1].map(?(int(int))(int a) {\n\treturn int(int b) { return b }\n}).len())";
    assert_eq!(lines_of(both), [2]);
}

/// A call with a needed type makes another instance without it, and that is no reason to keep the
/// types in the generic text.
#[test]
fn an_error_in_generic_text_does_not_depend_on_its_callers() {
    let src = |callers: &str| {
        let twice = "[]T twice[T](T x): [1, 2].map(T(int n) { return x })\n\n";
        format!("{twice}{}", program(callers))
    };
    for callers in ["print(twice(1))", "print(twice(gen(f64() { return 1 })))"] {
        let found = fixable(&src(callers));
        assert_eq!((ids(&found), found[0].pos.line), (vec![LONG_LITERAL], 1));
    }
}

/// While the checker looks for the type of a nested call it can make an instance nobody calls.
#[test]
fn an_unused_instance_is_no_reason_to_keep_a_type() {
    let nested = "print([1].map(?int(int a) {\n\treturn gen(?int() {\n\t\treturn gen(?int() { return none })\n\t})\n})[0])";
    let other = "print(gen(str() { return \"a\" }))";
    assert_eq!(lines_of(&format!("{nested}\n{other}")), [1, 2, 6]);
    assert_eq!(after_fix(&program(nested)).1, 1);
}

/// The type of the elements is wrong at the variable of the loop.
#[test]
fn a_needed_type_in_the_head_of_a_loop_stays_alone() {
    let head = "for f64 x in [gen(f64() { return 1 })] { print(x) }";
    assert_eq!(lines_of(&format!("{head}\n{NEEDS_IT_NOT}")), [2]);
}

#[test]
fn a_needless_type_in_the_default_of_a_field_is_an_error() {
    let src = "struct Step {\n\tint(int) next = int(int x) { return x }\n}\n\n";
    let src = format!(
        "{src}{}",
        program(&format!("print(Step{{}}.next(1))\n{}", NEEDS_IT[0]))
    );
    let found = fixable(&src);
    assert_eq!((ids(&found), found[0].pos.line), (vec![LONG_LITERAL], 2));
}

/// The files of a program, and how often one of them is looked for.
struct Counted {
    files: dif::Memory,
    looks: AtomicUsize,
}

impl dif::Source for Counted {
    fn identity(&self, path: &Path) -> std::io::Result<PathBuf> {
        self.looks.fetch_add(1, Ordering::Relaxed);
        self.files.identity(path)
    }

    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        self.files.read(path)
    }
}

/// How often the whole program is checked: every check looks for the module `lib` again.
fn checks(body: &str) -> usize {
    let looks = |body: &str| {
        let lib = "pub int one(): 1\n";
        let source = Counted {
            files: dif::Memory([("lib.dif".to_string(), lib.into())].into()),
            looks: AtomicUsize::new(0),
        };
        let main = format!(
            "use lib\n\n{}",
            program(&format!("print(lib.one())\n{body}"))
        );
        let start = dif::Start::single("main.dif", main.as_bytes());
        dif::check_program(&start, &source, false);
        source.looks.into_inner()
    };
    let one = looks("");
    assert!(one > 0);
    looks(body) / one
}

#[test]
fn the_number_of_checks_does_not_grow_with_the_number_of_literals() {
    let [f64_from_int, none] = NEEDS_IT;
    let mixed = [f64_from_int, NEEDS_IT_NOT, none].join("\n");
    for (body, most) in [
        ("", 1),
        (f64_from_int, 2),
        (none, 2),
        (NEEDS_IT_NOT, 2),
        (&mixed, 4),
    ] {
        assert_eq!(checks(body), most, "{body}");
        assert_eq!(checks(&[body; 100].join("\n")), most, "100 times {body}");
    }
}

#[test]
fn many_needed_types_in_one_statement_take_few_checks() {
    let all = |n: usize| {
        format!(
            "print({})",
            vec!["gen(f64() { return 1 }) > 0"; n].join(" && ")
        )
    };
    assert_eq!(checks(&all(4)), 6);
    assert_eq!(checks(&all(100)), 6);
}

#[test]
fn every_command_reports_it_and_fix_rewrites_the_module_too() {
    let dir = Dir::new("commands");
    let lib = "pub []int more([]int xs): xs.map(int(int x) { return x + 1 })\n";
    let main = "use lib\n\nvoid main() {\n\tprint(lib.more([1]))\n}\n\ntest \"more\" {\n\tassert(lib.more([1]) == [2])\n}\n";
    dir.write("lib.dif", lib);
    dir.write("main.dif", main);
    let said = "lib.dif:1:34: error[R26]: this function literal names its return type `int`, but a literal never does\n  hint: write int x: x + 1\n";
    for (command, code) in [("check", 1), ("run", 1), ("build", 1), ("test", 2)] {
        let (got, _, err) = dir.dif(&[command, "main.dif"]);
        assert_eq!(
            (got, err.contains(said)),
            (Some(code), true),
            "{command}: {err}"
        );
    }
    assert_eq!(dir.dif(&["fix", "."]).0, Some(0));
    assert_eq!(dir.read("lib.dif"), lib.replace("int(int x) {", "int x {"));
    assert_eq!(
        dir.dif(&["run", "main.dif"]),
        (Some(0), "[2]\n".to_string(), String::new())
    );
}

/// Behind the `:` of `int x: x` the value would take the rest of the line.
#[test]
fn the_hint_shows_a_block_where_more_follows_the_literal() {
    let src = program(
        "int(int) f = int x: x\nprint(f == int(int x) { return x } || true)\nprint(f(1)) // end",
    );
    let found = dif::check_source(&src);
    assert_eq!(ids(&found), [LONG_LITERAL]);
    assert_eq!(found[0].hint.as_deref(), Some("write int x { … }"));
    assert_eq!(printed("more", &fixed(&src)).as_deref(), Some("true\n1\n"));
    let src = program("int(int) f = int(int x) { return x } // end\nprint(f(1))");
    let found = dif::check_source(&src);
    assert_eq!(found[0].hint.as_deref(), Some("write int x: x"));
}

/// The hint never shows a line that is longer than a short one or itself wrong.
#[test]
fn the_hint_shows_a_block_for_a_long_and_for_a_nested_body() {
    let nested = "print([1].map([]int(int x) { return [x].map(int(int y) { return x + y }) }))";
    let long = format!(
        "print([1].map(int(int x) {{ return x{} }}))",
        " + x".repeat(20)
    );
    for (body, hints) in [
        (nested, vec!["write int x { … }", "write int y: x + y"]),
        (&long, vec!["write int x { … }"]),
    ] {
        let found = dif::check_source(&program(body));
        let got: Vec<_> = found.iter().filter_map(|d| d.hint.as_deref()).collect();
        assert_eq!(got, hints);
    }
}

/// The program without the types is one with new texts of its modules, too.
#[test]
fn the_types_of_a_module_go_only_as_far_as_they_can() {
    let lib = "pub typedef f64(int) Rate\n\npub []Rate rates([]int xs) {\n\treturn xs.map(Rate(int a) { return f64(int b) { return 1 } })\n}\n";
    let main = "use lib\n\nvoid main() {\n\tprint(lib.rates([1])[0](2))\n}\n";
    let modules = dif::Memory([("lib.dif".to_string(), lib.into())].into());
    let start = dif::Start::single("main.dif", main.as_bytes());
    let found = with_fix(dif::check_program(&start, &modules, false).diags);
    let got: Vec<_> = (found.iter())
        .map(|d| (&*d.file, d.id, d.pos.line, d.pos.col))
        .collect();
    assert_eq!(
        got,
        [
            ("lib.dif", LONG_LITERAL, 4, 16),
            ("lib.dif", LONG_LITERAL, 4, 37)
        ]
    );
}

#[test]
fn a_needed_type_in_a_module_does_not_hide_a_needless_one() {
    let map = |literal: &str| format!("[1].map({literal}).len()");
    let (needed, needless) = (
        map("?int(int a) { return none }"),
        map("int(int a) { return a }"),
    );
    let lib = format!("pub int one(): {needed}\n\npub int two(): {needless}\n");
    let main = format!(
        "use lib\n\nvoid main() {{\n\tprint(lib.one() + lib.two())\n\tprint({needless})\n}}\n"
    );
    let modules = dif::Memory([("lib.dif".to_string(), lib.into())].into());
    let start = dif::Start::single("main.dif", main.as_bytes());
    let found = with_fix(dif::check_program(&start, &modules, false).diags);
    let got: Vec<_> = found.iter().map(|d| (&*d.file, d.id, d.pos.line)).collect();
    assert_eq!(
        got,
        [("main.dif", LONG_LITERAL, 5), ("lib.dif", LONG_LITERAL, 3)]
    );
}

#[test]
fn a_value_that_does_not_fit_or_has_no_type_is_reported_at_the_value() {
    let typed = "declare a variable with the type first, for example";
    for (body, id, col, hint) in [
        ("[]str a = [1].map(int x: x)", "R8.type_mismatch", 27, None),
        (
            "[]str a = conv([1], int x: x)",
            "R8.type_mismatch",
            29,
            None,
        ),
        (
            "print([1].map(int x: none))",
            "R12.none_place",
            23,
            Some(format!("{typed} []?int xs = [1].map(int x: none)")),
        ),
        (
            "print([1].map(int x: []))",
            "R8.empty_list_place",
            23,
            Some(format!("{typed} [][]int xs = [1].map(int x: [])")),
        ),
    ] {
        let found = dif::check_source(&program(body));
        let got: Vec<_> = (found.iter())
            .map(|d| (d.id, d.pos.col, d.hint.clone()))
            .collect();
        assert_eq!(got, [(id, col, hint)], "{body}");
    }
}
