//! Messages that people meet in their first programs: a name without its type, text in single
//! quotes, `(_)` behind a variant, and a file error that ends `main`. What a hint suggests is
//! written out, compiled and run.

mod dif_command;

use std::path::Path;

const ROBOT: &str = "struct Robot {\n\tstr name\n\tint energy\n}\n\n";
const SHAPE: &str = "enum Shape {\n\tDot\n\tSquare(int side)\n}\n\n";

/// `line:col id: message (hint)` of every diagnostic.
fn messages(src: &str) -> Vec<String> {
    let said = |d: dif::diag::Diag| {
        let hint = d.hint.map_or(String::new(), |h| format!(" ({h})"));
        format!("{}:{} {}: {}{hint}", d.pos.line, d.pos.col, d.id, d.msg)
    };
    dif::check_source(src).into_iter().map(said).collect()
}

/// `main` with these lines, behind `before`.
fn main_with(before: &str, lines: &[&str]) -> String {
    format!("{before}void main() {{\n\t{}\n}}\n", lines.join("\n\t"))
}

/// Writes the files, runs `dif <command> main.dif` and returns stdout, stderr and the exit code.
fn dif(command: &str, files: &[(&str, &str)]) -> (String, String, Option<i32>) {
    let folder = dif_command::new_cache_folder();
    for (name, text) in files {
        std::fs::write(folder.join(name), text).unwrap();
    }
    let out = dif_command::dif()
        .current_dir(&folder)
        .args([command, "main.dif"])
        .output()
        .unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (text(&out.stdout), text(&out.stderr), out.status.code())
}

#[track_caller]
fn prints(src: &str, stdout: &str) {
    assert_eq!(messages(src), [""; 0], "{src}");
    let ran = dif("run", &[("main.dif", src)]);
    assert_eq!(ran, (stdout.into(), String::new(), Some(0)), "{src}");
}

// ---- a name without a declaration ----

const ROB: &str = "rob = Robot{name: \"Rob\", energy: 3}";

#[test]
fn test_a_missing_declaration_is_reported_once_however_often_the_name_is_used() {
    let uses = [
        ROB,
        "print(rob.name)",
        "rob.energy -= 1",
        "print(\"{rob.energy}\")",
        "rob = Robot{name: \"Ada\", energy: 1}",
        "print(rob)",
    ];
    let src = main_with(ROBOT, &uses);
    let hint = format!("declare it with a type: Robot {ROB}");
    let want = format!("7:2 R2.not_declared: `rob` is not declared ({hint})");
    assert_eq!(messages(&src), [want]);
    let fixed = src.replacen("rob = ", "Robot rob = ", 1);
    prints(&fixed, "Rob\n2\nRobot{name: \"Ada\", energy: 1}\n");
}

#[test]
fn test_other_mistakes_beside_a_missing_declaration_are_still_reported() {
    let lines = [
        ROB,
        "print(rob.nam)",
        "print(rab)",
        "rob.energy = \"full\"",
        "ada = 1",
    ];
    let found = messages(&main_with(ROBOT, &lines));
    let found: Vec<&str> = found
        .iter()
        .map(|m| m.split(" (").next().unwrap())
        .collect();
    let want = [
        "7:2 R2.not_declared: `rob` is not declared",
        "8:8 R4.no_field: `Robot` has no field `nam`",
        "9:8 R4.unknown_name: unknown name `rab`",
        "10:15 R8.type_mismatch: expected int, found str",
        "11:2 R2.not_declared: `ada` is not declared",
    ];
    assert_eq!(found, want);
}

#[test]
fn test_a_name_that_is_never_assigned_is_unknown() {
    let src = main_with("", &["print(rob)"]);
    assert_eq!(messages(&src), ["2:8 R4.unknown_name: unknown name `rob`"]);
}

#[test]
fn test_the_assumed_variable_ends_with_its_block() {
    let src = main_with("", &["if true: n = 1", "print(n)"]);
    let want = [
        "2:11 R2.not_declared: `n` is not declared (declare it with a type: int n = 1)",
        "3:8 R4.unknown_name: unknown name `n`",
    ];
    assert_eq!(messages(&src), want);
}

#[test]
fn test_a_declaration_after_the_assignment_is_no_second_one() {
    let src = main_with("", &["n = 1", "int n = 2", "print(n)"]);
    let want = "2:2 R2.not_declared: `n` is not declared (declare it with a type: int n = 1)";
    assert_eq!(messages(&src), [want]);
}

/// Without a type for the value only its own line has messages.
#[test]
fn test_uses_of_a_name_with_an_unknown_type_are_silent() {
    let before = format!("{SHAPE}struct Box[T] {{\n\tT v\n}}\n\nstr show[T](T v): \"{{v}}\"\n\n[]T empty[T](): []\n\n");
    for (value, own) in [
        ("none", "R12.none_place"),
        ("[]", "R8.empty_list_place"),
        ("{}", "R8.empty_map_place"),
        ("Dot", "R4.unknown_name"),
        ("err(1)", "R12.err_place"),
        ("Box{v: 1}", "R27.struct_needs_type"),
        ("empty()", "R27.type_arg_missing"),
    ] {
        let first = format!("x = {value}");
        let lines = [
            &first,
            "print(show(x))",
            "x = none",
            "x = []",
            "x = {}",
            "x = err(1)",
            "x = Box{v: 1}",
            "x = empty()",
            "x = Square(2)",
            "print(x ?? [])",
            "print(x == Dot)",
            "print(none != x)",
            "print(Dot == x)",
            "x = [{}]",
            "x = [none, err(1)]",
            "x.side += 1",
        ];
        let src = main_with(&before, &lines);
        let ids: Vec<&str> = dif::check_source(&src).iter().map(|d| d.id).collect();
        assert_eq!(ids, ["R2.not_declared", own], "{value}");
        let wrong = main_with(&before, &[&first, "x = [nope]"]);
        let last = messages(&wrong).pop();
        assert_eq!(last.unwrap(), "16:7 R4.unknown_name: unknown name `nope`");
    }
}

#[test]
fn test_a_name_that_cannot_be_declared_has_one_message_too() {
    for (before, name, value) in [
        (ROBOT, "Robot", "1"),
        ("", "len", "1"),
        ("void tell(): print(1)\n\n", "x", "tell()"),
    ] {
        let assigned = format!("{name} = {value}");
        let src = main_with(before, &[&assigned, &format!("print({name})")]);
        let ids: Vec<&str> = dif::check_source(&src).iter().map(|d| d.id).collect();
        assert_eq!(ids, ["R2.not_declared"], "{src}");
    }
}

#[test]
fn test_fix_leaves_a_missing_declaration_to_its_author() {
    let src = main_with(ROBOT, &[ROB, "print(rob)"]);
    let (text, left, applied) = dif::fix_source("main.dif", &src, false);
    assert_eq!((text, left.len(), applied), (src, 1, 0));
}

// ---- var ----

#[test]
fn test_var_names_the_type_that_the_value_shows() {
    for (word, value, ty, printed) in [
        (
            "var",
            "Robot{name: \"Rob\", energy: 3}",
            "Robot",
            "Robot{name: \"Rob\", energy: 3}",
        ),
        (
            "let",
            "Robot{\n\t\tname: \"Rob\",\n\t\tenergy: 3,\n\t}",
            "Robot",
            "Robot{name: \"Rob\", energy: 3}",
        ),
        ("auto", "Shape.Square(2)", "Shape", "Shape.Square(2)"),
    ] {
        let wrong = format!("{word} x = {value}");
        let right = format!("{ty} x = {value}");
        let before = format!("{ROBOT}{SHAPE}");
        let src = main_with(&before, &[&wrong, "print(x)"]);
        let hint = format!("the value is a {ty}, so write {right}");
        let want = format!(
            "12:2 R2.decl_needs_type: `x` has no type: `{word}` does not say which one ({hint})"
        );
        assert_eq!(messages(&src), [want]);
        let (fixed, left, applied) = dif::fix_source("main.dif", &src, false);
        assert_eq!((left, applied), (vec![], 1));
        assert_eq!(fixed, src.replace(&wrong, &right));
        prints(&fixed, &format!("{printed}\n"));
    }
}

#[test]
fn test_var_does_not_guess_a_type_that_the_value_does_not_show() {
    let before = format!("{SHAPE}struct Box[T] {{\n\tT v\n}}\n\nint one(): 1\n\n");
    for value in [
        "Box{v: 1}",
        "one()",
        "[1]",
        "word.len()",
        "Shape.Dot",
        "Shape.Square",
    ] {
        let src = main_with(&before, &[&format!("var x = {value}"), "print(x)"]);
        let hint = format!("write its type: T x = {value}");
        let want = format!(
            "13:2 R2.decl_needs_type: `x` has no type: `var` does not say which one ({hint})"
        );
        assert_eq!(messages(&src), [want]);
        assert_eq!(dif::fix_source("main.dif", &src, false).2, 0);
    }
}

#[test]
fn test_var_outside_of_functions_sends_a_struct_to_main() {
    let src = format!("{ROBOT}var {ROB}\n\nvoid main(): print(1)\n");
    let want = format!(
        "6:1 R2.decl_needs_type: `rob` has no type: `var` does not say which one (declare it in main: Robot {ROB})"
    );
    assert_eq!(messages(&src), [want]);
    assert_eq!(dif::fix_source("main.dif", &src, false).2, 0);
    let fixed = main_with(ROBOT, &[&format!("Robot {ROB}"), "print(rob.energy)"]);
    prints(&fixed, "3\n");
}

#[test]
fn test_var_names_a_type_of_a_module() {
    let geo = "pub struct Point {\n\tint x\n}\n\npub struct Box[T] {\n\tT v\n}\n";
    let main = "use geo\n\nvoid main() {\n\tvar p = geo.Point{x: 1}\n\tprint(p)\n}\n";
    let (_, err, _) = dif("check", &[("main.dif", main), ("geo.dif", geo)]);
    let hint = "the value is a geo.Point, so write geo.Point p = geo.Point{x: 1}";
    assert!(err.contains(hint), "{err}");
    let fixed = main.replace("var p", "geo.Point p");
    let ran = dif("run", &[("main.dif", &fixed), ("geo.dif", geo)]);
    assert_eq!(ran, ("Point{x: 1}\n".into(), String::new(), Some(0)));
    let generic = main.replace("geo.Point{x: 1}", "geo.Box{v: 1}");
    let (_, err, _) = dif("check", &[("main.dif", &generic), ("geo.dif", geo)]);
    assert!(err.contains("write its type: T p = geo.Box{v: 1}"), "{err}");
    let broken = format!("{geo}int one( {{\n");
    let (_, err, _) = dif("check", &[("main.dif", &generic), ("geo.dif", &broken)]);
    assert!(err.contains("write its type: T p = geo.Box{v: 1}"), "{err}");
}

// ---- text in single quotes ----

#[test]
fn test_text_in_single_quotes_becomes_a_string_that_inserts_its_values() {
    for (single, double, printed) in [
        (r#"'say "{w}"'"#, r#""say \"{w}\"""#, "say \"hi\""),
        (r"'{w}'", r#""{w}""#, "hi"),
        (r"'{w}{w.len() + 1}!'", r#""{w}{w.len() + 1}!""#, "hi3!"),
        (r#"'it\'s "{w}"'"#, r#""it\'s \"{w}\"""#, "it's \"hi\""),
        (r"'\{w\} is {w}'", r#""\{w\} is {w}""#, "{w} is hi"),
        (r"'a { b'", r#""a \{ b""#, "a { b"),
        (r"'a } b'", r#""a \} b""#, "a } b"),
        (r"'{} {w}'", r#""\{\} {w}""#, "{} hi"),
        (r"'{two words}'", r#""\{two words\}""#, "{two words}"),
        (r#"'{"n": {w}}'"#, r#""\{\"n\": {w}\}""#, "{\"n\": hi}"),
        (r"'\u{1F600}{w}\\'", r#""\u{1F600}{w}\\""#, "\u{1F600}hi\\"),
    ] {
        let src = main_with("", &["str w = \"hi\"", &format!("print({single})")]);
        let want = format!("3:8 L9.rune_many: `{single}` holds more than one character, but a rune is exactly one (write a string: {double})");
        assert_eq!(messages(&src), [want]);
        let right = format!("print({double})");
        let fixed = main_with("", &["str w = \"hi\"", "print(w)", &right]);
        prints(&fixed, &format!("hi\n{printed}\n"));
    }
}

#[test]
fn test_an_escaped_quote_does_not_close_a_rune() {
    let src = main_with("", &[r"rune r = 'ab\'"]);
    let want = "2:11 L9.rune_unclosed: rune literal is not closed (add ' at the end)";
    assert_eq!(messages(&src)[0], want);
}

// ---- `(_)` behind a variant ----

#[test]
fn test_a_pattern_that_names_nothing_says_that_its_parentheses_are_not_needed() {
    let src = "use std.io\n\nvoid main() {\n\tswitch io.read_file(\"no-such.txt\") {\n\tcase ok text: print(text)\n\tcase err NotFound(_): print(\"no file\")\n\tcase err e: print(e)\n\t}\n}\n";
    let want = "6:11 R10.nothing_bound: this pattern names none of the values of `io.IoErr.NotFound`, so it needs no `(_)` (case err NotFound:)";
    assert_eq!(messages(src), [want]);
    prints(&src.replace("NotFound(_)", "NotFound"), "no file\n");
}

// ---- an `io.IoErr` that ends main ----

/// Prints `before`, then ends `main` with `error`.
fn ends_with(error: &str) -> (String, String, Option<i32>) {
    let src = format!(
        "use std.io\n\nvoid!io.IoErr main() {{\n\tprint(\"before\")\n\treturn err {error}\n}}\n"
    );
    dif("run", &[("main.dif", &src)])
}

#[test]
fn test_every_file_error_that_ends_main_is_a_sentence() {
    for (error, sentence) in [
        (
            "NotFound(\"a b.txt\")",
            "a b.txt was not found: no such file or folder",
        ),
        ("NoPermission(\"a.txt\")", "no permission to use a.txt"),
        (
            "InvalidUtf8(\"memory.txt\")",
            "memory.txt holds text that is not UTF-8",
        ),
        (
            "Other(\"a.txt\", \"File exists\")",
            "cannot use a.txt: File exists",
        ),
        (
            "NotFound(\"\")",
            "\"\" was not found: no such file or folder",
        ),
        ("NoPermission(\"a\\nb\")", "no permission to use \"a\\nb\""),
        (
            "Other(\"ä\", \"a \\\"b\\\"\")",
            "cannot use ä: \"a \\\"b\\\"\"",
        ),
    ] {
        let want = (
            "before\n".to_string(),
            format!("error: {sentence}\n"),
            Some(1),
        );
        assert_eq!(ends_with(error), want);
    }
}

#[test]
fn test_a_real_file_error_reaches_main_as_a_sentence_under_any_module_name() {
    let src = "use std.io as files\n\nvoid!files.IoErr main() {\n\tprint(try files.read_file(\"bad.txt\"))\n}\n";
    let folder = dif_command::new_cache_folder();
    std::fs::write(folder.join("main.dif"), src).unwrap();
    std::fs::write(folder.join("bad.txt"), b"\xff").unwrap();
    let out = dif_command::dif()
        .current_dir(Path::new(&folder))
        .args(["run", "main.dif"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(err, "error: bad.txt holds text that is not UTF-8\n");
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn test_text_forms_of_a_file_error_stay_as_they_are() {
    let form = "IoErr.NotFound(\"a\")";
    let src = "use std.io\n\nvoid main() {\n\tio.IoErr e = NotFound(\"a\")\n\tprint(e)\n\tprint(\"{e}\")\n\tprint([e])\n}\n";
    prints(src, &format!("{form}\n{form}\n[{form}]\n"));
    let src = "use std.io\n\ntest \"reads\" {\n\tstr text = try io.read_file(\"a\")\n\tassert(text == \"\")\n}\n";
    let (out, _, code) = dif("test", &[("main.dif", src)]);
    assert!(out.contains(form), "{out}");
    assert_eq!(code, Some(1));
}

#[test]
fn test_an_own_error_type_that_ends_main_keeps_its_text_form() {
    let own = "use std.io\n\nenum AppErr {\n\tIo(io.IoErr cause)\n}\n\nvoid!AppErr main() {\n\tprint(try io.read_file(\"no-such.txt\") or Io)\n}\n";
    let want = "error: AppErr.Io(IoErr.NotFound(\"no-such.txt\"))\n";
    let ran = dif("run", &[("main.dif", own)]);
    assert_eq!(ran, (String::new(), want.into(), Some(1)));
    let module = "pub enum IoErr {\n\tNotFound(str path)\n}\n";
    let main = "use io\n\nvoid!io.IoErr main() {\n\treturn err NotFound(\"a\")\n}\n";
    let ran = dif("run", &[("main.dif", main), ("io.dif", module)]);
    let want = "error: IoErr.NotFound(\"a\")\n";
    assert_eq!(ran, (String::new(), want.into(), Some(1)));
}
