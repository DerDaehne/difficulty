//! Generic calls and `==` nested deeply (R27): the check looks at each argument once, so it ends
//! in time, and says the same as for a flat program.

use std::process::Command;
use std::time::Duration;

const DECLS: &str = "enum Tree[T] {
	Empty
	Leaf(T v)
	Node(Tree[T] l, T v)
}

struct Box[T] {
	T v
}

T id[T](T x) {
	return x
}

T min_of[ordered T](T a, T b) {
	if a < b {
		return a
	}
	return b
}

T second[T](T a, T b) {
	return b
}

T apply[T](T() f) {
	return f()
}

Box[T] wrap[T](T a) {
	return Box{v: a}
}

";

type Message = (&'static str, u32, Option<String>);

fn program(statement: &str) -> String {
    format!("{DECLS}void main() {{\n\tint n = 1\n\t{statement}\n}}\n")
}

/// The id, column and hint of each message about `statement`. Far above the time of a check that
/// grows with the depth, and never enough for one that doubles with each level.
fn messages(statement: &str) -> Vec<Message> {
    let src = program(statement);
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let of = |d: dif::diag::Diag| (d.id, d.pos.col, d.hint);
        send.send(dif::check_source(&src).into_iter().map(of).collect())
    });
    let limit = Duration::from_secs(5);
    let found = receive.recv_timeout(limit);
    found.unwrap_or_else(|_| panic!("no answer in {limit:?}: {statement}"))
}

/// `open` and `close` around `inner`, `depth` times.
fn nested(depth: usize, open: &str, inner: &str, close: &str) -> String {
    format!("{}{inner}{}", open.repeat(depth), close.repeat(depth))
}

fn run(main_and_more: &str) -> String {
    let c = dif::compile("main.dif", format!("{DECLS}{main_and_more}").as_bytes());
    let c = c.unwrap_or_else(|d| panic!("{d:#?}"));
    static RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let k = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dif-nested-{}-{k}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (c_file, exe) = (dir.join("main.c"), dir.join("main"));
    std::fs::write(&c_file, c).unwrap();
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let mut build = Command::new(cc);
    build.args([
        "-std=c11",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-ffp-contract=off",
    ]);
    let built = build.arg("-o").arg(&exe).arg(&c_file).arg("-lm").output();
    let built = built.unwrap();
    let ran = built.status.success().then(|| Command::new(&exe).output());
    std::fs::remove_dir_all(&dir).unwrap();
    let ran = ran.unwrap_or_else(|| panic!("{}", String::from_utf8_lossy(&built.stderr)));
    let ran = ran.unwrap();
    assert!(ran.status.success(), "{:?}", ran.status);
    String::from_utf8(ran.stdout).unwrap()
}

#[test]
fn a_call_in_forty_calls_is_checked_in_time() {
    let sum = format!("print({} + n)", nested(40, "id(", "n", ")"));
    assert_eq!(messages(&sum), []);
    let bound = format!("print({})", nested(40, "min_of(", "n", ", n)"));
    assert_eq!(messages(&bound), []);
}

#[test]
fn a_call_with_a_type_that_grows_is_checked_in_time() {
    let boxes = format!("print({})", nested(20, "wrap(", "n", ")"));
    assert_eq!(messages(&boxes), []);
}

#[test]
fn a_call_through_a_module_is_checked_in_time() {
    let dir = std::env::temp_dir().join(format!("dif-nested-module-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let lib = "pub T id[T](T x) {\n\treturn x\n}\n";
    let call = nested(40, "lib.id(", "n", ")");
    let main = format!("use lib\n\nvoid main() {{\n\tint n = 1\n\tprint({call} + n)\n}}\n");
    std::fs::write(dir.join("lib.dif"), lib).unwrap();
    std::fs::write(dir.join("main.dif"), main).unwrap();
    let mut check = Command::new(env!("CARGO_BIN_EXE_dif"));
    let check = check.args(["check", "main.dif"]).current_dir(&dir);
    let mut child = check.spawn().unwrap();
    let end = std::time::Instant::now() + Duration::from_secs(5);
    while child.try_wait().unwrap().is_none() && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    // fails for a child that has ended
    let _ = child.kill();
    let code = child.wait().unwrap().code();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(code, Some(0));
}

#[test]
fn a_function_literal_in_twenty_others_is_checked_in_time() {
    let calls = nested(20, "id(apply(int() { return ", "n", " }))");
    assert_eq!(messages(&format!("print({calls})")), []);
}

#[test]
fn equality_in_twenty_equalities_is_checked_in_time() {
    let left = nested(19, "id(", "id(n) == id(n)", ") == id(true)");
    assert_eq!(messages(&format!("print({left})")), []);
    let right = nested(20, "id(true) == id(", "n == n", ")");
    assert_eq!(messages(&format!("print({right})")), []);
}

/// The columns are those of the innermost expression, or of the outermost call.
#[test]
fn an_error_deep_inside_is_one_message() {
    let declare = "declare a variable with the type first: ";
    let mut wrong: Vec<(String, Message)> = Vec::new();
    for depth in [6, 40] {
        let inner = 8 + 3 * depth as u32;
        let print = |x: &str| format!("print({} + n)", nested(depth, "id(", x, ")"));
        let no_type = nested(depth, "id(", "n + \"a\"", ")");
        wrong.extend([
            (
                print("m"),
                ("R4.unknown_name", inner, Some("did you mean n?".into())),
            ),
            (
                print("n + \"a\""),
                (
                    "R27.type_arg_missing",
                    8,
                    Some(format!("{declare}… x = {no_type}")),
                ),
            ),
            (
                print("id[int](n)"),
                ("R27.type_arg_inferred", inner + 2, Some("id(n)".into())),
            ),
        ]);
    }
    for (statement, message) in wrong {
        assert_eq!(messages(&statement), [message], "{statement}");
    }
}

/// Neither operand can be the place of the other here, at any level.
#[test]
fn an_error_deep_inside_equality_is_one_message() {
    for depth in [3, 20] {
        let at = 8 + 3 * depth as u32;
        for (inner, id, col) in [
            ("m", "R4.unknown_name", at),
            ("id[int](n)", "R27.type_arg_inferred", at + 2),
        ] {
            let equal = nested(depth, "id(", inner, ") == id(true)");
            let statement = format!("print({})", equal.replacen("true", "n", 1));
            let found = messages(&statement);
            let places: Vec<_> = found.iter().map(|m| (m.0, m.1)).collect();
            assert_eq!(places, [(id, col)], "{statement}");
        }
    }
}

/// A name is reported once: the second look at `m` has nothing to say, so the call around it is
/// told apart from the one that was reported.
#[test]
fn a_look_after_a_name_was_reported_is_a_new_one() {
    let found = messages("print(Tree.Node(m, 1) == wrap(m))");
    let ids: Vec<_> = found.iter().map(|m| m.0).collect();
    assert_eq!(ids, ["R4.unknown_name", "R27.type_arg_missing"]);
}

/// The look has no place and finds an `int`; the check at the place finds an `f64`.
#[test]
fn a_literal_takes_the_type_of_its_place_after_the_look() {
    let half = "void half[T](T x) {\n\tf64 v = id(min_of(7, 9))\n\tprint(v / 2)\n}\n\n";
    let main = "void main() {\n\thalf(\"s\")\n\tf64 a = id(id(second(3, 7)))\n\tint b = id(id(second(3, 7)))\n\tprint(a / 2)\n\tprint(b / 2)\n\tprint(id(second(1.5, id(3))) / 2)\n}\n";
    assert_eq!(run(&format!("{half}{main}")), "3.5\n3.5\n3\n1.5\n");
}

#[test]
fn a_function_literal_in_nested_calls_keeps_what_it_captures() {
    let main = "void main() {\n\tint n = 4\n\tint a = id(id(apply(int() { return id(id(n) + 1) })))\n\tn = 5\n\tint b = id(id(apply(int() { return id(id(n) + 1) })))\n\tf64 c = id(apply(f64() {\n\t\tf64 m = id(id(3))\n\t\treturn id(id(m)) / 2\n\t}))\n\tprint(\"{a} {b} {c}\")\n}\n";
    assert_eq!(run(main), "5 6 1.5\n");
}
