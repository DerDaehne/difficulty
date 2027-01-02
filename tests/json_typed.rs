//! `json.decode` and `json.encode` (spec §4.6f) beyond what `tests/ok/json_typed.dif` prints: the
//! abort for numbers JSON does not have, the messages for types without a form, a struct whose
//! derived text is longer than the module it goes into, and the example.

use std::path::{Path, PathBuf};

mod dif_command;

fn run(path: &Path) -> (String, String, Option<i32>) {
    let out = dif_command::dif().arg("run").arg(path).output().unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (text(&out.stdout), text(&out.stderr), out.status.code())
}

fn program(name: &str, src: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("json-typed-{name}"));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.dif");
    std::fs::write(&path, src).unwrap();
    path
}

#[test]
fn a_number_that_json_does_not_have_aborts_at_the_call() {
    for (value, shown) in [("0.0", "NaN"), ("1.0", "inf"), ("-1.0", "-inf")] {
        let src = format!(
            "use std.json\n\nvoid main() {{\n\tf64 zero = 0\n\t[]f64 xs = [{value} / zero]\n\tprint(json.encode(xs))\n}}\n"
        );
        let (out, err, code) = run(&program(shown, &src));
        assert_eq!((out.as_str(), code), ("", Some(2)), "{shown}: {err}");
        let want = format!("panic: encode: {shown} is not a JSON number (");
        assert!(err.starts_with(&want), "{err}");
        assert!(err.contains("main.dif:6:8)"), "{err}");
    }
}

#[test]
fn a_type_without_a_form_is_named_with_its_field() {
    let message = |declarations: &str, ty: &str| {
        let src = format!(
            "use std.json\n\n{declarations}\n\nvoid f({ty} x) {{\n\tprint(json.encode(x))\n}}\n"
        );
        let diags = dif::check_source(&src);
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].id, "R28.no_json_form");
        diags[0].msg.clone()
    };
    assert_eq!(
        message("struct B {\n\tint(str) f\n}", "map[str][]B"),
        "`B` has no JSON form: its field `f` is `int(str)`, and a function is no data"
    );
    assert_eq!(
        message("enum E {\n\tA(map[rune]int m)\n}", "?E"),
        "`E` has no JSON form: the value `m` of its variant `A` is `map[rune]int`, and the keys of \
         an object are texts, not rune"
    );
    assert_eq!(
        message("struct O {\n\t[](?json.Value) v\n}", "O"),
        "`O` has no JSON form: its field `v` is `[]?std.json.Value`, and `null` would have two \
         meanings in it"
    );
    assert_eq!(
        message("", "[](int|str)"),
        "`[](int|str)` has no JSON form: JSON has nothing for `int|str`"
    );
}

#[test]
fn a_struct_with_more_fields_than_the_module_has_room_for_goes_there_and_back() {
    let count = 300;
    let field = |i| match i % 3 {
        0 => format!("\t[]?Inner f{i} = []\n"),
        _ => format!("\tInner f{i}\n"),
    };
    let fields: String = (0..count).map(field).collect();
    let src = format!(
        r#"use std.json

struct Inner {{
	int a
	?str b = "x"
}}

struct Big {{
{fields}}}

void main() {{
	[]str parts = []
	for int i in range({count}) {{
		str value = if i % 3 == 0: "[null,\{{\"a\":1,\"b\":null\}}]" else: "\{{\"a\":{{i}}\}}"
		parts.push("\"f{{i}}\":" + value)
	}}
	Big|json.Err big = json.decode("\{{" + parts.join(",") + "\}}")
	switch big {{
	case err e: print(e.text())
	case ok value:
		Big|json.Err again = json.decode(json.encode(value))
		print(again == big)
		print(value.f299)
		print(value.f297)
	}}
}}
"#
    );
    let (out, err, code) = run(&program("big", &src));
    assert_eq!((err.as_str(), code), ("", Some(0)));
    let last = "true\nInner{a: 299, b: some(\"x\")}\n[none, some(Inner{a: 1, b: none})]\n";
    assert_eq!(out, last);
}

#[test]
fn the_example_reads_the_fields_it_names_from_a_larger_answer() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/answer.dif");
    let (out, err, code) = run(&path);
    assert_eq!((err.as_str(), code), ("", Some(0)));
    assert_eq!(
        out,
        "assistant: A rover has six wheels.\n21 tokens\n\
         error in the answer: line 1, column 12: choices: expected a list, found `null`\n"
    );
}

#[test]
fn a_program_that_reads_only_the_tree_gets_no_functions_for_types() {
    let c_of = |call: &str| {
        let src = format!("use std.json as j\n\nvoid main() {{\n\tprint({call})\n}}\n");
        dif::compile("main.dif", src.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}"))
    };
    let typed = |c: &str| c.contains("found_value");
    assert!(!typed(&c_of("j.parse(\"1\")")));
    assert!(typed(&c_of("j.encode(1)")));
}
