//! Fewer copies: the hint `H1.param_copy` of `dif check --hints`, and the
//! count that shows that `xs = bump(xs, k)` does not copy the list on every call.

use std::path::PathBuf;
use std::process::Command;

mod dif_command;

const BUMP: &str = "[]int bump([]int xs, int k) {
    xs[k] = xs[k] + 1
    return xs
}

void bump_mut(mut []int xs, int k) {
    xs[k] = xs[k] + 1
}

void main() {
    []int xs = repeat(0, 1000000)
    for int i in range(1000) {
        xs = bump(xs, i)
    }
    print(xs[0] + xs[999] + xs.len())
}
";

fn work(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dif-copies-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Counts the allocations of at least `BIG` bytes, and writes the number to stderr.
const COUNTER: &str = "#include <stdio.h>
#include <stdlib.h>
static int big_allocations;
static void show_count(void) { fprintf(stderr, \"%d\", big_allocations); }
static void count(size_t n) {
    if (n >= BIG && big_allocations++ == 0) atexit(show_count);
}
static void *counted_malloc(size_t n) { count(n); return malloc(n); }
static void *counted_realloc(void *p, size_t n) { count(n); return realloc(p, n); }
#define malloc counted_malloc
#define realloc counted_realloc
";

/// How many allocations that can hold the list of `BUMP` the program makes, and its output.
fn big_allocations(name: &str, src: &str) -> (usize, String) {
    allocations_from(1_000_000, name, src)
}

fn allocations_from(bytes: usize, name: &str, src: &str) -> (usize, String) {
    let c = dif::compile("main.dif", src.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}"));
    let dir = work(name);
    let (c_file, exe) = (dir.join("main.c"), dir.join("main"));
    std::fs::write(&c_file, c).unwrap();
    std::fs::write(dir.join("count.h"), COUNTER).unwrap();
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let built = Command::new(cc)
        .args(["-std=gnu11", "-O2", "-ffp-contract=off", "-include"])
        .arg(dir.join("count.h"))
        .arg(format!("-DBIG={bytes}"))
        .arg("-o")
        .arg(&exe)
        .arg(&c_file)
        .arg("-lm")
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "{errors}");
    let r = Command::new(&exe).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let count = String::from_utf8_lossy(&r.stderr);
    let count = count.parse().unwrap_or_else(|_| panic!("{count:?}"));
    (count, String::from_utf8_lossy(&r.stdout).into_owned())
}

#[test]
fn last_use_does_not_copy() {
    // the list itself is the only big allocation of a program that copies nothing
    let once = |name: &str, src: &str| {
        let (count, out) = big_allocations(name, src);
        assert_eq!(out, "1000002\n"); // xs[0] 1 + xs[999] 1 + len
        assert_eq!(count, 1, "{name}");
    };
    once("move", BUMP);
    // the same if `bump` moves the list into a variable and changes that one
    let moved = BUMP.replacen(
        "    xs[k] = xs[k] + 1\n    return xs",
        "    []int ys = xs\n    ys[k] = ys[k] + 1\n    return ys",
        1,
    );
    once("moved", &moved);
    // the same through a function that only passes it on
    let passed = BUMP
        .replace("xs = bump(xs, i)", "xs = pass(xs, i)")
        .replace(
            "void bump_mut",
            "[]int pass([]int xs, int k): bump(xs, k)\n\nvoid bump_mut",
        );
    once("passed", &passed);
    // a caller that still needs the list pays the copy: the hint is about this case
    let keep = BUMP.replace(
        "xs = bump(xs, i)",
        "[]int ys = bump(xs, i)\n        xs[i] = ys[i]",
    );
    let (count, _) = big_allocations("copy", &keep);
    assert_eq!(count, 1001, "the list and one copy for each call");
}

/// Fills a list or a map inside of a variant with 2000 entries; `FILL` is the loop.
const IN_A_VARIANT: &str = "enum Value {
	Num(int n)
	List([]Value pieces)
	Table(map[str]Value m)
}

Value add(Value v, int i) {
	switch v {
	case List(xs):
		xs.push(Num(i))
		return List(xs)
	default: return Num(0)
	}
}

Value add_as_value(Value v, int i): switch v {
	case List(xs):
		xs.push(Num(i))
		List(xs)
	default: v
	}

int size(Value v): switch v {
	case List(xs): xs.len()
	case Table(m): m.len()
	default: 0
	}

void main() {
	map[str]Value all = {\"a\": List([]), \"t\": Table({})}
	Value v = List([])
	for int i in range(2000) {
FILL
	}
	print(size(all[\"a\"] ?? v) + size(all[\"t\"] ?? v) + size(v))
}
";

/// The ways to write the loop body of `IN_A_VARIANT` after which nobody reads the old value.
const TAKEN: [(&str, &str); 5] = [
    (
        "list",
        "		Value old = all[\"a\"] ?? Num(0)
		all[\"a\"] = Num(0)
		switch old {
		case List(xs):
			xs.push(Num(i))
			all[\"a\"] = List(xs)
		default: all[\"a\"] = old
		}",
    ),
    (
        "map",
        "		Value old = all[\"t\"] ?? Num(0)
		all[\"t\"] = Num(0)
		switch old {
		case Table(m):
			m[\"k{i}\"] = Num(i)
			all[\"t\"] = Table(m)
		default: all[\"t\"] = old
		}",
    ),
    ("parameter", "		v = add(v, i)"),
    ("value", "		v = add_as_value(v, i)"),
    (
        "result",
        "		switch add(v, i) {
		case List(xs): v = List(xs)
		default: v = Num(0)
		}",
    ),
];

#[test]
fn a_case_takes_the_list_out_of_a_value_nobody_reads_again() {
    let count = |name: &str, fill: &str| {
        let src = IN_A_VARIANT.replace("FILL", fill);
        let (count, out) = allocations_from(10_000, name, &src);
        assert_eq!(out, "2000\n", "{name}");
        count
    };
    for (name, fill) in TAKEN {
        // the list and the map only double when they are full
        let n = count(name, fill);
        assert!(n < 20, "{name}: {n}");
    }
    let (_, list) = TAKEN[0];
    let read = format!("{list}\n		_ = add(old, 1)");
    let n = count("read", &read);
    assert!(n > 1000, "a value read after the switch is copied: {n}");
}

fn hints(src: &str) -> Vec<String> {
    dif::check_hints("main.dif", src.as_bytes())
        .iter()
        .map(|d| format!("{} {} {}", d.id, d.severity(), d.pos.line))
        .collect()
}

#[test]
fn hint_names_a_changed_parameter_without_mut() {
    assert_eq!(hints(BUMP), ["H1.param_copy note 1"]);
    // a changed int copies nothing; mut and unchanged parameters are fine
    let ok = "int f(int n) {
    n += 1
    return n
}

int g([]int xs) {
    return xs.len()
}

void h(mut []int xs) {
    xs.push(1)
}

void main() {
    print(f(1))
    print(g([1]))
}
";
    assert!(hints(ok).is_empty());
    // a text and a struct with a list count as well
    let more = "struct Bag {
    []int items
}

str shout(str s) {
    s += \"!\"
    return s
}

Bag add(Bag b, int n) {
    b.items.push(n)
    return b
}

void main() {
    print(shout(\"a\"))
}
";
    assert_eq!(
        hints(more),
        ["H1.param_copy note 5", "H1.param_copy note 10"]
    );
}

#[test]
fn hints_are_notes_and_do_not_fail_the_check() {
    let dir = work("cli");
    let file = dir.join("main.dif");
    std::fs::write(&file, BUMP).unwrap();
    let plain = dif_command::dif().arg("check").arg(&file).output().unwrap();
    assert!(plain.status.success() && plain.stderr.is_empty());
    let r = dif_command::dif()
        .args(["check", "--hints"])
        .arg(&file)
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(0));
    let err = String::from_utf8_lossy(&r.stderr);
    assert!(
        err.contains("main.dif:1:18: note[H1]: `xs` is changed here"),
        "{err}"
    );
    let j = dif_command::dif()
        .args(["check", "--hints", "--json"])
        .arg(&file)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&j.stdout);
    assert!(
        out.contains("\"id\":\"H1.param_copy\",\"severity\":\"note\""),
        "{out}"
    );
    // an error still fails, and shows no hint
    std::fs::write(&file, "void main() {\n    int x = \"a\"\n}\n").unwrap();
    let bad = dif_command::dif()
        .args(["check", "--hints"])
        .arg(&file)
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(1));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Changes its list, with every kind of head the hint has to write a call for: the program with
/// `CALL` for a call, the call today's header takes, the call a `mut` header takes, the hint.
const HEADS: [(&str, &str, &str, &str); 5] = [
    (
        "[]T add[T]([]T xs, T x) {\n\txs.push(x)\n\treturn xs\n}\n\nvoid main() {\n\t[]int xs = [1]\n\tCALL\n\tprint(xs)\n}\n",
        "xs = add(xs, 1)",
        "_ = add(mut xs, 1)",
        "pass the last use (`xs = add(xs, …)`), or take it as mut: []T add[T](mut []T xs, T x)",
    ),
    (
        "[]int two(int k, []int xs) {\n\txs.push(k)\n\treturn xs\n}\n\nvoid main() {\n\t[]int xs = [1]\n\tCALL\n\tprint(xs)\n}\n",
        "xs = two(1, xs)",
        "_ = two(1, mut xs)",
        "pass the last use (`xs = two(…, xs)`), or take it as mut: []int two(int k, mut []int xs)",
    ),
    (
        "struct Box {\n\tint n\n}\n\n[]int Box.grow([]int ys) {\n\tys.push(self.n)\n\treturn ys\n}\n\nvoid main() {\n\tBox b = Box{n: 1}\n\t[]int ys = [1]\n\tCALL\n\tprint(ys)\n}\n",
        "ys = b.grow(ys)",
        "_ = b.grow(mut ys)",
        "pass the last use (`ys = ….grow(ys)`), or take it as mut: []int Box.grow(mut []int ys)",
    ),
    (
        "int size[T]([]T xs, T x) {\n\txs.push(x)\n\treturn xs.len()\n}\n\nvoid main() {\n\t[]int xs = [1]\n\tCALL\n\tprint(xs)\n}\n",
        "_ = size(xs, 1)",
        "_ = size(mut xs, 1)",
        "take it as mut: int size[T](mut []T xs, T x)",
    ),
    (
        "int plain([]int xs) {\n\txs.push(1)\n\treturn xs.len()\n}\n\nvoid main() {\n\t[]int xs = [1]\n\tCALL\n\tprint(xs)\n}\n",
        "_ = plain(xs)",
        "_ = plain(mut xs)",
        "take it as mut: int plain(mut []int xs)",
    ),
];

fn hint_texts(src: &str) -> Vec<String> {
    let found = dif::check_hints("main.dif", src.as_bytes());
    found.into_iter().filter_map(|d| d.hint).collect()
}

#[test]
fn hint_names_a_call_only_where_the_result_is_the_parameter() {
    for (program, call, _, hint) in HEADS {
        let src = program.replace("CALL", call);
        assert_eq!(hint_texts(&src), [hint], "{src}");
    }
}

/// The program with the forms of the hint written in: the named call, then the `mut` header.
#[test]
fn every_form_of_the_hint_compiles() {
    for (program, call, mut_call, _) in HEADS {
        let hint = hint_texts(&program.replace("CALL", call)).concat();
        if let Some((_, rest)) = hint.split_once('`') {
            let (call, _) = rest.split_once('`').unwrap();
            let src = program.replace("CALL", &call.replace("….", "b.").replace('…', "1"));
            assert_eq!(dif::check_source(&src), [], "{src}");
        }
        let (_, header) = hint.split_once("take it as mut: ").unwrap();
        let old = header.replace("mut ", "");
        assert!(program.contains(&old), "{old}");
        let src = program.replace(&old, header).replace("CALL", mut_call);
        assert_eq!(dif::check_source(&src), [], "{src}");
        assert!(hint_texts(&src).is_empty(), "{src}");
    }
}

/// A generic function of another module is named as its own file writes it, and the form
/// compiles there.
#[test]
fn hint_writes_the_name_of_a_module_as_its_file_does() {
    let dir = work("module");
    let util = "pub []T add[T]([]T xs, T x) {\n\txs.push(x)\n\treturn xs\n}\n";
    std::fs::write(dir.join("util.dif"), util).unwrap();
    let main = "use util\n\nvoid main() {\n\tprint(util.add([1], 2))\n}\n";
    std::fs::write(dir.join("main.dif"), main).unwrap();
    let dif = |args: &[&str]| {
        let mut run = dif_command::dif();
        run.current_dir(&dir).args(args).output().unwrap()
    };
    let hinted = dif(&["check", "--hints", "main.dif"]);
    let err = String::from_utf8_lossy(&hinted.stderr);
    assert!(err.contains("(`xs = add(xs, …)`)"), "{err}");
    let followed = "\npub []int more([]int xs) {\n\txs = add(xs, 3)\n\treturn xs\n}\n";
    std::fs::write(dir.join("util.dif"), format!("{util}{followed}")).unwrap();
    let checked = dif(&["check", "main.dif"]);
    assert_eq!(checked.status.code(), Some(0), "{checked:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn json_carries_the_hint_and_a_plain_check_is_silent() {
    let dir = work("json");
    let file = dir.join("main.dif");
    let (program, call, _, hint) = HEADS[0];
    std::fs::write(&file, program.replace("CALL", call)).unwrap();
    let check = |args: &[&str]| {
        let mut run = dif_command::dif();
        run.arg("check").args(args).arg(&file).output().unwrap()
    };
    let json = check(&["--hints", "--json"]);
    let out = String::from_utf8_lossy(&json.stdout);
    assert_eq!(json.status.code(), Some(0), "{out}");
    assert!(out.contains(&format!("\"hint\":\"{hint}\"")), "{out}");
    let plain = check(&[]);
    assert_eq!(plain.status.code(), Some(0));
    assert!(
        plain.stdout.is_empty() && plain.stderr.is_empty(),
        "{plain:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The lines of the C function `name`, from its header on.
fn c_function<'c>(c: &'c str, name: &str) -> Vec<&'c str> {
    let body = |l: &&str| !l.starts_with('}');
    c.lines()
        .skip_while(|l| !(l.contains(name) && l.ends_with('{')))
        .take_while(body)
        .collect()
}

/// A function that walks a tree and only reads borrows every part: taking them out costs more.
#[test]
fn a_walk_over_a_tree_takes_nothing_out() {
    let src = "enum Expr {
	Num(int n)
	Add(Expr a, Expr b)
	Call(str name, []Expr args)
}

int eval(Expr e): switch e {
	case Num(n): n
	case Add(a, b): eval(a) + eval(b)
	case Call(name, args):
		int s = name.len()
		for Expr x in args { s += eval(x) }
		s
	}

void main() {
	print(eval(Add(Num(1), Call(\"f\", [Num(2)]))))
}
";
    let c = dif::compile("main.dif", src.as_bytes()).unwrap();
    let body = c_function(&c, " d_eval(");
    assert!(body.len() > 10, "{body:#?}");
    let taken: Vec<_> = body.iter().filter(|l| l.contains("DIF_MOVE")).collect();
    assert!(taken.is_empty(), "{taken:#?}");
}

/// A call that only reads its operands counts nothing, neither in the caller nor in the callee.
#[test]
fn a_read_parameter_is_not_counted() {
    let src = "struct Reader {
	str text
	[]int marks
	map[str]int names
	int at = 0
}

rune Reader.peek(int ahead): self.text[self.at + ahead]

int size(Reader reader, str text, []int marks, map[str]int names) {
	return reader.names.len() + text.len() + marks.len() + names.len()
}

int passed_on(Reader reader, int n) {
	if n == 0: return size(reader, reader.text, reader.marks, reader.names)
	return passed_on(reader, n - 1)
}

int loop(mut Reader reader) {
	int sum = passed_on(reader, 3)
	while reader.peek(0) != 'c' {
		sum += size(reader, reader.text, reader.marks, reader.names)
		reader.at += 1
	}
	return sum
}

void main() {
	Reader reader = Reader{text: \"abc\", marks: [1], names: {\"a\": 1}}
	print(loop(mut reader))
}
";
    let c = dif::compile("main.dif", src.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}"));
    for name in ["Reader_peek(", "d_size(", "d_passed_on(", "d_loop("] {
        let lines = c_function(&c, name);
        assert!(lines.len() > 2, "{name} not found");
        let counted = |l: &&str| l.contains("_inc(") || l.contains("_dec(");
        let counts: Vec<_> = lines.into_iter().filter(counted).collect();
        assert!(counts.is_empty(), "{name}: {counts:#?}");
    }
}
