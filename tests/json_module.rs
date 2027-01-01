//! `std.json` (spec §4.6f): what it reads and writes, every rule that makes reading strict with its
//! line and column, values deeper than it reads, and the example that changes a file.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

mod dif_command;

/// Each command takes its texts as arguments and prints one answer.
const PROGRAM: &str = r#"use std.json
use std.os

str again(str text) {
	switch json.parse(text) {
	case ok value: return json.write(value)
	case err e: return e.text()
	}
}

json.Value value_of(str text): json.parse(text) ?? Null

json.Value nested(int depth) {
	json.Value value = Null
	for int i in range(depth) {
		value = if i % 2 == 0: json.Value.List([value]) else: json.Value.Object({"a": value})
	}
	return value
}

str changed(str text, []str path) {
	json.Value value = value_of(text)
	bool done = value.set(path, Text("new"))
	return "{done} {json.write(value)}"
}

// The first characters of Unicode, without the surrogates, and one character of four bytes.
str many_characters() {
	str text = "\u{1F600}"
	for int n in range(0xFFFF): if n < 0xD800 || n > 0xDFFF: text += str(rune(n))
	return text
}

void main() {
	[]str args = os.args()
	str text = if args.len() > 1: args[1] else: ""
	switch args[0] {
	case "again": print(again(text))
	case "value": print(json.parse(text))
	case "nul": print(again("1\0"))
	case "brackets": print(again("[".repeat(10_000)))
	case "objects": print(again("\{\"a\":".repeat(10_000)))
	case "deep":
		json.Value deep = nested(10_000)
		str written = json.write(deep)
		print("{written.len()} {deep == nested(10_000)} {written.slice(0, 11)}")
		print(again(written))
	case "characters":
		json.Value value = Object({many_characters(): Text(many_characters())})
		print(value_of(json.write(value)) == value)
	case "escapes": print(json.write(Text("\0\u{1}\u{8}\t\n\u{B}\u{C}\r\u{1f} \"\\/\u{7f}ä\u{2028}")))
	case "number": print(json.write(List([Number(text)])))
	case "at": print(value_of(text).at(args.slice(2)))
	case "set": print(changed(text, args.slice(2)))
	default: print("unknown command")
	}
}
"#;

/// With `DIF_SAN=1` under AddressSanitizer and UBSan, a leak included.
fn built() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("json-module-program");
        std::fs::create_dir_all(&dir).unwrap();
        let c = dif::compile("main.dif", PROGRAM.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}"));
        std::fs::write(dir.join("j.c"), c).unwrap();
        let san: &[&str] = match std::env::var_os("DIF_SAN") {
            Some(_) => &[
                "-fno-wrapv",
                "-fsanitize=address,undefined",
                "-fno-sanitize-recover=undefined",
            ],
            None => &["-Werror"],
        };
        let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
        let mut cc = Command::new(cc);
        cc.args(["-std=c11", "-O2", "-Wall", "-Wextra"]).args(san);
        let out = cc.args(["-o", "j", "j.c", "-lm"]).current_dir(&dir);
        let out = out.output().unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        dir.join("j")
    })
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn answer(command: &mut Command) -> (String, String, Option<i32>) {
    let out = command.output().unwrap();
    (text(&out.stdout), text(&out.stderr), out.status.code())
}

/// What the program prints for a command that works.
fn printed(args: &[&str]) -> String {
    let (out, err, code) = answer(Command::new(built()).args(args));
    assert_eq!((err.as_str(), code), ("", Some(0)), "{args:?}");
    out.strip_suffix('\n').unwrap().to_string()
}

fn again(text: &str) -> String {
    printed(&["again", text])
}

#[test]
fn a_value_is_read_into_the_variant_of_its_kind() {
    let text = r#" { "a" : [ null , true , false ] , "b" : { } , "c" : -1.50e+3 , "a b" : "x" } "#;
    assert_eq!(
        printed(&["value", text]),
        "ok(Value.Object({\"a\": Value.List([Value.Null, Value.Flag(true), Value.Flag(false)]), \
         \"b\": Value.Object({}), \"c\": Value.Number(\"-1.50e+3\"), \"a b\": Value.Text(\"x\")}))"
    );
}

#[test]
fn what_is_written_without_space_comes_back_byte_for_byte() {
    for text in [
        "0",
        "-0",
        "0.10",
        "-0.0",
        "1E400",
        "1e+05",
        "1e-05",
        "123456789012345678901234567890.123456789012345678901234567890",
        "null",
        "true",
        "false",
        r#""""#,
        r#""a/b äß€😀""#,
        r#""\"\\\b\f\n\r\t\u0000\u001f""#,
        "[]",
        "{}",
        "[[],{},[[]]]",
        r#"{"z":1,"a":{"":[1,2,{"ä":null}]},"m":"x"}"#,
    ] {
        assert_eq!(again(text), text);
    }
}

#[test]
fn white_space_around_every_part_is_dropped() {
    assert_eq!(
        again(" \t\r\n{ \n\"a\"\t:\r[ 1 ,\n2 ] , \"b\" : { } }\n "),
        r#"{"a":[1,2],"b":{}}"#
    );
}

#[test]
fn escapes_become_the_characters_they_stand_for() {
    for (text, want) in [
        (
            r#""\/\u0041\u00e4\u20AC\uD7FF\uE000\uFFFF""#,
            "\"/Aä€\u{D7FF}\u{E000}\u{FFFF}\"",
        ),
        (
            r#""\ud800\udc00 \uD83D\uDE00 \udbff\udfff""#,
            "\"\u{10000} 😀 \u{10FFFF}\"",
        ),
        (r#""\u000a\u0022\u005c""#, r#""\n\"\\""#),
        (r#"{"\u0061":1}"#, r#"{"a":1}"#),
    ] {
        assert_eq!(again(text), want);
    }
}

#[test]
fn the_writer_escapes_quotes_backslashes_and_control_characters_only() {
    assert_eq!(
        printed(&["escapes"]),
        "\"\\u0000\\u0001\\b\\t\\n\\u000b\\f\\r\\u001f \\\"\\\\/\u{7f}ä\u{2028}\""
    );
}

#[test]
fn every_character_comes_back_in_keys_and_texts() {
    assert_eq!(printed(&["characters"]), "true");
}

#[test]
fn what_is_no_json_is_an_error_with_line_and_column() {
    for (text, want) in [
        ("", "line 1, column 1: expected a value, found the end"),
        (" \n\t ", "line 2, column 3: expected a value, found the end"),
        (
            "\u{FEFF}1",
            "line 1, column 1: a byte order mark (BOM) in front: save the text as UTF-8 without BOM",
        ),
        (
            " \u{FEFF}1",
            "line 1, column 2: expected a value, found \"\u{FEFF}\"",
        ),
        ("1 2", "line 1, column 3: expected the end after the value, found \"2\""),
        ("{}\n}", "line 2, column 1: expected the end after the value, found \"}\""),
        ("nullx", "line 1, column 1: expected a value, found `nullx`"),
        ("[True]", "line 1, column 2: expected a value, found `True`"),
        ("NaN", "line 1, column 1: expected a value, found `NaN`"),
        ("Infinity", "line 1, column 1: expected a value, found `Infinity`"),
        ("-Infinity", "line 1, column 2: expected a digit, found `Infinity`"),
        ("// a\n1", "line 1, column 1: expected a value, found \"/\""),
        ("[1, /* a */ 2]", "line 1, column 5: expected a value, found \"/\""),
        ("['a']", "line 1, column 2: expected a value, found \"'\""),
        ("[1", "line 1, column 3: expected `,` or `]`, found the end"),
        ("[1 2]", "line 1, column 4: expected `,` or `]`, found \"2\""),
        ("[1}", "line 1, column 3: expected `,` or `]`, found \"}\""),
        ("[,1]", "line 1, column 2: expected a value, found \",\""),
        ("[1,,2]", "line 1, column 4: expected a value, found \",\""),
        ("[1,\n]", "line 2, column 1: a comma in front of `]`"),
        ("{\"a\":1,}", "line 1, column 8: a comma in front of `}`"),
        ("{", "line 1, column 2: expected a key in double quotes, found the end"),
        ("{a:1}", "line 1, column 2: expected a key in double quotes, found `a`"),
        ("{'a':1}", "line 1, column 2: expected a key in double quotes, found \"'\""),
        ("{1:1}", "line 1, column 2: expected a key in double quotes, found \"1\""),
        ("{\"a\" 1}", "line 1, column 6: expected `:` after the key, found \"1\""),
        ("{\"a\":}", "line 1, column 6: expected a value, found \"}\""),
        ("{\"a\":1 \"b\":2}", "line 1, column 8: expected `,` or `}`, found \"\\\"\""),
    ] {
        assert_eq!(again(text), want, "{text:?}");
    }
    assert_eq!(
        printed(&["nul"]),
        "line 1, column 2: expected the end after the value, found \"\\u0000\""
    );
}

#[test]
fn a_number_has_the_digits_that_json_wants() {
    for (text, want) in [
        ("01", "line 1, column 1: a number with a zero in front"),
        ("-00.5", "line 1, column 2: a number with a zero in front"),
        ("-", "line 1, column 2: expected a digit, found the end"),
        ("+1", "line 1, column 1: expected a value, found \"+\""),
        (".5", "line 1, column 1: expected a value, found \".\""),
        ("[5.]", "line 1, column 4: expected a digit, found \"]\""),
        ("1.e1", "line 1, column 3: expected a digit, found `e`"),
        ("1e", "line 1, column 3: expected a digit, found the end"),
        ("1E+", "line 1, column 4: expected a digit, found the end"),
        ("1e+-1", "line 1, column 4: expected a digit, found \"-\""),
        (
            "1_000",
            "line 1, column 2: expected the end after the value, found \"_\"",
        ),
        (
            "0x10",
            "line 1, column 2: expected the end after the value, found `x`",
        ),
        ("१", "line 1, column 1: expected a value, found \"१\""),
    ] {
        assert_eq!(again(text), want, "{text:?}");
    }
}

#[test]
fn a_string_is_closed_and_has_only_the_escapes_of_json() {
    const HALF: &str = "half of a surrogate pair";
    for (text, want) in [
        (
            "\"äb",
            "line 1, column 4: the text ends inside a string".to_string(),
        ),
        (
            "\"a\\\"",
            "line 1, column 5: the text ends inside a string".to_string(),
        ),
        (
            "\"ä\nb\"",
            "line 1, column 3: \"\\n\" in a string has to be written as an escape".to_string(),
        ),
        (
            "{\"\u{1f}\":1}",
            "line 1, column 3: \"\\u001f\" in a string has to be written as an escape".to_string(),
        ),
        (
            r#""ab\x""#,
            "line 1, column 4: no such escape in JSON".to_string(),
        ),
        (
            r#""\U0041""#,
            "line 1, column 2: no such escape in JSON".to_string(),
        ),
        (
            "\"\\",
            "line 1, column 2: no such escape in JSON".to_string(),
        ),
        (
            r#""\u12G4""#,
            "line 1, column 6: expected four hex digits after `\\u`, found `G`".to_string(),
        ),
        (
            r#""\u123""#,
            "line 1, column 7: expected four hex digits after `\\u`, found \"\\\"\"".to_string(),
        ),
        (r#""\ud800""#, format!("line 1, column 2: {HALF}")),
        (r#""ä\uDBFFx""#, format!("line 1, column 3: {HALF}")),
        (r#""\udc00\ud800""#, format!("line 1, column 2: {HALF}")),
        (r#""\udfff""#, format!("line 1, column 2: {HALF}")),
        (r#""\udc00\udc00""#, format!("line 1, column 2: {HALF}")),
        (r#""\ud800\n""#, format!("line 1, column 2: {HALF}")),
        (r#""\ud800\udbff""#, format!("line 1, column 2: {HALF}")),
        (r#""\ud800\ue000""#, format!("line 1, column 2: {HALF}")),
    ] {
        assert_eq!(again(text), want, "{text:?}");
    }
}

#[test]
fn a_key_that_is_there_twice_is_an_error_at_the_second() {
    for (text, want) in [
        (
            "{\"a\":1,\n \"ä\":2, \"a\":3}",
            "line 2, column 9: the key \"a\" is there twice",
        ),
        (
            r#"{"a\n":1,"\u0061\n":1}"#,
            r#"line 1, column 10: the key "a\n" is there twice"#,
        ),
        (
            r#"[{"":1,"":x}]"#,
            r#"line 1, column 8: the key "" is there twice"#,
        ),
    ] {
        assert_eq!(again(text), want, "{text:?}");
    }
    let apart = r#"{"a":{"a":1},"A":[{"a":2}]}"#;
    assert_eq!(again(apart), apart);
}

#[test]
fn more_than_256_levels_are_an_error_and_no_crash() {
    const DEEP: &str = "more than 256 lists and objects inside each other";
    let deepest = format!("{}{}", "[".repeat(256), "]".repeat(256));
    assert_eq!(again(&deepest), deepest);
    let many = format!("[{deepest}]");
    assert_eq!(again(&many), format!("line 1, column 257: {DEEP}"));
    let side_by_side = format!("[{}{{}}]", "[],{},".repeat(300));
    assert_eq!(again(&side_by_side), side_by_side);
    assert_eq!(
        printed(&["brackets"]),
        format!("line 1, column 257: {DEEP}")
    );
    assert_eq!(
        printed(&["objects"]),
        format!("line 1, column 1281: {DEEP}")
    );
}

#[test]
fn a_value_that_a_program_built_is_written_at_any_depth() {
    assert_eq!(
        printed(&["deep"]),
        "40004 true {\"a\":[{\"a\":\nline 1, column 769: more than 256 lists and objects inside each other"
    );
}

#[test]
fn a_number_that_is_none_stops_the_program_instead_of_wrong_json() {
    assert_eq!(printed(&["number", "-1.5e3"]), "[-1.5e3]");
    for (number, shown) in [
        ("", r#""""#),
        ("NaN", r#""NaN""#),
        ("-inf", r#""-inf""#),
        ("1,2", r#""1,2""#),
        ("1 ", r#""1 ""#),
        ("+1", r#""+1""#),
        ("01", r#""01""#),
        ("1\n", r#""1\n""#),
    ] {
        let (out, err, code) = answer(Command::new(built()).args(["number", number]));
        assert_eq!((out.as_str(), code), ("", Some(2)), "{number:?}");
        let want = format!("panic: write: {shown} is not a JSON number (main.dif:");
        assert!(err.starts_with(&want), "{err}");
    }
}

const TREE: &str = r#"{"a":[1,{"b":2}],"0":3}"#;

#[test]
fn at_follows_fields_and_places_or_gives_none() {
    for (path, want) in [
        (&["a", "1", "b"][..], r#"some(Value.Number("2"))"#),
        (&["a", "0"], r#"some(Value.Number("1"))"#),
        (&["0"], r#"some(Value.Number("3"))"#),
        (&["a", "2"], "none"),
        (&["a", "-1"], "none"),
        (&["a", "01"], "none"),
        (&["a", "+1"], "none"),
        (&["a", "b"], "none"),
        (&["b"], "none"),
        (&["0", "0"], "none"),
    ] {
        assert_eq!(printed(&[&["at", TREE], path].concat()), want, "{path:?}");
    }
    assert_eq!(printed(&["at", "5"]), r#"some(Value.Number("5"))"#);
}

#[test]
fn set_changes_one_place_or_nothing() {
    for (path, want) in [
        (&["a", "1", "b"][..], r#"true {"a":[1,{"b":"new"}],"0":3}"#),
        (
            &["a", "1", "c"],
            r#"true {"a":[1,{"b":2,"c":"new"}],"0":3}"#,
        ),
        (&["a", "0"], r#"true {"a":["new",{"b":2}],"0":3}"#),
        (&["a"], r#"true {"a":"new","0":3}"#),
        (&["z"], r#"true {"a":[1,{"b":2}],"0":3,"z":"new"}"#),
        (&[], r#"true "new""#),
        (&["a", "2"], &format!("false {TREE}")),
        (&["a", "01"], &format!("false {TREE}")),
        (&["0", "x"], &format!("false {TREE}")),
        (&["z", "x"], &format!("false {TREE}")),
    ] {
        assert_eq!(printed(&[&["set", TREE], path].concat()), want, "{path:?}");
    }
}

fn setting(file: &Path, args: &[&str]) -> (String, String, Option<i32>) {
    let example = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/setting.dif");
    answer(
        dif_command::dif()
            .args(["run", example])
            .arg(file)
            .args(args),
    )
}

fn ended(out: &str, err: &str, code: i32) -> (String, String, Option<i32>) {
    (out.to_string(), err.to_string(), Some(code))
}

#[test]
fn the_example_shows_and_changes_a_setting_or_says_why_not() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("json-module-example");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("app.json");
    std::fs::write(
        &file,
        "{\n  \"server\": {\"port\": 80, \"names\": [\"a\"]}\n}\n",
    )
    .unwrap();
    assert_eq!(setting(&file, &["server.port"]), ended("80\n", "", 0));
    assert_eq!(setting(&file, &["server.names.0", "b c"]), ended("", "", 0));
    assert_eq!(setting(&file, &["server.port", "8081"]), ended("", "", 0));
    let changed = "{\"server\":{\"port\":8081,\"names\":[\"b c\"]}}\n";
    assert_eq!(std::fs::read_to_string(&file).unwrap(), changed);
    assert_eq!(setting(&file, &["server.names.0"]), ended("b c\n", "", 0));
    let missing = "error: there is no setting server.host.name\n";
    assert_eq!(setting(&file, &["server.host.name"]), ended("", missing, 1));
    assert_eq!(
        setting(&file, &["server.host.name", "x"]),
        ended("", missing, 1)
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), changed);
    std::fs::write(&file, "{\n\t\"port\": 80,\n}\n").unwrap();
    let (_, err, code) = setting(&file, &["port"]);
    assert!(
        err.ends_with("app.json: line 3, column 1: a comma in front of `}`\n"),
        "{err}"
    );
    assert_eq!(code, Some(1));
}
