//! A value that is already computed waits while something to its right leaves the function or the
//! loop (R12, R15, R29). Every place where that happens runs with every way to leave, at each of
//! its parts and not at all: the output shows the order, and with `DIF_SAN=1` a leak or a double
//! release fails.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Name, statements and the line they print. `INT1` and `TEXT1` are the parts that can leave, in
/// the order they run; they give `1` and `"t1"`. `name` is `"name"`, in a block of its own.
type Place = (&'static str, &'static str, &'static str);

const PLACES: &[Place] = &[
    ("map_entry", "map[str]int m = {}\nm[\"{name} key\"] = INT1\nprint(m)", "{\"name key\": 1}"),
    ("map_entry_text", "map[str]?str m = {}\nm[\"{name} {INT1}\"] = TEXT2\nprint(m)", "{\"name 1\": some(\"t2\")}"),
    ("list_element", "[]str xs = [name]\nxs[INT1 - 1] = \"{name} {INT2}\"\nprint(xs)", "[\"name 2\"]"),
    ("field", "Pair p = Pair{text: name, n: 0}\np.text = \"{name} \" + TEXT1\nprint(p)", "Pair{text: \"name t1\", n: 0}"),
    ("append", "str s = \"{name}:\"\ns += \"{name} {INT1}\"\nprint(s)", "name:name 1"),
    ("add_number", "[]int xs = [1]\nxs[INT1 - 1] += \"{name} {INT2}\".len()\nprint(xs)", "[7]"),
    ("arguments", "print(three(\"{name} a\", INT1, \"{name} b\", INT2, [\"{name} c\"], INT3))", "name a1name b2[\"name c\"]3"),
    ("receiver", "print(Pair{text: \"{name} p\", n: 0}.plus(\"{name} q\", INT1))", "name pname q1"),
    ("changed_receiver", "[]Pair xs = [Pair{text: name, n: 0}]\nxs[INT1 - 1].set(\"{name} q\", INT2)\nprint(xs)", "[Pair{text: \"name q\", n: 2}]"),
    ("text_method", "print(\"{name} x\".replace(\"{name} \", TEXT1).repeat(INT2))", "t1xt1x"),
    ("push", "[]str xs = [name]\nxs.push(\"{name} {INT1}\")\nxs.insert(INT2 - 2, \"{name} \" + TEXT3)\nprint(xs)", "[\"name t3\", \"name\", \"name 1\"]"),
    ("list_method", "print([\"{name} a\", \"t1\"].index_of(TEXT1))", "some(1)"),
    ("map_add", "map[str]int m = {}\nm.add(\"{name} a\", INT1)\nprint(m)", "{\"name a\": 1}"),
    ("map_key", "print({\"{name} 1\": \"{name} v\"}[\"{name} {INT1}\"])", "some(\"name v\")"),
    ("repeated", "print(repeat(\"{name} r\", INT1))", "[\"name r\"]"),
    ("struct_literal", "print(Pair{text: \"{name} s\", n: INT1})", "Pair{text: \"name s\", n: 1}"),
    ("enum_literal", "print(Tree.Node(Tree.Leaf(\"{name} l\"), Tree.Leaf(TEXT1), INT2))", "Tree.Node(Tree.Leaf(\"name l\"), Tree.Leaf(\"t1\"), 2)"),
    ("list_literal", "print([\"{name} a\", TEXT1, \"{name} b\", TEXT2, \"{name} c\", TEXT3])", "[\"name a\", \"t1\", \"name b\", \"t2\", \"name c\", \"t3\"]"),
    ("nested_lists", "[][]?str xs = [[\"{name} a\"], [\"{name} b\", TEXT1], [none, TEXT2]]\nprint(xs)", "[[some(\"name a\")], [some(\"name b\"), some(\"t1\")], [none, some(\"t2\")]]"),
    ("number_list", "print([7, INT1, INT2])", "[7, 1, 2]"),
    ("map_literal", "print({\"{name} a\": \"{name} v\", \"{name} b\": TEXT1, \"{name} {INT2}\": TEXT3})", "{\"name a\": \"name v\", \"name b\": \"t1\", \"name 2\": \"t3\"}"),
    ("one_entry", "print({\"{name} a\": INT1})", "{\"name a\": 1}"),
    ("rising_keys", "print({\"{name} {round}\": 0, \"z\": INT1}.len())", "2"),
    ("text_parts", "print(\"{name} long {[name]} and {INT1} {name} {INT2}\")", "name long [\"name\"] and 1 name 2"),
    ("equal", "print([\"{name} a\", \"t1\"] == [\"{name} a\", TEXT1])", "true"),
    ("concat", "print(\"{name} a\" + TEXT1 + \"{name} b\" + TEXT2)", "name at1name bt2"),
    ("chain", "print(\"a {name}\" <= TEXT1 <= \"z {name}\" <= \"z{TEXT2}\")", "true"),
    ("fallback", "print(no_number(\"{name} no\") ?? INT1)", "1"),
    ("fallback_part", "print([\"{name} a\", no_text(\"{name} no\") ?? \"{name} {INT1}\"])", "[\"name a\", \"name 1\"]"),
    ("value_of_if", "print([\"{name} a\", if round >= 0: \"{name} {INT1}\" else: \"\"])", "[\"name a\", \"name 1\"]"),
    ("loop_over_list", "for str x in [\"{name} a\", TEXT1]: if x == \"t1\": print(x)", "t1"),
    ("loop_over_part", "for str x in [\"{name} a\", \"{name} b\"].slice(INT1): print(x)", "name b"),
    ("condition", "if \"{name} 1\" == \"{name} {INT1}\": print(\"same\")", "same"),
    ("subject", "switch [\"{name} a\", TEXT1].len() {\ncase 2: print(\"two\")\ndefault: print(\"other\")\n}", "two"),
    ("function_value", "print(joiner(\"{name} f\")(\"{name} a\", INT1))", "name fname a1"),
    ("assertion", "assert([\"{name} a\"] != [\"{name} {INT1}\"])\nprint(\"passed\")", "passed"),
];

/// How a part leaves: name, the number, the text. `N` is the number of the part.
type Way = (&'static str, &'static str, &'static str);

const WAYS: &[Way] = &[
    ("try", "try number(N, at, round)", "try word(N, at, round)"),
    (
        "try_or",
        "(try number(N, at, round) or no(N))",
        "(try word(N, at, round) or no(N))",
    ),
    (
        "fallback",
        "(number(N, at, round) ?? (if at > 0: return err no(N) else: 0))",
        "(word(N, at, round) ?? (if at > 0: return err no(N) else: no(N)))",
    ),
    (
        "return",
        "(if fails(N, at, round): return err no(N) else: N)",
        "(if fails(N, at, round): return err no(N) else: t(N))",
    ),
    (
        "continue",
        "(if fails(N, at, round): continue else: N)",
        "(if fails(N, at, round): continue else: t(N))",
    ),
    (
        "break",
        "(if fails(N, at, round): break else: N)",
        "(if fails(N, at, round): break else: t(N))",
    ),
    (
        "inner_break",
        "(if fails(N, at, round): break else: N)",
        "(if fails(N, at, round): break else: t(N))",
    ),
];

const TYPES_AND_HELPERS: &str = r#"use std.os

struct Pair {
	str text
	int n
}

str Pair.plus(str more, int n): "{self.text}{more}{n}"

void Pair.set(mut self, str text, int n) {
	self.text = text
	self.n = n
}

enum Tree {
	Leaf(str text)
	Node(Tree left, Tree right, int n)
}

str no(int n): "no {n}"

str t(int n): "t{n}"

// Part `n` runs; does it leave? In round 2 everything works, and round 4 is never reached by a part.
bool fails(int n, int at, int round) {
	print(n)
	return n == at && round != 2
}

int!str number(int n, int at, int round): if fails(n, at, round): err "no {n}" else: n

str!str word(int n, int at, int round): if fails(n, at, round): err "no {n}" else: "t{n}"

int!str no_number(str why): err why

str!str no_text(str why): err why

str three(str a, int x, str b, int y, []str c, int z): "{a}{x}{b}{y}{c}{z}"

str(str, int) joiner(str start): str a, int n: "{start}{a}{n}"

"#;

fn parts_of(statements: &str) -> usize {
    (1..=3)
        .filter(|n| {
            statements.contains(&format!("INT{n}")) || statements.contains(&format!("TEXT{n}"))
        })
        .count()
}

fn function(place: &Place, way: &Way) -> String {
    let (name, statements, _) = place;
    let (way, number, text) = way;
    let mut body = statements.replace('\n', "\n\t\t");
    for n in 1..=parts_of(statements) {
        let n = n.to_string();
        body = body.replace(&format!("INT{n}"), &number.replace('N', &n));
        body = body.replace(&format!("TEXT{n}"), &text.replace('N', &n));
    }
    if *way == "inner_break" {
        body = format!("for int once in range(1) {{\n\t\tassert(once == 0)\n\t\t{body}\n\t\t}}");
    }
    format!(
        "int!str {name}_{way}(str name, int at) {{
	for int round in range(9) {{
		if round == 4: return round
		{body}
	}}
	return -1
}}

"
    )
}

fn program() -> String {
    let mut functions = TYPES_AND_HELPERS.to_string();
    let mut cases = String::new();
    for place in PLACES {
        cases += &format!("\tcase \"{}\":\n", place.0);
        for way in WAYS {
            functions += &function(place, way);
            let call = format!("{}_{}(name, at)", place.0, way.0);
            let parts = parts_of(place.1);
            cases += &format!("\t\tfor int at in range({}): print({call})\n", parts + 1);
        }
    }
    format!("{functions}void main() {{\n\tstr name = \"na\" + \"me\"\n\tswitch os.args()[0] {{\n{cases}\tdefault: print(\"?\")\n\t}}\n}}\n")
}

/// What one call prints when part `at` leaves (0: none does).
fn output_of_call(place: &Place, way: &Way, at: usize) -> String {
    let trace = |last: usize| (1..=last).map(|n| format!("{n}\n")).collect::<String>();
    let whole = trace(parts_of(place.1)) + place.2 + "\n";
    let cut = trace(at);
    match (at, way.0) {
        (0, _) => whole.repeat(4) + "ok(4)\n",
        (_, "continue" | "inner_break") => cut.repeat(2) + &whole + &cut + "ok(4)\n",
        (_, "break") => cut + "ok(-1)\n",
        _ => format!("{cut}err(\"no {at}\")\n"),
    }
}

/// With `DIF_SAN=1` under AddressSanitizer and UBSan, a leak included.
fn build(name: &str, source: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("waiting-values-{name}"));
    std::fs::create_dir_all(&dir).unwrap();
    let c = dif::compile("main.dif", source.as_bytes()).unwrap_or_else(|d| {
        let lines = d
            .iter()
            .map(|d| format!("{}:{} {}\n", d.pos.line, d.pos.col, d.msg));
        panic!("{}", lines.collect::<String>())
    });
    std::fs::write(dir.join("main.c"), c).unwrap();
    let san: &[&str] = match std::env::var_os("DIF_SAN") {
        Some(_) => &[
            "-g",
            "-fno-wrapv",
            "-fsanitize=address,undefined",
            "-fno-sanitize-recover=undefined",
        ],
        None => &["-Werror"],
    };
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let mut cc = Command::new(cc);
    cc.args(["-std=c11", "-O1", "-Wall", "-Wextra"]).args(san);
    let built = cc.args(["-o", "main", "main.c", "-lm"]).current_dir(&dir);
    let built = built.output().unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    dir.join("main")
}

/// stdout, stderr and success of one run.
fn run(program: &Path, argument: &str) -> (String, String, bool) {
    let run = Command::new(program).arg(argument).output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (text(&run.stdout), text(&run.stderr), run.status.success())
}

#[test]
fn a_waiting_value_is_released_once_however_the_statement_is_left() {
    let program = build("places", &program());
    let mut wrong = Vec::new();
    for place in PLACES {
        let calls = WAYS
            .iter()
            .flat_map(|way| (0..=parts_of(place.1)).map(move |at| output_of_call(place, way, at)));
        let want = (calls.collect::<String>(), String::new(), true);
        let got = run(&program, place.0);
        if got != want {
            wrong.push(format!("{}:\n{}\n{}", place.0, got.0, got.1));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Exits with more around them than one statement, and what each prints for `at` from 0.
const EXITS: &str = r#"
int!str other_cause(str name, int at): try no_number("{name} first") or ("{name} " + try word(1, at, 0))

[]?str!str returned(str name, int at) {
	return ["{name} a", try word(1, at, 0), if fails(2, at, 0): return err no(2) else: name]
}

[]str!str statement_in_a_value(str name, int at) {
	return ["{name} a", if name != "" {
		if at == 1: return err no(1)
		name
	} else: "nobody"]
}

void note(str text, int n): print("{text} {n}")

int!str deferred(str name, int at) {
	map[str]int m = {}
	defer note("{name} first", 7)
	defer note("{name} second", try number(1, at, 0))
	m["{name} key"] = try number(2, at, 0)
	return m.len()
}

int!str elements(str name, int at) {
	[](int!str) numbers = [3, err "{name} failed"]
	for int n in try numbers or ("{name} " + try word(1, at, 0)): print(n)
	return 0
}

int switched(str name, int at) {
	for int round in range(3) {
		map[str]str m = {"{name} {round}": switch number(1, at, round) {
			case ok n: "{name} {n}"
			case err why:
				if why == "{name} 1": return 8
				continue
		}}
		print(m)
	}
	return 0
}

// The text in the condition is never released by the end of the `if`.
int condition_then_return(str name) {
	for int round in range(5) {
		if round == 3: return round
		if "{name} {round}" != name: continue
		print("never")
	}
	return 0
}

int inner_loop(str name) {
	for int round in range(5) {
		if round == 3: return round
		while "{name} a" != "{name} {round}": if "{name} {round}" != name: break
	}
	return 0
}

// The `continue` stays inside the value: what waits outside its loop is still needed.
[]str!str loop_in_a_value(str name, int at) {
	return ["{name} a", try word(1, at, 0), if name != "" {
		int turns = 0
		for int i in range(3) {
			if "{name} {i}" == "name 1": continue
			turns += 1
		}
		"{turns}"
	} else: name]
}

void main() {
	str name = "na" + "me"
	for int at in range(2): print(loop_in_a_value(name, at))
	for int at in range(2): print(other_cause(name, at))
	for int at in range(3): print(returned(name, at))
	for int at in range(2): print(statement_in_a_value(name, at))
	for int at in range(3): print(deferred(name, at))
	for int at in range(2): print(elements(name, at))
	for int at in range(2): print(switched(name, at))
	print(condition_then_return(name))
	print(inner_loop(name))
}
"#;

const OUTPUT_OF_EXITS: &str = r#"1
ok(["name a", "t1", "2"])
1
err("no 1")
1
err("name t1")
1
err("no 1")
1
2
ok([some("name a"), some("t1"), some("name")])
1
err("no 1")
1
2
err("no 2")
ok(["name a", "name"])
err("no 1")
1
2
name second 1
name first 7
ok(1)
1
name first 7
err("no 1")
1
2
name second 1
name first 7
err("no 2")
3
1
err("name t1")
3
1
err("no 1")
1
{"name 0": "name 1"}
1
{"name 1": "name 1"}
1
{"name 2": "name 1"}
0
1
1
1
{"name 2": "name 1"}
0
3
3
"#;

#[test]
fn errors_deferred_calls_and_conditions_are_released_on_every_exit() {
    let helpers = TYPES_AND_HELPERS.replace("use std.os\n", "");
    let program = build("exits", &(helpers + EXITS));
    let want = (OUTPUT_OF_EXITS.to_string(), String::new(), true);
    assert_eq!(run(&program, ""), want);
}
