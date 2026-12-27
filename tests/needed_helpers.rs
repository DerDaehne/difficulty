//! The generated C has only the helpers and descriptors of types that something refers to. The
//! check reads the C text itself: every declaration at the top level, and the names in its body.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
/// The last line before the code of the program: the runtime and the prelude end here.
const PROGRAM_START: &str = "    dif_eprint_str(s);\n    dif_str_dec(s);\n}\n";
/// Functions every test binary has, whatever its types are.
const TEST_RUNTIME: [&str; 7] = [
    "dif_esc",
    "dif_fail",
    "dif_fail_head",
    "dif_try_fail",
    "dif_expect_fail",
    "dif_has_text",
    "dif_expect_panic",
];

/// The names in C code without text literals, comments and preprocessor lines, single characters
/// for everything else.
fn tokens(c: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = c;
    let mut line_start = true;
    while let Some(first) = rest.chars().next() {
        let quoted = |q: char| {
            let mut escaped = false;
            let end = rest[1..].find(|x| {
                let end = x == q && !escaped;
                escaped = x == '\\' && !escaped;
                end
            });
            end.unwrap() + 2
        };
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let len = match first {
            '"' | '\'' => quoted(first),
            '#' if line_start => rest.find('\n').unwrap(),
            '/' if rest.starts_with("//") => rest.find('\n').unwrap(),
            c if word(c) => rest.find(|c| !word(c)).unwrap_or(rest.len()),
            c => c.len_utf8(),
        };
        if !first.is_whitespace() && !matches!(first, '"' | '\'' | '#') && len > 0 {
            found.push(&rest[..len]);
        }
        line_start = first == '\n' || (line_start && first.is_whitespace());
        rest = &rest[len..];
    }
    found
}

/// The program's own declarations: every name, and the names its definition uses.
fn declarations(c: &str) -> HashMap<&str, HashSet<&str>> {
    let (_, program) = c.split_once(PROGRAM_START).unwrap();
    let all = tokens(program);
    let mut declared: HashMap<&str, HashSet<&str>> = HashMap::new();
    let (mut start, mut depth) = (0, 0);
    for (i, t) in all.iter().enumerate() {
        match *t {
            "{" | "(" => depth += 1,
            "}" | ")" => depth -= 1,
            _ => {}
        }
        let body_ends = *t == "}" && is_function(&all[start..i]);
        if depth == 0 && (*t == ";" || body_ends) {
            let item = &all[start..=i];
            let uses = item.iter().skip_while(|t| !matches!(**t, "{" | "="));
            declared.entry(name(item)).or_default().extend(uses);
            start = i + 1;
        }
    }
    assert_eq!(
        (start, depth),
        (all.len(), 0),
        "the C text was not understood"
    );
    declared
}

/// `… name(…) {`, not a type or the value of a variable.
fn is_function(item: &[&str]) -> bool {
    let open = item.iter().position(|t| *t == "{");
    open.is_some_and(|k| k > 0 && item[k - 1] == ")")
}

/// What `item` declares: the name before the parameters, the value or the members.
fn name<'a>(item: &[&'a str]) -> &'a str {
    let attribute = item.iter().position(|t| *t == "__attribute__");
    // `__attribute__((a, b)) …`: go on behind the two closing brackets
    let from = attribute.map_or(0, |a| {
        let close = |w: &[&str]| w == [")", ")"];
        a + item[a..].windows(2).position(close).unwrap() + 2
    });
    let item = &item[from..];
    let end = item
        .iter()
        .position(|t| matches!(*t, "(" | "=" | "{" | ";"));
    item[end.unwrap() - 1]
}

fn is_helper(name: &str) -> bool {
    let generated = ["dif_", "dg_", "dty_"];
    generated.iter().any(|p| name.starts_with(p)) && !TEST_RUNTIME.contains(&name)
}

/// The helpers in `c`, and those of them that nothing reachable from `roots` names.
fn helpers(c: &str, is_root: impl Fn(&str) -> bool) -> (Vec<&str>, Vec<&str>) {
    let declared = declarations(c);
    let mut reached: HashSet<&str> = HashSet::new();
    let mut todo: Vec<&str> = declared.keys().copied().filter(|n| is_root(n)).collect();
    assert!(!todo.is_empty());
    while let Some(n) = todo.pop() {
        if let Some(uses) = declared.get(n).filter(|_| reached.insert(n)) {
            todo.extend(uses);
        }
    }
    let all: Vec<&str> = declared.into_keys().filter(|n| is_helper(n)).collect();
    let unreached = all.iter().copied().filter(|n| !reached.contains(n));
    let unreached = unreached.collect();
    (all, unreached)
}

/// The names of helpers that the program uses and nobody declares.
fn missing(c: &str) -> Vec<&str> {
    let helper = [
        "dif_eq_",
        "dif_put_",
        "dif_print_",
        "dif_ioerr_",
        "dg_",
        "dty_",
    ];
    let (runtime, _) = c.split_once(PROGRAM_START).unwrap();
    let declared = declarations(c);
    let known: HashSet<&str> = tokens(runtime).into_iter().collect();
    let used: HashSet<&str> = declared.values().flatten().copied().collect();
    used.into_iter()
        .filter(|n| helper.iter().any(|p| n.starts_with(p)))
        .filter(|n| !declared.contains_key(n) && !known.contains(n))
        .collect()
}

fn read(path: &str) -> String {
    std::fs::read_to_string(Path::new(ROOT).join(path)).unwrap()
}

fn compile(name: &str, src: &str) -> String {
    dif::compile(name, src.as_bytes()).unwrap_or_else(|d| panic!("{name}: {d:#?}"))
}

fn compile_tests(name: &str, src: &str) -> String {
    let compiled = dif::compile_tests(name, src.as_bytes());
    compiled.unwrap_or_else(|d| panic!("{name}: {d:#?}")).0
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dif-needed-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The dense program of the benchmark with about `lines` lines.
fn generated(lines: usize) -> String {
    let dir = folder("generated");
    let file = dir.join("generated.dif");
    let r = Command::new("bash")
        .arg(format!("{ROOT}/bench/build_time.sh"))
        .args(["write", &lines.to_string()])
        .arg(&file)
        .env("DIF", env!("CARGO_BIN_EXE_dif"))
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let src = std::fs::read_to_string(&file).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    assert!(
        src.lines().count() + 200 > lines,
        "the program is too short"
    );
    src
}

#[test]
fn main_reaches_every_helper_of_large_programs() {
    let programs = [
        ("kino", read("examples/kino.dif")),
        ("records", read("eval/tasks/records/ref.dif")),
        ("generated", generated(10_900)),
    ];
    for (name, src) in programs {
        let c = compile(name, &src);
        let (all, unreached) = helpers(&c, |n| n == "main");
        assert!(all.len() > 10, "{name} has helpers: {all:?}");
        assert_eq!(unreached, [""; 0], "{name}");
    }
}

/// In a function that nothing calls, too: it stays in the C.
#[test]
fn every_helper_is_used_by_the_program_and_every_used_one_is_there() {
    let mut files = Vec::new();
    for dir in ["tests/ok", "examples"] {
        let entries = std::fs::read_dir(Path::new(ROOT).join(dir)).unwrap();
        let paths = entries.map(|e| e.unwrap().path());
        files.extend(paths.filter(|p| p.extension().is_some_and(|e| e == "dif")));
    }
    assert!(files.len() > 40, "{}", files.len());
    let mut wrong = Vec::new();
    for file in files {
        let name = file.display().to_string();
        let src = std::fs::read_to_string(&file).unwrap();
        for c in [compile(&name, &src), compile_tests(&name, &src)] {
            let (_, unreached) = helpers(&c, |n| !is_helper(n));
            let missing = missing(&c);
            if !unreached.is_empty() || !missing.is_empty() {
                wrong.push(format!(
                    "{name}: too many {unreached:?}, missing {missing:?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

const ONLY_COUNTED: &str = r#"struct Point {
	int x
}

struct Path {
	[]Point points
	map[str]Point names
	int asked
}

bool right(Point p) {
	return p.x > 0
}

int Path.size(mut self) {
	self.asked += 1
	if self.points.is_empty() || self.points.any(right) {
		return self.names.len()
	}
	return self.points.len()
}

void main() {
}
"#;

/// Nothing in it copies, compares or releases a `Point`.
#[test]
fn counting_elements_needs_no_helper_of_their_type() {
    let c = compile("main.dif", ONLY_COUNTED);
    assert!(c.contains("dif_list_len((*d_self)") && c.contains("dif_map_len((*d_self)"));
    let (all, _) = helpers(&c, |_| true);
    assert_eq!(all, [""; 0]);
}

#[test]
fn the_same_program_gives_the_same_c_twice() {
    let src = read("examples/kino.dif");
    assert_eq!(compile("kino", &src), compile("kino", &src));
    assert_eq!(compile_tests("kino", &src), compile_tests("kino", &src));
}

const ONLY_TESTS_COMPARE: &str = r#"struct Seat {
	str row
	int number
}

enum Tree {
	Leaf(Seat seat)
	Node(Tree left, Tree right)
}

int main_size([]Seat seats) {
	return seats.len()
}

void main() {
	print(main_size([Seat{row: "a", number: 1}]))
}

test "same" {
	Tree a = Tree.Node(Tree.Leaf(Seat{row: "a", number: 1}), Tree.Leaf(Seat{row: "b", number: 2}))
	map[Seat]Tree trees = {Seat{row: "k", number: 0}: a}
	expect(trees[Seat{row: "k", number: 0}] == some(a))
}

test "shown" {
	Tree a = Tree.Leaf(Seat{row: "a", number: 1})
	Tree b = Tree.Leaf(Seat{row: "b", number: 1})
	expect(a == b)
}
"#;

#[test]
fn helpers_only_tests_need_are_in_the_c_of_dif_test_and_work() {
    let of_tests = ["dif_eq_Tree", "dif_put_Tree", "dty_Tree"];
    let build = compile("main.dif", ONLY_TESTS_COMPARE);
    let tests = compile_tests("main.dif", ONLY_TESTS_COMPARE);
    let (in_build, in_tests) = (helpers(&build, |_| true).0, helpers(&tests, |_| true).0);
    for name in of_tests {
        assert!(!in_build.contains(&name), "{name} in the program");
        assert!(in_tests.contains(&name), "{name} in the tests");
    }

    let dir = folder("only-tests");
    std::fs::write(dir.join("main.dif"), ONLY_TESTS_COMPARE).unwrap();
    let r = Command::new(env!("CARGO_BIN_EXE_dif"))
        .current_dir(&dir)
        .args(["test", "main.dif"])
        .output()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    let shown = "FAIL main.dif:25 test \"shown\"\n    main.dif:28:2: expect failed: a == b\n        a = Tree.Leaf(Seat{row: \"a\", number: 1})\n        b = Tree.Leaf(Seat{row: \"b\", number: 1})\ntest result: 1 passed, 1 failed\n";
    assert_eq!(String::from_utf8_lossy(&r.stdout), shown);
    assert_eq!((r.stderr.len(), r.status.code()), (0, Some(1)));
}
