//! Diagnostics of `dif check` for the first language subset: codes, positions,
//! hints, and the rule "one cause, one message" (spec §0.1).

use dif::check_source;
use dif::diag::Diag;

mod dif_command;

fn codes(src: &str) -> Vec<&'static str> {
    check_source(src).into_iter().map(|d| d.code()).collect()
}

/// The source wrapped in `void main() { … }`, each line indented by 4.
fn in_main(body: &str) -> String {
    let lines: Vec<String> = body.lines().map(|l| format!("    {l}")).collect();
    format!("void main() {{\n{}\n}}\n", lines.join("\n"))
}

/// Exactly one diagnostic.
fn one(src: &str) -> Diag {
    let ds = check_source(src);
    assert_eq!(
        ds.len(),
        1,
        "expected one diagnostic for {src:?}, got {ds:#?}"
    );
    ds.into_iter().next().unwrap()
}

fn hint(d: &Diag) -> &str {
    d.hint.as_deref().unwrap_or("")
}

const NONE: [&str; 0] = [];

#[test]
fn examples_are_clean() {
    for f in ["examples/hello.dif", "examples/fib.dif"] {
        let path = format!("{}/{f}", env!("CARGO_MANIFEST_DIR"));
        let src = std::fs::read_to_string(&path).unwrap();
        assert_eq!(check_source(&src), vec![], "{f}");
    }
    let src = "int add(int a,\n        int b) {\n    return a +\n        b\n}\n\nvoid main() {\n    print(\"sum {add(1, 2)}\")\n}\n";
    assert_eq!(codes(src), NONE);
}

#[test]
fn foreign_syntax() {
    let d = one(&in_main("int i = 0\ni++"));
    assert_eq!((d.code(), hint(&d)), ("L7", "use i += 1"));
    let d = one(&in_main("var x = 5\nprint(x)"));
    assert_eq!(
        (d.code(), d.pos.line, d.pos.col, hint(&d)),
        ("R2", 2, 5, "the value is an int, so write int x = 5")
    );
    let d = one("fn add(a: int) {\n}\n");
    assert_eq!(d.code(), "R2");
    assert!(hint(&d).contains("return type comes first"));
    let d = one(&in_main("for (int i = 0; i < 3; i++) {\n    print(i);\n}"));
    assert_eq!(
        (d.code(), d.pos.col, hint(&d)),
        ("R11", 5, "for int i in range(3)")
    );
    let d = one(&in_main("for (int i = 2; i < n; i += 1) {\n}"));
    assert_eq!(hint(&d), "for int i in range(2, n)");
    assert_eq!(codes("/* x */\nvoid main() {\n}\n"), ["L2"]);
}

#[test]
fn elif_where_it_is_written() {
    // B3: after `}` on the same line, on the next line, and alone
    for body in [
        "int x = 1\nif x > 0 {\n} elif x < 0 {\n}",
        "int x = 1\nif x > 0 {\n}\nelif x < 0 {\n}",
        "elif x {\n}",
    ] {
        let d = one(&in_main(body));
        assert_eq!((d.code(), hint(&d)), ("R3", "use else if"), "{body}");
    }
    // the branch after `elif` is still read: its errors are its own
    assert_eq!(
        codes(&in_main(
            "int x = 1\nif x > 0 {\n} elif x < 0 {\n    var y = 2\n}"
        )),
        ["R3", "R2"]
    );
}

#[test]
fn elif_in_an_if_used_as_a_value() {
    let program = |value: &str| {
        format!(
            "int pick(int n) {{\n\treturn {value}\n}}\n\nvoid main() {{\n\tprint(pick(1))\n}}\n"
        )
    };
    for value in [
        "if n > 3: 1 elif n > 2: 2 else: 3",
        "if n > 3: 1 elsif n > 2: 2 else: 3",
        "if n > 3: n elif n > 2: 2 else: 3",
        "if n > 3: 1\n\t\telif n > 2: 2 else: 3",
        "if n > 3 { 1 } elif n > 2 { 2 } else { 3 }",
        "if n > 3 {\n\t\t1\n\t}\n\telif n > 2 {\n\t\t2\n\t} else {\n\t\t3\n\t}",
        "[if n > 3: 1 elif n > 2: 2 else: 3][0]",
    ] {
        let src = program(value);
        let d = one(&src);
        assert_eq!((d.id, hint(&d)), ("R3.elif", "use else if"), "{value}");
        let (fixed, left, _) = dif::fix_source("main.dif", &src, false);
        assert!(fixed.contains("else if n > 2"), "{fixed}");
        assert!(left.is_empty(), "{fixed}{left:?}");
    }
}

#[test]
fn elif_behind_a_variant_name_is_not_a_declaration() {
    let src = "enum Keys {\n\tWrongKey\n\tOther\n}\n\nKeys pick(bool a) {\n\treturn if a: Keys.WrongKey elif !a: Keys.Other else: Keys.Other\n}\n\nvoid main() {\n\tprint(pick(true))\n}\n";
    assert_eq!(one(src).id, "R3.elif");
    let bare = src
        .replace("Keys.WrongKey elif", "WrongKey elif")
        .replace("Keys.Other", "Other");
    assert_eq!(one(&bare).id, "R3.elif");
}

#[test]
fn elif_as_a_name_behind_the_colon_of_an_if_stays_a_declaration() {
    let d = one(&in_main("int x = if true: int elif = 3 else: 2"));
    assert_eq!(d.id, "R3.colon_declaration");
    assert_eq!(
        codes(&in_main("int elif = 1\nprint(if elif > 0: elif else: 2)")),
        NONE
    );
}

#[test]
fn precedence_errors() {
    assert_eq!(codes(&in_main("bool b = 1 < 2 <= 3 < 4")), NONE);
    let d = one(&in_main("bool b = 1 < 2 > 0"));
    assert_eq!((d.code(), hint(&d)), ("S2", "write 1 < 2 && 2 > 0"));
    let d = one(&in_main("bool b = 1 < 2 == true"));
    assert_eq!(hint(&d), "write 1 < 2 && 2 == true");
    let d = one(&in_main("bool b = true && false || true"));
    assert_eq!(
        (d.code(), hint(&d)),
        ("S3", "add parentheses: (true && false) || true")
    );
    let d = one(&in_main("bool x = true\nbool b = x || x || x && x"));
    assert_eq!(hint(&d), "add parentheses: x || x || (x && x)");
    assert_eq!(codes(&in_main("bool b = (true && false) || true")), NONE);
    assert_eq!(codes(&in_main("bool b = 1 & 2 == 2")), NONE);
}

#[test]
fn statement_and_block_rules() {
    let d = one("print(\"Hallo\")\n");
    assert_eq!((d.code(), d.pos.line, d.pos.col), ("R1", 1, 1));
    let d = one(&in_main("int n = 3\nif n > 0\n{\n    n -= 1\n}"));
    assert_eq!(
        (d.code(), d.pos.line, d.pos.col, hint(&d)),
        ("R3", 3, 13, "if n > 0 {")
    );
    assert_eq!(codes(&in_main("int a = 1 int b = 2")), ["R3"]);
    assert_eq!(codes(&in_main("int a = 1;")), ["L3"]);
    assert_eq!(codes(&in_main("1 + 2")), ["S4"]);
    assert_eq!(codes("int x = 1\n"), ["R4"]);
    assert_eq!(codes(&in_main("int n")), ["R2"]);
    assert_eq!(codes(&in_main("if true {\n}\nelse {\n}")), ["R3"]);
}

#[test]
fn one_cause_one_message() {
    // B2: each of these is one mistake and gets one diagnostic
    let cases: &[(&str, &str, &str)] = &[
        ("for i in range(10) {\n}", "R2", "for int i in range(10)"),
        ("bool ok = true\nprint(ok)", "S1", "choose another name"),
        ("int test = 1\nprint(test)", "S1", "choose another name"),
        (
            "print(\"abc)\nprint(1)",
            "L5",
            "add `\"` at the end of the string",
        ),
        ("print(1\nprint(2)", "S1", "add `)`"),
        (
            "print(\"a {x\")",
            "L6",
            "close it with `}`, or write \\{ for a literal brace",
        ),
        (
            "int größe = 1\nprint(größe)",
            "L1",
            "names use ASCII letters, digits and _",
        ),
        (
            "print(1))",
            "S1",
            "it has no matching opening bracket; remove it",
        ),
        (
            "int a = 1\nint b = 2\na = b = 1",
            "S1",
            "an assignment has no value; assign each variable on its own line",
        ),
        ("int x = 1\nif x = 1 {\n}", "S1", "if x == 1 {"),
        (
            "def helper():\n    return 1",
            "R2",
            "the return type comes first, for example int helper(int a, int b)",
        ),
    ];
    for (body, code, h) in cases {
        let d = one(&in_main(body));
        assert_eq!((d.code(), hint(&d)), (*code, *h), "{body}");
    }
    // the missing `)` is reported where it was opened
    let d = one(&in_main("print(1\nprint(2)"));
    assert_eq!((d.pos.line, d.pos.col), (2, 10));
    // headers in other spellings: one R2 with the whole header
    let d = one("int add(a: int, b: int) {\n    return a + b\n}\n");
    assert_eq!((d.code(), hint(&d)), ("R2", "int add(int a, int b) {"));
    let d = one("void add(int a, int b) -> int {\n    return a + b\n}\n");
    assert_eq!((d.code(), hint(&d)), ("R2", "int add(int a, int b) {"));
    let d = one("void main(void) {\n}\n");
    assert_eq!((d.code(), hint(&d)), ("S1", "void main() {"));
    let d = one("void main {\n}\n");
    assert_eq!((d.code(), hint(&d)), ("S1", "void main() {"));
    // top level
    let d = one("let x = 5\n");
    assert_eq!(
        (d.code(), hint(&d)),
        ("R2", "the value is an int, so write const int x = 5")
    );
    let d = one("int x\n");
    let moved =
        "if it never changes: const int x = …; else declare it in main and pass it with mut";
    assert_eq!((d.code(), hint(&d)), ("R4", moved));
    let d = one("}\nvoid main() {\n}\n");
    assert_eq!((d.code(), d.pos.line), ("S1", 1));
    assert_eq!(
        codes("def main():\n    print(\"hi\")\n\nvoid f() {\n}\n"),
        ["R2"]
    );
}

#[test]
fn missing_brace() {
    // at the end of the file: once, at the innermost open block
    let d = one("void main() {\n    if true {\n");
    assert_eq!(
        (d.code(), d.pos.line, d.pos.col, hint(&d)),
        ("S1", 2, 13, "add `}`")
    );
    // before the next function: once, and the next function is read normally
    let src = "void main() {\n    if true {\n    }\n\nvoid f() {\n    var y = 1\n}\n";
    let ds = check_source(src);
    assert_eq!(
        ds.iter().map(|d| d.code()).collect::<Vec<_>>(),
        ["S1", "R2"]
    );
    assert_eq!((ds[0].pos.line, hint(&ds[0])), (1, "add `}` before line 5"));
}

#[test]
fn literals_and_characters() {
    // B4 and N5: forms outside the grammar are one L8, no follow-up error
    for lit in ["0X10", "0x_ff", "1e1_0", "0b102", "0xfg", "1e", "1e+"] {
        assert_eq!(codes(&in_main(&format!("int x = {lit}"))), ["L8"], "{lit}");
    }
    assert_eq!(codes(&in_main("print(\"\\u{1_F600}\")")), ["L6"]);
    // invisible characters are named, not printed
    let d = one("\u{FEFF}void main() {\n}\n");
    assert_eq!(d.code(), "L1");
    assert!(d.msg.contains("U+FEFF"), "{}", d.msg);
    let d = one(&in_main("int x =\u{A0}1"));
    assert!(d.msg.contains("U+00A0"), "{}", d.msg);
}

#[test]
fn hints_fix_the_error() {
    // N3: S4 hints do not suggest new errors
    let d = one(&in_main("int a = 1\na == 1"));
    assert_eq!((d.code(), hint(&d)), ("S4", "to assign, write a = 1"));
    let d = one(&in_main("print"));
    assert_eq!(hint(&d), "to call it, write print(…)");
    // N7: L7 also for prefix forms
    let d = one(&in_main("int i = 0\n++i"));
    assert_eq!((d.code(), hint(&d)), ("L7", "use i += 1"));
    let d = one(&in_main("int i = --1"));
    assert_eq!(hint(&d), "write -(-1)");
}

#[test]
fn comments_and_strings_cut_cleanly() {
    // a block comment over two lines ends its line; an unclosed one ends with its line
    assert_eq!(codes(&in_main("int a = 1 /* x\n*/ int b = 2")), ["L2"]);
    assert_eq!(codes(&in_main("/* x\nint a = 1")), ["L2"]);
    // `\` at the end of the line is part of the open string, not a second error
    assert_eq!(codes(&in_main("print(\"abc\\\nprint(1)")), ["L5"]);
    // a format, known or not, is one S1 at its `:`; the expression is still read
    let d = one(&in_main("int x = 1\nprint(\"{x:q}\")"));
    assert_eq!((d.id, d.pos.line, d.pos.col), ("S1.format_spec", 3, 14));
    assert_eq!(
        d.msg,
        "`{x:q}` has a format after the `:`, which does not exist"
    );
    let d = one(&in_main("print(\"{y:.f}\")"));
    assert_eq!(d.id, "R4.unknown_name");
    // an operator at the start of a line says why
    let d = one(&in_main("int a = 1\nint b = a\n    * 2"));
    assert!(
        hint(&d).starts_with("a line that starts with an operator"),
        "{d:?}"
    );
}

#[test]
fn no_crash_on_broken_input() {
    // B1: `for (` at the end of the file (the cut-off statement is the one cause)
    assert_eq!(codes("void main() {\n    for ("), ["R11"]);
    assert_eq!(codes("void main() {\n    for(/*"), ["R11", "L2"]);
    assert_eq!(codes(&in_main("for (")), ["R11"]);
    for src in [
        "",
        "\n\n",
        "// only a comment",
        "}",
        "{",
        "(",
        "\"",
        "void",
        "void main(",
        "int x =",
    ] {
        let _ = check_source(src);
    }
}

#[test]
fn deep_nesting_is_an_error_not_a_crash() {
    // N1
    let deep = format!("_ = {}1{}", "(".repeat(10_000), ")".repeat(10_000));
    assert_eq!(codes(&in_main(&deep)), ["S1"]);
    let ifs = "if true {\n".repeat(10_000) + &"}\n".repeat(10_000);
    let ds = check_source(&in_main(&ifs));
    assert_eq!(ds.len(), 1);
    assert!(ds[0].msg.contains("nesting is deeper than 256 levels"));
}

#[test]
fn declaration_cut_off_by_end_of_file_is_one_message() {
    for src in [
        "int x =",
        "void main() {\n    int x =",
        "void main() {\n    int x =\n",
    ] {
        assert_eq!(one(src).code(), "S1", "{src:?}");
    }
}

/// `+% -% *%` are gone (L7): one message at the operator, the method form as hint and fix.
#[test]
fn wrapping_operators_are_an_error() {
    // (expression, operator, hint and fix, column of the operator in line 4)
    let cases = [
        ("a +% 10", "+%", "a.wrap_add(10)", 13),
        ("a -% b", "-%", "a.wrap_sub(b)", 13),
        ("a *% b", "*%", "a.wrap_mul(b)", 13),
        // a left operand that is not a name, call, field, index or parenthesis gets parentheses
        ("250 +% 10", "+%", "(250).wrap_add(10)", 15),
        ("a * 2 -% b", "-%", "(a * 2).wrap_sub(b)", 17),
        ("-a *% b", "*%", "(-a).wrap_mul(b)", 14),
        ("a.min(b) +% 1", "+%", "a.min(b).wrap_add(1)", 20),
        ("(a + 1) *% b", "*%", "(a + 1).wrap_mul(b)", 19),
    ];
    for (expr, op, want, col) in cases {
        let src = in_main(&format!("u8 a = 250\nu8 b = 3\nprint({expr})"));
        let d = one(&src);
        let msg = format!("`{op}` does not exist");
        assert_eq!(
            (d.id, d.pos.line, d.pos.col, d.msg.as_str(), hint(&d)),
            ("L7.wrap_operator", 4, col, msg.as_str(), want),
            "{expr}"
        );
        // the fix replaces the whole expression with the hint
        let f = d.fix.expect("a fix");
        assert_eq!(&src[f.offset as usize..f.end as usize], expr);
        assert_eq!(f.text, want);
    }
}

/// The diagnostics of a program given as bytes, so that it need not be UTF-8.
fn of_bytes(bytes: &[u8]) -> Vec<Diag> {
    dif::compile("main.dif", bytes).err().unwrap_or_default()
}

/// Id, line, column, offset, message and hint of the only diagnostic of `bytes`.
fn one_of_bytes(bytes: &[u8]) -> (&'static str, u32, u32, u32, String, String) {
    let ds = of_bytes(bytes);
    assert_eq!(ds.len(), 1, "{bytes:?}: {ds:#?}");
    let d = &ds[0];
    assert_eq!(d.fix, None, "{bytes:?}");
    let (at, hint) = (d.pos, hint(d).to_string());
    (d.id, at.line, at.col, at.offset, d.msg.clone(), hint)
}

#[test]
fn utf16_with_a_byte_order_mark_is_named() {
    let want = (
        "L1.utf16",
        1,
        1,
        0,
        "this file is UTF-16, source files are UTF-8".to_string(),
        "save the file as UTF-8".to_string(),
    );
    for bytes in [
        &b"\xFF\xFEv\0\n\0"[..],
        b"\xFE\xFF\0v\0\n",
        b"\xFF\xFE",
        b"\xFE\xFF",
        b"\xFF\xFE\0",
    ] {
        assert_eq!(one_of_bytes(bytes), want, "{bytes:?}");
    }
}

#[test]
fn an_invalid_byte_is_named_at_its_place() {
    let cases: &[(&[u8], u32, u32, u32, &str)] = &[
        // the mark of UTF-32 is not guessed
        (b"\xFF\xFE\0\0v\0\0\0", 1, 1, 0, "0xFF"),
        // UTF-16 marks count only at the start
        (b" \xFF\xFE", 1, 2, 1, "0xFF"),
        // Latin-1 in the second line of a CR LF file
        (
            b"void main() {\r\n\tprint(\"\xFC\")\r\n}\r\n",
            2,
            9,
            23,
            "0xFC",
        ),
        // the byte order mark is one column, as for every other diagnostic
        (b"\xEF\xBB\xBF\xFC", 1, 2, 3, "0xFC"),
        // columns count characters, not bytes
        (b"// \xC3\xA4\xFC", 1, 5, 5, "0xFC"),
        // a character cut off by the end of the file: its first byte
        (b"// a\n// \xE2\x82", 2, 4, 8, "0xE2"),
    ];
    for &(bytes, line, col, offset, byte) in cases {
        let want = (
            "L1.invalid_utf8",
            line,
            col,
            offset,
            format!("byte {byte} is not valid UTF-8"),
            "save the file as UTF-8".to_string(),
        );
        assert_eq!(one_of_bytes(bytes), want, "{bytes:?}");
    }
}

#[test]
fn a_byte_order_mark_has_a_fix_and_its_hint_depends_on_the_place() {
    let found = |src: &str| -> Vec<(u32, u32, String, u32, u32, String)> {
        of_bytes(src.as_bytes())
            .iter()
            .filter(|d| d.id == "L1.invisible")
            .map(|d| {
                let f = d.fix.as_deref().expect("a fix");
                let hint = hint(d).to_string();
                (d.pos.line, d.pos.col, hint, f.offset, f.end, f.text.clone())
            })
            .collect()
    };
    let without = "save the file as UTF-8 without BOM".to_string();
    let remove = "remove it".to_string();
    let first = (1, 1, without, 0, 3, String::new());
    assert_eq!(
        found("\u{FEFF}void main() {\n}\n"),
        std::slice::from_ref(&first)
    );
    assert_eq!(found("\u{FEFF}"), std::slice::from_ref(&first));
    assert_eq!(
        found("\u{FEFF}\u{FEFF}void main() {\n}\n"),
        [first, (1, 2, remove.clone(), 3, 6, String::new())]
    );
    assert_eq!(
        found("void main() {\n\u{FEFF}}\n"),
        [(2, 1, remove, 14, 17, String::new())]
    );
    assert_eq!(
        found("// \u{FEFF}\nvoid main() {\n\tprint(\"\u{FEFF}\")\n}\n"),
        []
    );
    // an empty file is valid UTF-8
    assert_eq!(
        of_bytes(b"").iter().map(|d| d.code()).collect::<Vec<_>>(),
        ["R1"]
    );
}

/// One broken file, every command that reads source: the same message, the file unchanged.
#[test]
fn every_command_names_the_encoding_alike() {
    let dir = std::env::temp_dir().join(format!("dif-encoding-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cases: &[(&[u8], &str, &str)] = &[
        (
            b"\xFF\xFEv\0o\0i\0d\0",
            "1:1: error[L1]: this file is UTF-16, source files are UTF-8",
            "L1.utf16",
        ),
        (
            b"void main() {\n\t// \xFC\n}\n",
            "2:5: error[L1]: byte 0xFC is not valid UTF-8",
            "L1.invalid_utf8",
        ),
    ];
    for &(bytes, text, id) in cases {
        let file = dir.join("main.dif");
        std::fs::write(&file, bytes).unwrap();
        let commands: &[(&[&str], i32)] = &[
            (&["check", "main.dif"], 1),
            (&["check", "--json", "main.dif"], 1),
            (&["run", "main.dif"], 1),
            (&["build", "main.dif"], 1),
            (&["test", "main.dif"], 2),
            (&["fix", "main.dif"], 1),
            (&["fmt", "main.dif"], 1),
            (&["fmt", "-"], 1),
        ];
        for &(args, code) in commands {
            let r = dif_command::dif()
                .current_dir(&dir)
                .args(args)
                .stdin(std::fs::File::open(&file).unwrap())
                .output()
                .unwrap();
            let out = String::from_utf8_lossy(&r.stdout);
            let err = String::from_utf8_lossy(&r.stderr);
            assert_eq!(r.status.code(), Some(code), "{args:?}: {out}{err}");
            if args.contains(&"--json") {
                assert!(out.contains(&format!("\"id\":\"{id}\"")), "{out}");
                assert!(out.contains("\"hint\":\"save the file as UTF-8\""), "{out}");
                assert!(!out.contains("\"fix\""), "{out}");
            } else {
                let name = if args == ["fmt", "-"] {
                    "<stdin>"
                } else {
                    "main.dif"
                };
                let want = format!("{name}:{text}");
                assert!(err.starts_with(&want), "{args:?}: {err}");
                assert!(err.contains("save the file as UTF-8"), "{args:?}: {err}");
                assert_eq!(out, "", "{args:?}");
            }
            assert_eq!(std::fs::read(&file).unwrap(), bytes, "{args:?}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_loop_behind_the_colon_of_a_function_names_what_may_stand_there() {
    let src = "void f(int n): for int i in range(n): print(i)\n\nvoid main() {\n\tf(1)\n}\n";
    let diags = dif::check_source(src);
    assert_eq!(
        diags[0].msg,
        "`for` stands behind the `:` of the function, which takes only a call, an assignment, return or a switch"
    );
    let hint = diags[0].hint.as_deref();
    assert_eq!(hint, Some("put the body in braces: void f(int n) { … }"));
}
