//! Examples (R18): `// worth(3, 2.5) == 7.5` directly above a function is checked by `dif test`.

use std::path::PathBuf;

mod dif_command;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str, files: &[(&str, &str)]) -> Dir {
        let dir = std::env::temp_dir().join(format!("dif-example-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (path, text) in files {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Dir(dir)
    }

    /// Runs `dif <args>` in the directory: (stdout, stderr, exit code).
    fn dif(&self, args: &[&str]) -> (String, String, i32) {
        let mut dif = dif_command::dif();
        let r = dif.current_dir(&self.0).args(args).output().unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        let code = r.status.code().unwrap_or(-1);
        (text(&r.stdout), text(&r.stderr), code)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `dif <args> main.dif` for a program of one file.
fn run(name: &str, src: &str, command: &str, more: &[&str]) -> (String, String, i32) {
    let dir = Dir::new(name, &[("main.dif", src)]);
    dir.dif(&[&[command, "main.dif"], more].concat())
}

const GOOD: &str = "struct Point {
	int x
	int y = 0
}

// What a position in the cart costs.
// worth(3, 2.5) == 7.5
// worth(0, 0.1 + 0.2) == 0.0
pub f64 worth(int n, f64 price): f64(n) * price

// half(4) == 2
//half(3) == err \"odd\" // three is odd
int|str half(int n) {
	if n % 2 == 1: return err \"odd\"
	return n / 2
}

test \"worth(3, 2.5) == 7.5\" {
	assert(worth(1, 1.0) == 1.0)
}

// Point{x: 1, y: 2}.len() == 3
int Point.len(): self.x + self.y

// first([7, 8]) == 7
// first([\"ä {1 + 1}\"]) == \"ä 2\"
?T first[T]([]T xs) {
	if xs.len() == 0: return none
	return xs[0]
}

// call(int x: x + 1) == 2
// call(int x: x + 1) == 2
int call(int(int) f): f(1)

extern \"math.h\" {
	// sqrt(4.0) == 2.0
	f64 sqrt(f64 x)
}
";

#[test]
fn examples_of_every_kind_of_function_run_in_the_order_of_the_file() {
    let (out, err, code) = run("good", GOOD, "test", &["--all"]);
    let want = "\
ok   main.dif:7 example `worth(3, 2.5) == 7.5`
ok   main.dif:8 example `worth(0, 0.1 + 0.2) == 0.0`
ok   main.dif:11 example `half(4) == 2`
ok   main.dif:12 example `half(3) == err \"odd\"`
ok   main.dif:18 test \"worth(3, 2.5) == 7.5\"
ok   main.dif:22 example `Point{x: 1, y: 2}.len() == 3`
ok   main.dif:25 example `first([7, 8]) == 7`
ok   main.dif:26 example `first([\"ä {1 + 1}\"]) == \"ä 2\"`
ok   main.dif:32 example `call(int x: x + 1) == 2`
ok   main.dif:33 example `call(int x: x + 1) == 2`
ok   main.dif:37 example `sqrt(4.0) == 2.0`
test result: 11 passed, 0 failed (10 examples)
";
    assert_eq!((out.as_str(), err.as_str(), code), (want, "", 0));
}

#[test]
fn the_filter_finds_examples_and_only_those_that_ran_are_counted() {
    let (out, _, code) = run("filter", GOOD, "test", &["first", "--all"]);
    let want = "\
ok   main.dif:25 example `first([7, 8]) == 7`
ok   main.dif:26 example `first([\"ä {1 + 1}\"]) == \"ä 2\"`
test result: 2 passed, 0 failed (2 examples)
";
    assert_eq!((out.as_str(), code), (want, 0));
}

const WRONG: &str = "// What a position costs.
// worth(3, 2.5) == 8.5
//   worth(1, 2.0) == 2.0
f64 worth(int n, f64 price): f64(n) * price

// share(6, 0) == 1
// share(6, 3) == 2
int share(int all, int of): all / of

// loud(\"a\") == \"b\"
str loud(str s) {
	print(\"said {s}\")
	return s
}
";

#[test]
fn a_wrong_example_and_a_panic_fail_only_themselves_with_place_and_values() {
    let (out, err, code) = run("wrong", WRONG, "test", &[]);
    let want = "\
FAIL main.dif:2 example `worth(3, 2.5) == 8.5`
    main.dif:2:4: assertion failed: worth(3, 2.5) == 8.5
        worth(3, 2.5) = 7.5
FAIL main.dif:6 example `share(6, 0) == 1`
    main.dif:8:33: panic: division by zero
FAIL main.dif:10 example `loud(\"a\") == \"b\"`
    main.dif:10:4: assertion failed: loud(\"a\") == \"b\"
        loud(\"a\") = \"a\"
    output:
        said a
test result: 2 passed, 3 failed (5 examples)
";
    assert_eq!((out.as_str(), err.as_str(), code), (want, "", 1));
}

#[test]
fn json_tells_examples_from_tests() {
    let src = "// one() == 2\nint one(): 1\n\ntest \"t\" {\n\tassert(one() == 1)\n}\n";
    let (out, _, code) = run("json", src, "test", &["--json"]);
    let want = "{\"tests\":[\
{\"kind\":\"example\",\"file\":\"main.dif\",\"line\":1,\"name\":\"one() == 2\",\"status\":\"fail\",\
\"failure\":{\"kind\":\"assert\",\"line\":1,\"column\":4,\"offset\":3,\
\"message\":\"assertion failed: one() == 2\",\
\"values\":[{\"expr\":\"one()\",\"value\":\"1\"}],\"output\":\"\"}},\
{\"kind\":\"test\",\"file\":\"main.dif\",\"line\":4,\"name\":\"t\",\"status\":\"ok\"}],\
\"passed\":1,\"failed\":1,\"examples\":1}\n";
    assert_eq!((out.as_str(), code), (want, 1));
}

#[test]
fn examples_of_modules_call_their_own_function_by_its_name() {
    let circle = "// area(2.0) == 12.0\npub f64 area(f64 r): double(r) * 3.0\n\n\
                  // double(2.0) == 4.0\nf64 double(f64 r): r * 2.0\n";
    let main = "use geo.circle\n\n// twice(1.0) == circle.area(2.0)\n\
                f64 twice(f64 r): circle.area(r) * 2.0\n";
    let files = [("geo/circle.dif", circle), ("main.dif", main)];
    let (out, err, code) = Dir::new("modules", &files).dif(&["test", ".", "--all"]);
    let want = "\
ok   geo/circle.dif:1 example `area(2.0) == 12.0`
ok   geo/circle.dif:4 example `double(2.0) == 4.0`
ok   main.dif:3 example `twice(1.0) == circle.area(2.0)`
test result: 3 passed, 0 failed (3 examples)
";
    assert_eq!((out.as_str(), err.as_str(), code), (want, "", 0));
}

const WORTH: &str = "f64 worth(int n, f64 price): f64(n) * price\n";
const LEN: &str = "struct P {\n\tint x\n}\n\n// @\nint P.len(): self.x\n";
const ONLY: &str = "an example is one call, `==` and one value; anything more belongs in a `test`";

/// A comment above `worth` (or a whole program), and place, id, message and hint of its error.
type Broken<'a> = (&'a str, &'a str, &'a str, &'a str, &'a str);

const BROKEN: &[Broken] = &[
    ("// worth(3, 2.5 == 7.5", "1:4", "R18.example_form",
        "the `(` of this example of `worth` is never closed", ONLY),
    ("// worth(3, 2.5) = 7.5", "1:18", "R18.example_form",
        "this example of `worth` has `=` where `==` belongs",
        "write `==` between the call and the value"),
    ("// worth(3, 2.5) ==", "1:18", "R18.example_form",
        "this example of `worth` has no value behind `==`", "write the value the call gives"),
    ("// Costs.\n// worth(3,\n//   2.5) == 7.5", "2:4", "R18.example_form",
        "this example of `worth` spans more than one line",
        "write it in one line, or write a `test`"),
    ("// worth(3, 2.5)\n//   == 7.5", "1:4", "R18.example_form",
        "this example of `worth` spans more than one line",
        "write it in one line, or write a `test`"),
    ("// worth(3, 2.5).round() == 8", "1:17", "R18.example_form",
        "this example goes on behind the call of `worth`", ONLY),
    ("// worth(3, 2.5) + 1.0 == 8.5", "1:18", "R18.example_form",
        "this example goes on behind the call of `worth`", ONLY),
    ("// worth(3, 2.5) == 7.5 && true", "1:25", "R18.example_form",
        "this example of `worth` has more than one comparison", ONLY),
    ("// wroth(3, 2.5) == 7.5", "1:4", "R18.example_place",
        "this example calls `wroth`, but stands above `worth`",
        "an example calls the function below it: `worth(…)`"),
    ("// shop.worth(3, 2.5) == 7.5", "1:4", "R18.example_place",
        "this example calls `worth` on a value or a module",
        "write `worth(…)`, as in the file itself"),
    ("// worth(3, 2.5) == 7.5\n", "1:4", "R18.example_place",
        "this example does not stand directly above `worth`",
        "move it into the comment right above `worth`"),
    ("// worth(3, 2.5) == 7.5 for all", "1:25", "S1.expected_op",
        "expected the end of this example, found `for`",
        "end the line behind the value; a sentence starts with another word"),
    ("// worth(3, 2.5) == \"7.5", "1:21", "L5.string_unclosed",
        "this example does not compile: string is not closed on this line",
        "add `\"` at the end of the string"),
    ("// worth(3) == 7.5", "1:4", "R8.arg_count",
        "this example does not compile: `worth` takes 2 arguments, found 1", ONLY),
    ("// worth(3, 2.5) == some(7.5)", "1:21", "R12.some_value",
        "this example does not compile: `some(7.5)` is used as a value, but `some` works only in a case of a switch",
        "write the value itself: worth(3, 2.5) == 7.5"),
];

/// The one message of `dif test --json`: (`line:col`, id, message, hint).
fn message(name: &str, src: &str) -> [String; 4] {
    let (out, err, code) = run(name, src, "test", &["--json"]);
    assert_eq!((code, out.lines().count()), (2, 1), "{src}\n{out}{err}");
    assert!(!out.contains("\"fix\""), "{out}");
    let field = |key: &str| {
        let rest = out.split_once(&format!("\"{key}\":")).unwrap().1;
        let text = rest.trim_start_matches('"');
        let quoted = text.len() < rest.len();
        let end = if quoted {
            text.replace("\\\"", "__").find('"')
        } else {
            text.find(',')
        };
        text[..end.unwrap()].replace("\\\"", "\"")
    };
    let place = format!("{}:{}", field("line"), field("col"));
    [place, field("id"), field("message"), field("hint")]
}

#[test]
fn a_line_that_starts_like_an_example_and_is_none_is_an_error() {
    for (comment, place, id, msg, hint) in BROKEN {
        let src = format!("{comment}\n{WORTH}");
        assert_eq!(
            message("broken", &src),
            [*place, *id, *msg, *hint],
            "{comment}"
        );
        // a comment never decides whether a program is right
        let (out, err, code) = run("broken-check", &src, "check", &[]);
        assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0), "{comment}");
    }
}

#[test]
fn examples_that_do_not_fit_their_function_say_why() {
    let no_receiver = LEN.replace('@', "len() == 1");
    let renamed = LEN.replace('@', "P{x: 1}.size() == 1");
    let changes =
        "// grow([1]) == 2\nint grow(mut []int xs) {\n\txs.push(1)\n\treturn xs.len()\n}\n";
    let steps = "struct C {\n\tint n\n}\n\n// C{n: 1}.up() == 2\n\
                 int C.up(mut self) {\n\tself.n += 1\n\treturn self.n\n}\n";
    for (src, place, id, msg, hint) in [
        (
            "// say(1) == 1\nvoid say(int n): print(n)\n",
            "1:4",
            "R18.example_function",
            "`say` gives no value, so an example cannot compare one",
            "write a `test`",
        ),
        (
            changes,
            "1:4",
            "R18.example_function",
            "`grow` changes a variable, and an example has none",
            "write a `test`",
        ),
        (
            steps,
            "5:4",
            "R18.example_function",
            "`up` changes a variable, and an example has none",
            "write a `test`",
        ),
        (
            &no_receiver,
            "5:4",
            "R18.example_place",
            "this example calls `len` without a value in front of it",
            "`len` is a method: put a value of the type P in front",
        ),
        (
            &renamed,
            "5:4",
            "R18.example_place",
            "this example calls `size`, but stands above `len`",
            "an example calls the function below it: `len(…)`",
        ),
    ] {
        assert_eq!(message("unfit", src), [place, id, msg, hint], "{src}");
    }
}

#[test]
fn sentences_about_a_function_are_no_examples() {
    let sentences = [
        "worth(n, p) grows with n: if a == b, so does it.",
        "worth(n, p). True if a == b",
        "worth(n, p) - true if a == b",
        "worth(n, p) is n times p",
        "worth(n, p)",
        "worth (the price) matters",
        "worth",
        "worth, unlike half(3) == 1, is fine.",
        "As in worth(3, 2.5) == 1.0",
        "e.g. xs.len() == 0",
        "xs.len() == 0",
        "`worth(3, 2.5)` == 1.0",
    ];
    for sentence in sentences {
        let src = format!("// {sentence}\n{WORTH}");
        let (out, err, code) = run("sentence", &src, "test", &[]);
        assert_eq!(
            (out.as_str(), err.as_str(), code),
            ("", "error: no tests found\n", 1),
            "{sentence}"
        );
    }
    // not in a comment of its own, and in the text of a string
    let src = format!(
        "{WORTH}\nconst str S = `\n// worth(3, 2.5) == 1.0\n`\n\n\
         const int N = 1 // worth(3, 2.5) == 1.0\nint two(): N\n\n\
         void main() {{\n\t// worth(3, 2.5) == 1.0\n\tprint(1)\n}}\n"
    );
    let (_, err, _) = run("no-comment", &src, "test", &[]);
    assert_eq!(err, "error: no tests found\n");
}

#[test]
fn an_error_in_the_code_reads_as_in_check() {
    let src = "// one() == 1\nint one(): \"a\"\n";
    let (_, in_check, _) = run("code-check", src, "check", &[]);
    let (_, in_test, code) = run("code-test", src, "test", &[]);
    assert!(in_check.contains("main.dif:2:12"), "{in_check}");
    assert_eq!(
        (in_test.strip_prefix(in_check.trim_end()).map(|_| ()), code),
        (Some(()), 2)
    );
}

#[test]
fn fix_leaves_an_example_alone() {
    let src = format!("// worth(3, 2.5) == some(7.5)\n{WORTH}");
    let dir = Dir::new("fix", &[("main.dif", &src)]);
    let (_, _, code) = dir.dif(&["fix", "main.dif"]);
    let after = std::fs::read_to_string(dir.0.join("main.dif")).unwrap();
    assert_eq!((code, after), (0, src));
}

#[test]
fn the_examples_of_the_standard_library_hold() {
    let mut src = String::new();
    let mut tests = String::new();
    let mut count = 0;
    for page in dif::doc::pages().iter().filter(|p| p.is_module) {
        let call = format!("    {}.", page.name);
        let lines = page.groups.iter().flat_map(|g| &g.about);
        let examples: Vec<&String> = lines
            .filter(|l| l.starts_with(&call) && l.contains(") == "))
            .collect();
        if !examples.is_empty() {
            src += &format!("use std.{}\n", page.name);
        }
        for example in examples {
            count += 1;
            tests += &format!("\ntest \"{count}\" {{\n\tassert({})\n}}\n", example.trim());
        }
    }
    let (out, err, code) = run("std", &(src + &tests), "test", &[]);
    let want = format!("test result: {count} passed, 0 failed\n");
    assert_eq!((out, err.as_str(), code), (want, "", 0));
    assert!(count >= 4, "{count}");
}

#[test]
fn doc_shows_an_example_as_code_with_the_name_a_program_calls() {
    let dir = Dir::new("doc", &[("main.dif", "")]);
    let (out, _, code) = dir.dif(&["doc", "fs.join"]);
    let want = "str join(str dir, str name)
    The two parts with exactly one `/` between them; if one is empty, the other.

        fs.join(\"/etc\", \"hosts\") == \"/etc/hosts\"
";
    assert_eq!((out.as_str(), code), (want, 0));
}

const CALLS: &str = "use geo.circle as c
use std.fs

// What a position costs: worth(1, 1.0) is the price.
// worth(3, 2.5) == 7.5
// worth(0, 2.5) == 0.0
f64 worth(int n, f64 price): f64(n) * price

// total([1, 2]) == 3
int total([]int xs, int more = 0): xs.len() + more

// first([7, 8], 0) == 7
T first[T]([]T xs, T other): if xs.len() > 0 { xs[0] } else { other }

// Counts. No example.
int plain(int n): n

struct P {
	int x
}

// P{x: 2}.times(3) == 6
int P.times(int n): self.x * n

void main() {
	P p = P{x: 1}
@
}
";

/// What `dif check` prints for `call` in `main` of `CALLS`, without the place.
fn wrong_call(call: &str) -> String {
    let main = CALLS.replace('@', &format!("\tprint({call})"));
    let circle = "// area(2.0) == 12.0\npub f64 area(f64 r): r * r * 3.0\n";
    let files = [("main.dif", main.as_str()), ("geo/circle.dif", circle)];
    let (_, err, code) = Dir::new("calls", &files).dif(&["check", "main.dif"]);
    assert_eq!(code, 1, "{call}");
    let messages: Vec<String> = (err.lines())
        .map(|l| l.split_once("]: ").map_or(l, |(_, msg)| msg).to_string())
        .collect();
    messages.join("\n")
}

#[test]
fn a_wrong_call_shows_the_first_example_of_the_function() {
    for (call, want) in [
        ("worth(3)", "`worth` takes 2 arguments, found 1\n  example: worth(3, 2.5) == 7.5"),
        ("worth(\"3\", 2.5)", "expected int, found str\n  example: worth(3, 2.5) == 7.5"),
        // once for each call
        ("worth(\"3\", \"2\")", "expected int, found str\n  example: worth(3, 2.5) == 7.5\nexpected f64, found str"),
        // of the function that is called wrongly, not of the one around it or below it
        ("worth(total(\"a\"), 2.5)", "expected []int, found str\n  example: total([1, 2]) == 3"),
        ("worth(total([\"a\"]), 2.5)", "expected int, found str\n  example: total([1, 2]) == 3"),
        ("worth(plain(\"a\"), 2.5)", "expected int, found str"),
        ("plain(1, 2)", "`plain` takes 1 argument, found 2"),
        ("first([1], \"a\")", "`T` is int from `xs`, found str\n  example: first([7, 8], 0) == 7"),
        ("p.times(\"a\")", "expected int, found str\n  example: P{x: 2}.times(3) == 6"),
        ("c.area()", "`area` takes 1 argument, found 0\n  example: c.area(2.0) == 12.0"),
        ("fs.join(\"a\")", "`join` takes 2 arguments, found 1\n  example: fs.join(\"/etc\", \"hosts\") == \"/etc/hosts\""),
        // a value deeper in an argument is not the argument
        ("worth(P{x: \"a\"}.x, 2.5)", "expected int, found str"),
        // the hint comes first
        ("worth(2.5, 2.5)", "expected int, found f64\n  hint: int(2.5)\n  example: worth(3, 2.5) == 7.5"),
    ] {
        assert_eq!(wrong_call(call), want, "{call}");
    }
}

#[test]
fn json_has_the_example_of_a_wrong_call() {
    let src = "// one(1) == 1\nint one(int n): n\n\nvoid main() { print(one()) }\n";
    let (out, _, _) = run("call-json", src, "check", &["--json"]);
    let end = "\"message\":\"`one` takes 1 argument, found 0\",\"example\":\"one(1) == 1\"}\n";
    assert!(out.ends_with(end), "{out}");
}
