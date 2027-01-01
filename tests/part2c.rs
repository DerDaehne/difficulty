//! Part 2c in frontend and checker: types, literals, index, conversions, numbers per
//! width, builtin methods, `use std.…`, loops over collections and results (R2, R5, R6,
//! R8, R11, R14, R16, R28–R31, §4). One rule, one valid and one failing case each.

use dif::check_source;

/// The source wrapped in `void main() { … }`, each line indented by 4.
fn in_main(body: &str) -> String {
    let lines: Vec<String> = body.lines().map(|l| format!("    {l}")).collect();
    format!("void main() {{\n{}\n}}\n", lines.join("\n"))
}

/// All diagnostics as `line:col code message`, hint after ` | `.
fn diags(src: &str) -> Vec<String> {
    check_source(src)
        .iter()
        .map(|d| {
            let hint = d
                .hint
                .as_ref()
                .map(|h| format!(" | {h}"))
                .unwrap_or_default();
            format!("{}:{} {} {}{hint}", d.pos.line, d.pos.col, d.code, d.msg)
        })
        .collect()
}

fn ok(src: &str) {
    assert_eq!(diags(src), Vec::<String>::new(), "{src}");
}

/// `body` in main fails with exactly this diagnostic (line 1 of the body is line 2).
fn bad(body: &str, want: &str) {
    assert_eq!(diags(&in_main(body)), [want], "{body}");
}

#[test]
fn types_of_part_2c() {
    ok(&in_main("[]int a = []\n[]int b = [1, 2, 3]\nmap[str]int c = {}\n[]?int d = [1, none]\n?[]int e = none\n[](int!str) f = []\n[][]u8 g = [[1, 2], [3, 4]]\nmap[str][]rune h = {}\nprint(\"{a}{b}{c}{d}{e}{f}{g}{h}\")"));
    ok("struct G {\n    []i8 cells = [0, 0, 0, 0]\n}\n\nvoid main() {\n    print(G{})\n}\n");
    ok(&in_main("i8 a = -128\ni16 b = 1\ni32 c = 2\nu8 d = 255\nu16 e = 3\nu32 f = 4\nu64 g = 18446744073709551615\nf64 h = 1\nrune i = 'x'\nprint(\"{a}{b}{c}{d}{e}{f}{g}{h}{i}\")"));
    // a type cannot be written with a second `?` or `!E`
    assert_eq!(diags("[]??int f() {\n    return []\n}\n").len(), 1);
    // `[]int!E` is a list or an error, `[](int!E)` a list of results
    ok("[]int!str f() {\n    return [1]\n}\n\nvoid main() {\n    _ = f()\n}\n");
    assert_eq!(
        diags("void f([0]int a) {\n    print(a)\n}\n"),
        ["1:8 R5 `[0]int` is an array of fixed size, which does not exist | use a list: []int"]
    );
    assert_eq!(
        diags("void f(f32 a) {\n    print(a)\n}\n"),
        ["1:8 S1 `f32` is not available in v0 | use f64"]
    );
    // the removed `[N]T` (R5): one message at its `[`, at every type place
    let sized = |line_col: &str, ty: &str, list: &str| {
        format!("{line_col} R5 `{ty}` is an array of fixed size, which does not exist | use a list: {list}")
    };
    let arr = |line_col: &str, list: &str| sized(line_col, &format!("[2]{}", &list[2..]), list);
    assert_eq!(
        diags("struct Node {\n    [2]Node kids\n}\n"),
        [arr("2:5", "[]Node")]
    );
    assert_eq!(
        diags("void f([2]int a) {\n    print(a)\n}\n"),
        [arr("1:8", "[]int")]
    );
    assert_eq!(
        diags("[3]int f() {\n    return [1, 2, 3]\n}\n"),
        [sized("1:1", "[3]int", "[]int")]
    );
    assert_eq!(
        diags(&in_main("[][3]int g = []")),
        [sized("2:7", "[3]int", "[]int")]
    );
    // `N` is declared nowhere, so it may be the key type of a map
    assert_eq!(
        diags(&in_main("[N]int a = []")),
        [sized("2:5", "[N]int", "[]int, or a map: map[N]int")]
    );
    let d = check_source(&in_main("[3]int row = [0, 0, 0]")).remove(0);
    let f = d.fix.unwrap();
    assert_eq!((f.offset, f.end, f.text.as_str()), (18, 21, "[]"));
    ok("struct Node {\n    []Node kids = []\n    map[str]Node named = {}\n}\n");
}

#[test]
fn redundant_parens_in_types() {
    ok(&in_main("[](?int) a = []\n[]?int b = a\na = b\nmap[str](?int) c = {}\nmap[(str)]([]int) d = {}\n[]([]int) e = [[1], [2], [3]]\nprint(\"{a}{b}{c}{d}{e}\")"));
    // nested optionals stay S1, parenthesized or not
    assert_eq!(diags("void f(?(?int) a) {\n}\n").len(), 1);
}

#[test]
fn literals() {
    ok(&in_main("rune a = 'a'\nrune b = '\\n'\nrune c = '\\''\nrune d = '\\u{1F600}'\nrune e = 'é'\nrune f = '\"'\nprint(\"{a}{b}{c}{d}{e}{f}\")"));
    ok(&in_main("f64 a = 1.5\nf64 b = 1e3\nf64 c = 0.0\nf64 d = 5\nf64 e = 1_000.5e-2\nprint(\"{a}{b}{c}{d}{e}\")"));
    assert_eq!(diags(&in_main("rune a = ''")), ["2:14 L9 `''` holds no character, but a rune is exactly one | write a character between the quotes: 'a'"]);
    assert_eq!(diags(&in_main("rune a = 'ab'")), ["2:14 L9 `'ab'` holds more than one character, but a rune is exactly one | write a string: \"ab\""]);
    assert_eq!(
        diags(&in_main("rune a = 'a")),
        ["2:14 L9 rune literal is not closed | add ' at the end"]
    );
    // a letter with an accent as a second code point is two characters
    assert_eq!(
        diags(&in_main("rune a = 'e\u{301}'"))[0][..4].to_string(),
        "2:14"
    );
    assert_eq!(
        diags(&in_main("rune a = '\\u{D800}'")),
        ["2:15 L6 `\\u{D800}` is not a Unicode character"]
    );
    assert_eq!(
        diags(&in_main("str a = \"\\u{110000}\"")),
        ["2:14 L6 `\\u{110000}` is not a Unicode character"]
    );
    assert_eq!(
        diags(&in_main("print(5.abs())")),
        ["2:11 L8 `5.abs` needs parentheses around the number | write (5).abs()"]
    );
    bad(
        "f64 a = 1e400",
        "2:13 R8 expected f64, found 1e400 | the value does not fit in f64",
    );
    bad(
        "f64 a = 1e-400",
        "2:13 R8 expected f64, found 1e-400 | the value does not fit in f64",
    );
    bad("int a = 2.0", "2:13 R8 expected int, found f64 | int(2.0)");
    bad("rune a = 97", "2:14 R8 expected rune, found int | rune(97)");
    bad(
        "u8 a = 256",
        "2:12 R8 expected u8, found 256 | the value does not fit in u8",
    );
    bad(
        "u8 a = -1",
        "2:12 R8 expected u8, found -1 | the value does not fit in u8",
    );
    bad(
        "i8 a = 128",
        "2:12 R8 expected i8, found 128 | the value does not fit in i8",
    );
    ok(&in_main(
        "i8 a = -128\nu8 b = 100 + 155\nf64 c = 7 / 2\nprint(\"{a}{b}{c}\")",
    ));
    bad(
        "u8 a = 100 + 156",
        "2:12 R8 expected u8, found 256 | the value does not fit in u8",
    );
}

#[test]
fn format_specs_are_methods() {
    ok(&in_main(
        "f64 x = 2.5\nint n = 7\nstr s = \"ab\"\nprint(\"{x.fixed(2)} {n.pad(3, '0')} {s.pad_left(4)} {s.pad_right(4)}\")",
    ));
    let none = "format with methods: x.fixed(2), n.pad(3, '0'), s.pad_left(8); \
                put other values in a str variable first";
    // declaration, value, removed format, the methods that replace it ("": no fix)
    for (decl, x, spec, fix) in [
        ("f64 x = 2.5", "x", ".2f", "x.fixed(2)"),
        ("f64 x = 2.5", "x", "8.2f", "x.fixed(2).pad_left(8)"),
        ("f64 x = 2.5", "x", ">8.2f", "x.fixed(2).pad_left(8)"),
        ("f64 x = 2.5", "x", "<9.1f", "x.fixed(1).pad_right(9)"),
        ("f64 x = 2.5", "x", ".20f", "x.fixed(20)"),
        ("f64 x = 2.5", "x * 2", ".0f", "(x * 2).fixed(0)"),
        ("int n = 7", "n", "02", "n.pad(2, '0')"),
        ("int n = 7", "n", ">05", "n.pad(5, '0')"),
        ("int n = 7", "n", "5", "n.pad(5, ' ')"),
        ("int n = 7", "n", ">5", "n.pad(5, ' ')"),
        ("u8 n = 7", "n", "3", "n.pad(3, ' ')"),
        ("int n = 7", "-n", "3", "(-n).pad(3, ' ')"),
        ("[]int xs = [1]", "xs[0]", "02", "xs[0].pad(2, '0')"),
        ("str s = \"a\"", "s", ">8", "s.pad_left(8)"),
        ("str s = \"a\"", "s", "<10", "s.pad_right(10)"),
        ("str s = \"a\"", "s", "10", "s.pad_right(10)"),
        ("str s = \"a\"", "s.upper()", "3", "s.upper().pad_right(3)"),
        ("f64 x = 2.5", "x", "g", ""),
        ("f64 x = 2.5", "x", "10g", ""),
        ("f64 x = 2.5", "x", "08.2f", ""),
        ("f64 x = 2.5", "x", "8", ""),
        ("f64 x = 2.5", "x", ".21f", ""),
        ("f64 x = 2.5", "x", ">.2f", ""),
        ("f64 x = 2.5", "x", "q", ""),
        ("f64 x = 2.5", "x", "^5", ""),
        ("f64 x = 2.5", "x", ".+2f", ""),
        ("int n = 7", "n", "<5", ""),
        ("int n = 7", "n", "<05", ""),
        ("int n = 7", "n", ".2f", ""),
        ("int n = 7", "n", "0", ""),
        ("int n = 7", "n", "00", ""),
        ("int n = 7", "n", "", ""),
        ("str s = \"a\"", "s", "05", ""),
        ("str s = \"a\"", "s", ">", ""),
        ("bool b = true", "b", "5", ""),
        ("rune r = 'a'", "r", "3", ""),
    ] {
        let body = format!("{decl}\nprint(\"{{{x}:{spec}}}\")");
        let src = in_main(&body);
        let ds = check_source(&src);
        let [d] = &ds[..] else {
            panic!("{body}: {ds:?}")
        };
        let col = 13 + x.chars().count() as u32;
        assert_eq!(
            (d.id, d.pos.line, d.pos.col),
            ("S1.format_spec", 3, col),
            "{body}"
        );
        assert_eq!(
            d.msg,
            format!("`{{{x}:{spec}}}` has a format after the `:`, which does not exist")
        );
        if fix.is_empty() {
            assert_eq!(
                (d.hint.as_deref(), d.fix.is_none()),
                (Some(none), true),
                "{body}"
            );
            continue;
        }
        assert_eq!(d.hint, Some(format!("{{{fix}}}")), "{body}");
        let f = d.fix.as_ref().unwrap();
        let mut out = src.clone();
        out.replace_range(f.offset as usize..f.end as usize, &f.text);
        assert!(out.contains(&format!("print(\"{{{fix}}}\")")), "{out}");
        ok(&out);
    }
    // an empty value before the format is an empty interpolation, at the `{`
    bad(
        "print(\"a{:5}b\")",
        "2:13 S1 the `{}` in this string holds no value | write \\{\\} for literal braces",
    );
    // a `:` in brackets or in a rune literal is no format
    ok(&in_main(
        "rune c = ':'\nprint(\"{c == ':'} {(c == ':')} {[c][0]}\")",
    ));
    // a value with its own error is reported alone
    bad("print(\"{y:.2f}\")", "2:13 R4 unknown name `y`");
}

#[test]
fn format_methods_take_their_types() {
    bad(
        "f64 x = 2.5\nprint(x.fixed(21))",
        "3:19 R14 fixed: 21 digits, at most 20",
    );
    bad(
        "f64 x = 2.5\nprint(x.fixed(-1))",
        "3:19 R14 fixed: -1 digits, at least 0",
    );
    ok(&in_main("f64 x = 2.5\nint d = 21\nprint(x.fixed(d))"));
    for (body, want) in [
        (
            "int n = 7\nprint(n.fixed(2))",
            "3:11 R4 `int` has no method `fixed`",
        ),
        (
            "str s = \"a\"\nprint(s.pad(3, ' '))",
            "3:11 R4 `str` has no method `pad`",
        ),
        (
            "f64 x = 2.5\nprint(x.pad(3, ' '))",
            "3:11 R4 `f64` has no method `pad`",
        ),
        (
            "int n = 7\nprint(n.pad_left(3))",
            "3:11 R4 `int` has no method `pad_left`",
        ),
        (
            "int n = 7\nprint(n.pad(3, \"0\"))",
            "3:20 R8 expected rune, found str",
        ),
        (
            "int n = 7\nprint(n.pad(3))",
            "3:11 R8 `pad` takes 2 arguments, found 1",
        ),
        (
            "f64 x = 2.5\nprint(x.fixed(2.0))",
            "3:19 R8 expected int, found f64 | int(2.0)",
        ),
    ] {
        assert_eq!(diags(&in_main(body)), [want], "{body}");
    }
}

#[test]
fn numbers_per_width() {
    bad(
        "int a = 1\ni32 b = 2\nprint(a + b)",
        "4:13 R8 cannot apply `+` to int and i32 | a + int(b)",
    );
    bad(
        "u8 a = 1\nu16 b = 2\nprint(a < b)",
        "4:13 R8 cannot apply `<` to u8 and u16 | a < u8(b)",
    );
    bad(
        "int n = 3\nf64 x = n",
        "3:13 R8 expected f64, found int | f64(n)",
    );
    bad(
        "u8 a = 1\nint n = a",
        "3:13 R8 expected int, found u8 | int(a)",
    );
    bad(
        "u8 a = 1\nprint(-a)",
        "3:11 R8 cannot apply `-` to u8 | use (0).wrap_sub(a) for wrapping, or a signed type",
    );
    bad(
        "u8 a = 1\ni8 b = 1\nprint(a.wrap_add(b))",
        "4:13 R8 cannot apply `wrap_add` to u8 and i8 | a.wrap_add(u8(b))",
    );
    bad(
        "u8 a = 1\nprint(a.wrap_mul(2, 3))",
        "3:11 R8 `wrap_mul` takes 1 argument, found 2",
    );
    bad(
        "f64 a = 1.5\nprint(a & a)",
        "3:13 R8 cannot apply `&` to f64 and f64 | use ints for bit operations",
    );
    bad(
        "f64 a = 1.5\nprint(~a)",
        "3:11 R8 cannot apply `~` to f64 | use ints for bit operations",
    );
    bad(
        "print(true < false)",
        "2:16 R8 cannot apply `<` to bool and bool",
    );
    bad(
        "rune r = 'a'\nprint(r + 1)",
        "3:13 R8 cannot apply `+` to rune and int | rune(int(r) + 1)",
    );
    bad(
        "str s = \"a\"\nrune r = 'a'\nprint(s + r)",
        "4:13 R8 cannot apply `+` to str and rune | build text with interpolation: \"{s}{r}\"",
    );
    ok(&in_main("u8 a = 200\nu8 b = a.wrap_add(100)\nu8 c = a + 5\nf64 x = 1.5\nf64 y = x % 2 + -x\ni8 d = -128\nprint(\"{b}{c}{y}{d}\")\nprint(a >> 1)\nprint(~a)\nprint('a' < 'b')"));
    // constants: a certain abort is R14, the exact result must fit
    bad("print(1 / 0)", "2:13 R14 `1 / 0` is a division by zero");
    ok(&in_main("u8 a = 1\nprint(a / 0)")); // aborts at run time
    ok(&in_main("u8 a = 255\nprint(a + 1)")); // aborts at run time
    bad("print(1 << 64)", "2:13 R14 shift by 64 out of range 0..63");
    ok(&in_main("u8 a = 1\nprint(a << 8)")); // not constant: aborts at run time
    ok(&in_main(
        "print(1.0 / 0.0)\nprint(0.1 + 0.2)\nprint(1e300 * 1e300)",
    ));
    bad(
        "print(1 + 2.5 + 1 << 2)",
        "2:23 R8 cannot apply `<<` to f64 and f64 | use ints for bit operations",
    );
}

#[test]
fn conversions() {
    ok(&in_main("int n = 300\nprint(n.to_u8())\nprint(f64(n) / 8)\nprint(i8(-128))\nrune r = 'A'\nprint(rune(int(r) + 1))\nprint(str(r))\nprint(int('é'))\nprint(u8(n))\nprint(int(2.0))\nprint(f64(1))"));
    bad("print(int(2.5))", "2:11 R14 2.5 is not an exact int | round explicitly first with round(), trunc(), floor() or ceil()");
    bad("print(int(1.0 / 0.0))", "2:11 R14 inf is not an exact int | round explicitly first with round(), trunc(), floor() or ceil()");
    bad("print(int(1e30))", "2:11 R14 1e30 does not fit in int | round explicitly first with round(), trunc(), floor() or ceil()");
    bad("print(u8(300))", "2:11 R14 300 does not fit in u8");
    bad(
        "print(u8('\\u{1F600}'))",
        "2:11 R14 128512 does not fit in u8",
    );
    bad("print(rune(55296))", "2:11 R14 55296 is not a valid rune");
    bad(
        "print(f64(9007199254740993))",
        "2:11 R14 9007199254740993 is not an exact f64",
    );
    bad(
        "int n = int(\"12\")",
        "2:13 R31 cannot convert str to int | use \"12\".parse_int()",
    );
    bad(
        "str s = \"1.5\"\nprint(f64(s))",
        "3:11 R31 cannot convert str to f64 | use s.parse_f64()",
    );
    bad(
        "int n = 1\nprint(str(n))",
        "3:11 R31 cannot convert int to str | build text with interpolation: \"{n}\"",
    );
    bad(
        "int n = 1\nprint(bool(n))",
        "3:11 R31 cannot convert int to bool | compare explicitly: n != 0",
    );
    bad(
        "bool b = true\nprint(int(b))",
        "3:11 R31 cannot convert bool to int | use if b { 1 } else { 0 }",
    );
    assert_eq!(
        diags("struct P {\n    int x\n}\n\nvoid main() {\n    print(P(1))\n}\n"),
        ["6:11 R31 cannot convert int to P"]
    );
    bad(
        "print(int(1, 2))",
        "2:11 R8 `int` takes 1 argument, found 2",
    );
}

#[test]
fn an_index_on_a_str_is_a_rune() {
    ok(&in_main(
        "str s = \"ab\"\nrune c = s[1]\nint i = 0\nprint(int(s[i]) + int(c))",
    ));
    bad(
        "str s = \"ab\"\nu8 i = 0\nprint(s[i])",
        "4:13 R8 expected int, found u8 | int(i)",
    );
    bad(
        "str s = \"ab\"\nstr c = s[0]",
        "3:13 R8 expected str, found rune | str(s[0])",
    );
    for (cmp, hint) in [
        ("s[0] == \"a\"", "str(s[0]) == \"a\""),
        ("\"a\" != s[0]", "\"a\" != str(s[0])"),
    ] {
        let found = diags(&in_main(&format!("str s = \"ab\"\nprint({cmp})")));
        assert!(found[0].ends_with(hint), "{found:?}");
    }
    ok(&in_main(
        "str s = \"ab\"\nstr c = str(s[0])\nprint(str(s[0]) == c && \"a\" != str(s[0]))",
    ));
}

#[test]
fn a_character_method_on_a_str_names_the_index() {
    for m in ["rune", "char_at", "at", "charAt", "char", "get"] {
        let want = format!(
            "3:11 R4 `str` has no method `{m}` | s[1], the character that starts at byte 1"
        );
        bad(&format!("str s = \"ab\"\nprint(s.{m}(1))"), &want);
    }
    bad(
        "str s = \"ab\"\nprint(s.slice(0, 1).rune())",
        "3:11 R4 `str` has no method `rune` | s.slice(0, 1)[0]",
    );
    ok(&in_main(
        "str s = \"ab\"\nprint(s[1])\nprint(s.slice(0, 1)[0])",
    ));
}

#[test]
fn a_character_of_a_str_is_no_place() {
    let hint = "change []rune cs = s.runes() and build a new str from cs";
    for line in ["s[0] = 'x'", "s[0] += 'x'"] {
        let want = format!("3:5 R8 `s` is a str, and a str cannot be changed in place | {hint}");
        bad(&format!("str s = \"ab\"\n{line}"), &want);
    }
    for f in ["set", "any"] {
        let src = format!("void set(mut rune r) {{\n    r = 'x'\n}}\n\nvoid any[T](mut T v, T w) {{\n    v = w\n}}\n\nvoid main() {{\n    str s = \"ab\"\n    {f}(mut s[0]{})\n    print(s)\n}}\n", if f == "any" { ", 'x'" } else { "" });
        assert_eq!(
            diags(&src),
            [format!(
                "11:13 R8 `s` is a str, and a str cannot be changed in place | {hint}"
            )]
        );
    }
}

#[test]
fn the_name_in_the_write_hint_is_not_used_by_the_source() {
    for (taken, free) in [("int cs = 1", "cs2"), ("int cs = 1\nint cs2 = 2", "cs3")] {
        let body = format!("str s = \"x\"\n{taken}\ns[0] = 'y'");
        let line = body.lines().count() + 1;
        let want = format!("{line}:5 R8 `s` is a str, and a str cannot be changed in place | change []rune {free} = s.runes() and build a new str from {free}");
        bad(&body, &want);
    }
}

#[test]
fn at_and_get_on_a_list_name_the_index() {
    for m in ["at", "get"] {
        let want = format!("3:11 R4 `[]int` has no method `{m}` | xs[0]");
        bad(&format!("[]int xs = [1]\nprint(xs.{m}(0))"), &want);
    }
}

#[test]
fn neighbours_of_the_character_access_keep_their_message() {
    bad(
        "str s = \"x\"\nprint(s.runs())",
        "3:11 R4 `str` has no method `runs` | did you mean runes?",
    );
    bad(
        "str s = \"x\"\nprint(s.rune_count())",
        "3:11 R4 `str` has no method `rune_count`",
    );
    bad(
        "str s = \"x\"\nprint(s.runes(1))",
        "3:11 R8 `runes` takes 0 arguments, found 1",
    );
    bad(
        "map[str]int m = {}\nprint(m.get(\"a\"))",
        "3:11 R4 `map[str]int` has no method `get`",
    );
    bad("?str s = \"x\"\nprint(s[0])", "3:11 R8 cannot index ?str");
}

#[test]
fn index_and_places() {
    ok(&in_main("[]int xs = [1, 2, 3]\nxs[0] = 5\nxs[1] += 2\n[][]int g = [[1, 2], [3, 4]]\ng[1][0] = 7\nprint(\"{xs[2]}{g}\")"));
    ok(&in_main(
        "[]int a = [1, 2, 3]\nint i = 5\nprint(a[3])\nprint(a[i])",
    )); // aborts at run time
    bad(
        "[]int a = [1]\nu8 i = 0\nprint(a[i])",
        "4:13 R8 expected int, found u8 | int(i)",
    );
    bad("int n = 1\nprint(n[0])", "3:11 R8 cannot index int");
    bad(
        "map[str]int m = {}\nprint(m[1])",
        "3:13 R8 expected str, found int",
    );
    // the element of a map is no place
    bad(
        "map[str]int m = {}\nm[\"a\"] += 1",
        "3:12 R8 cannot apply `+=` to ?int and int | m.add(\"a\", 1)",
    );
    let s = "struct P {\n    int x\n}\n\nvoid main() {\n    map[str]P m = {\"a\": P{x: 1}}\n    m[\"a\"].x = 2\n    print(m)\n}\n";
    assert_eq!(diags(s), ["7:5 R30 `m[\"a\"].x` changes an entry inside its map, which is not possible | read it, change the copy, and store it: m[\"a\"] = …"]);
    bad("map[str][]int m = {}\nm[\"a\"].push(1)", "3:5 R30 `m[\"a\"]` changes an entry inside its map, which is not possible | read it, change the copy, and store it: m[\"a\"] = …");
    ok(&in_main(
        "map[str][]int m = {}\nm[\"a\"] = [1]\nprint(m[\"a\"] ?? [])",
    ));
}

#[test]
fn element_places_and_overlap() {
    let swap = "void swap(mut int a, mut int b) {\n    int t = a\n    a = b\n    b = t\n}\n\n";
    ok(&format!("{swap}void main() {{\n    []int xs = [1, 2]\n    int i = 0\n    swap(mut xs[0], mut xs[1])\n    swap(mut xs[i], mut xs[1])\n    print(xs)\n}}\n"));
    assert_eq!(
        diags(&format!("{swap}void main() {{\n    []int xs = [1, 2]\n    swap(mut xs[0], mut xs[0])\n    print(xs)\n}}\n")),
        ["9:21 R6 `xs` goes into this call changeable twice | to swap two elements use xs.swap(i, j)"]
    );
    assert_eq!(
        diags(&format!("{swap}void main() {{\n    [][]int xs = [[1], [2]]\n    swap(mut xs[0][0], mut xs[0][0])\n    print(xs)\n}}\n")).len(),
        1
    );
    // a change to an element is a change to the list (R6): it must be read afterwards
    bad(
        "[]int xs = [1, 2]\nxs[0] = 1",
        "3:5 R6 `xs` is changed but never read afterwards | use the value, or remove the change",
    );
    bad(
        "[]int xs = [1, 2]\nxs.push(3)",
        "3:5 R6 `xs` is changed but never read afterwards | use the value, or remove the change",
    );
    assert_eq!(
        diags("void f([]int xs) {\n    xs.push(1)\n    print(xs)\n}\n\nvoid g([]int xs) {\n    xs[0] = 1\n}\n"),
        ["7:5 R6 the change to `xs` is lost: `xs` is a copy | take it as mut: void g(mut []int xs)"]
    );
    ok("void g(mut []int xs) {\n    xs[0] = 1\n}\n");
}

#[test]
fn list_and_map_literals() {
    ok(&in_main(
        "[]u8 b = [1, 2]\nu8 x = 7\nprint(\"{b}{[x, 1]}{[1, x]}{[1, 2]}\")",
    ));
    // the type of a literal without place does not depend on the order
    ok(&in_main("print([1, 2.5])\nprint([2.5, 1])"));
    bad(
        "int x = 1\nprint([x, 2.5])",
        "3:15 R8 expected int, found f64 | int(2.5)",
    );
    bad(
        "int x = 1\nprint([2.5, x])",
        "3:12 R8 expected int, found f64 | int(2.5)",
    );
    bad("print([1, \"a\"])", "2:12 R8 expected str, found int");
    bad("print([])", "2:11 R8 `[]` has no type here: nothing says what the list holds | give it a variable with a type first, for example []int xs = []");
    bad("print({})", "2:11 R8 `{}` has no type here: nothing says what the map holds | give it a variable with a type first, for example map[str]int m = {}");
    bad("[]int a = [1, \"x\"]", "2:19 R8 expected int, found str");
    bad(
        "map[str]int m = {\"a\": 1, \"b\": \"c\"}",
        "2:35 R8 expected int, found str",
    );
    bad(
        "map[str]int m = {\"a\": 1, \"b\": 2, \"a\": 3}",
        "2:38 R30 duplicate key \"a\" | first used at main.dif:2:22",
    );
    ok(&in_main("map[str]int m = {\"a\": 1, \"b\": 2}\nmap[int]str n = {1: \"a\", 2: \"b\"}\nprint(\"{m}{n}\")"));
    ok(&in_main("map[str]int m = {\n    \"a\": 1,\n    \"b\": 2,\n}\n[]int xs = [\n    1,\n    2,\n]\nprint(\"{m}{xs}\")"));
    ok(&in_main(
        "print(repeat(0, 3))\n[]u8 b = repeat(0, 2)\nprint(b)",
    ));
    ok("struct S {\n    []int a = []\n    map[str]int m = {}\n}\n");
}

#[test]
fn builtin_methods() {
    ok(include_str!("check/part2c.dif"));
    assert_eq!(
        diags(&in_main("[]int xs = [1]\nxs.pushh(2)")),
        ["3:5 R4 `[]int` has no method `pushh` | did you mean push?"]
    );
    assert_eq!(
        diags(&in_main("str s = \"a\"\nprint(s.trimm())")),
        ["3:11 R4 `str` has no method `trimm` | did you mean trim?"]
    );
    assert_eq!(
        diags(&in_main("map[str]int m = {}\nprint(m.hass(\"a\"))")),
        ["3:11 R4 `map[str]int` has no method `hass` | did you mean has?"]
    );
    assert_eq!(
        diags(&in_main("f64 x = 1.5\nprint(x.rond())")),
        ["3:11 R4 `f64` has no method `rond` | did you mean round?"]
    );
    assert_eq!(
        diags(&in_main("u8 x = 1\nprint(x.wrap_ad(2))")),
        ["3:11 R4 `u8` has no method `wrap_ad` | did you mean wrap_add?"]
    );
    assert_eq!(
        diags(&in_main("u8 x = 1\nprint(x.abs())")),
        ["3:11 R4 `u8` has no method `abs`"]
    );
    assert_eq!(
        diags(&in_main("[]int a = [1]\nprint(a.join(\",\"))")),
        ["3:11 R4 `[]int` has no method `join`"]
    );
    bad(
        "[]int xs = [1]\nxs.push(\"s\")",
        "3:13 R8 expected int, found str",
    );
    bad(
        "[]int xs = [1]\nxs.push(1, 2)",
        "3:5 R8 `push` takes 1 argument, found 2",
    );
    bad(
        "[]int xs = [1]\nprint(xs.slice(0, 1, 1))",
        "3:11 R8 `slice` takes 1 or 2 arguments, found 3",
    );
    // sort needs an ordered element type, at the name of the method
    let s = "struct P {\n    int x\n}\n\nvoid main() {\n    []P ps = [P{x: 2}, P{x: 1}]\n    ps.sort()\n    print(ps)\n}\n";
    assert_eq!(diags(s), ["7:8 R28 `sort` needs an ordered element type, found P | only numbers, rune and str can be sorted"]);
    // methods that change self need a place (R7) that is not a const (R4)
    assert_eq!(diags("[]int make() {\n    return [1, 2]\n}\n\nvoid main() {\n    make().push(3)\n}\n"), ["6:5 R7 `[]int.push` changes self and needs a variable | store the value in a variable first"]);
    bad(
        "const []int xs = [1]\nxs.push(2)",
        "3:5 R4 cannot change const `xs` | `[]int.push` changes self",
    );
    bad("[]int xs = [1]\nxs.pop()", "3:5 R13 result of `xs.pop()` is never used | use it with try, ?? or switch, or discard it explicitly with `_ = xs.pop()`");
    ok(&in_main(
        "[]int xs = [1]\nint n = xs.remove(0)\nprint(n)\nxs.push(n)\nprint(xs)",
    ));
    bad("[]int xs = [1]\nprint(xs)\nxs.len()", "4:5 R13 result of `xs.len()` is never used | use it, or discard it explicitly with `_ = xs.len()`");
}

#[test]
fn std_modules() {
    ok(include_str!("check/part2c.dif"));
    assert_eq!(
        diags("void main() {\n    print(1)\n}\n\nuse std.io\n"),
        ["5:1 R16 `use std.io` comes after another declaration, but every `use` belongs above them | move it to the top of the file"]
    );
    assert_eq!(
        diags("use std.io\nuse std.io\n\nvoid main() {\n    print(1)\n}\n"),
        ["2:1 R16 `std.io` is already used | remove this line"]
    );
    assert_eq!(
        diags("use std.net\n"),
        ["1:9 R16 unknown standard module `net` | available: c, cli, csv, fs, io, json, math, os, process, random, time"]
    );
    assert_eq!(
        diags("void main() {\n    for str line in io.lines() {\n        print(line)\n    }\n}\n"),
        ["2:21 R16 `io` is not imported | add use std.io at the top of the file"]
    );
    assert_eq!(
        diags("void main() {\n    print(os.args().len())\n}\n"),
        ["2:11 R16 `os` is not imported | add use std.os at the top of the file"]
    );
    assert_eq!(
        diags("use std.io\n\nvoid main() {\n    int io = 1\n    print(io)\n}\n"),
        ["4:9 R4 `io` is a predefined name | choose another name"]
    );
    assert_eq!(
        diags("void main() {\n    int io = 1\n    print(io)\n}\n"),
        Vec::<String>::new()
    );
    assert_eq!(
        diags("use std.io\n\nvoid main() {\n    print(io.nothing())\n}\n"),
        ["4:11 R4 `io` has no function `nothing`"]
    );
    assert_eq!(
        diags("use std.io\n\nvoid main() {\n    print(io.read_fil(\"a\"))\n}\n"),
        ["4:11 R4 `io` has no function `read_fil` | did you mean read_file?"]
    );
    for (module, wrong, right) in [
        ("io", "copy_fil", "copy_file"),
        ("os", "cachedir", "cache_dir"),
    ] {
        assert_eq!(
            diags(&format!(
                "use std.{module}\n\nvoid main() {{\n    print({module}.{wrong}(\"a\"))\n}}\n"
            )),
            [format!(
                "4:11 R4 `{module}` has no function `{wrong}` | did you mean {right}?"
            )]
        );
    }
    // `os` returns `io.IoErr` too: only a file that writes the name needs `use std.io`
    assert_eq!(
        diags("use std.os\n\nvoid main() {\n    str t = os.cache_dir(\"a\")\n    print(t)\n}\n"),
        ["4:13 R8 expected str, found str!io.IoErr | a value may be missing: os.cache_dir(\"a\") ?? …, or switch"]
    );
    assert_eq!(
        diags("use std.os\n\nvoid!io.IoErr main() {\n    print(try os.cache_dir(\"a\"))\n}\n"),
        ["3:1 R16 `io` is not imported | add use std.io at the top of the file"]
    );
    for call in ["io.copy_file(\"a\", \"b\")", "os.cache_dir(\"a\")"] {
        assert_eq!(
            diags(&format!("use std.io\nuse std.os\n\nvoid main() {{\n    {call}\n    _ = os.args()\n}}\n")),
            [format!("5:5 R13 result of `{call}` is never used | use it with try, ?? or switch, or discard it explicitly with `_ = {call}`")]
        );
    }
    let default = |call: &str| {
        let src = "use std.io\nuse std.os\n\nstruct S {\n    bool b = (CALL) == (CALL)\n}\n\nvoid main() {\n    print(S{})\n    io.eprint(1)\n    _ = os.args()\n}\n";
        diags(&src.replace("CALL", call)).len()
    };
    assert_eq!(default("io.read_file(\"a\")"), 0);
    assert_eq!(default("os.cache_dir(\"a\")"), 2);
    assert_eq!(default("io.copy_file(\"a\", \"b\")"), 2);
    // reading is a stream: `io.lines()` only as the source of a loop, results need `try`
    assert_eq!(diags("use std.io\n\nvoid main() {\n    print(io.lines())\n}\n"), ["4:11 R11 `io.lines()` is used outside the head of a for loop, the only place where it works | for str line in try io.lines() { … }"]);
    assert_eq!(
        diags("use std.io\n\nvoid!io.IoErr main() {\n    for str line in io.lines() {\n        print(line)\n    }\n}\n"),
        ["4:13 R8 expected str, found str!io.IoErr | for str line in try io.lines()"]
    );
    assert_eq!(
        diags("use std.io\n\nvoid main() {\n    for str line in try io.lines() {\n        print(line)\n    }\n}\n"),
        ["4:21 R12 `try` hands a failure to the caller, but this function returns nothing | change the return type to void!io.IoErr, or use ?? or switch"]
    );
    assert_eq!(
        diags("use std.io\n\nvoid main() {\n    io.write_file(\"a\", \"b\")\n}\n").len(),
        1
    );
}

#[test]
fn loops_over_collections() {
    ok(&in_main("[]int xs = [1, 2]\nfor int x in xs {\n    print(x)\n}\nfor int i, int x in xs {\n    print(i + x)\n}\nmap[str]int m = {\"a\": 1}\nfor str k, int v in m {\n    print(\"{k}{v}\")\n}\n[]str a = [\"a\", \"b\"]\nfor str s in a {\n    print(s)\n}"));
    bad(
        "int n = 3\nfor int x in n {\n    print(x)\n}",
        "3:18 R11 cannot loop over int | for int i in range(n)",
    );
    bad(
        "for rune r in \"abc\" {\n    print(r)\n}",
        "2:19 R11 cannot loop over str | for rune r in s.runes()",
    );
    bad(
        "for int x in true {\n    print(x)\n}",
        "2:18 R11 cannot loop over bool",
    );
    bad(
        "[]int xs = [1]\nfor str s in xs {\n    print(s)\n}",
        "3:13 R8 expected str, found int",
    );
    bad(
        "[]int xs = [1]\nfor int i, str x in xs {\n    print(i)\n}",
        "3:20 R8 expected str, found int",
    );
    bad(
        "map[str]int counts = {}\nfor str k in counts {\n    print(k)\n}",
        "3:18 R11 `counts` is a map, but this loop has only one variable for key and value | for str k, int v in counts",
    );
    bad(
        "map[str]int m = {}\nfor int i, int v in m {\n    print(i + v)\n}",
        "3:13 R8 expected int, found str",
    );
    // the loop works on a snapshot: pushing into the source is fine
    ok(&in_main(
        "[]int xs = [1]\nfor int x in xs {\n    xs.push(x)\n}\nprint(xs)",
    ));
}

#[test]
fn loops_over_results() {
    let head = "enum E { Bad }\n\n";
    ok(&format!("{head}int!E total([](int!E) rs) {{\n    int sum = 0\n    for int n in try rs {{\n        sum += n\n    }}\n    return sum\n}}\n"));
    ok(&format!("{head}enum F {{ Wrapped }}\n\nint!F total([](int!E) rs) {{\n    int sum = 0\n    for int n in try rs or F.Wrapped {{\n        sum += n\n    }}\n    return sum\n}}\n"));
    ok(&format!(
        "{head}void f([](int!E) rs) {{\n    for int!E r in rs {{\n        print(r)\n    }}\n}}\n"
    ));
    assert_eq!(
        diags(&format!("{head}void main() {{\n    [](int!E) rs = []\n    for int n in rs {{\n        print(n)\n    }}\n}}\n")),
        ["5:13 R8 expected int, found int!E | for int!E n in rs, and in its body n ?? … or switch n"]
    );
    assert_eq!(
        diags(&format!("{head}void main() {{\n    [](int!E) rs = []\n    for int n in try rs {{\n        print(n)\n    }}\n}}\n")),
        ["5:18 R12 `try` hands a failure to the caller, but this function returns nothing | change the return type to void!E, or use ?? or switch"]
    );
    assert_eq!(
        diags(&format!(
            "{head}void f([]int xs) {{\n    for int n in try xs {{\n        print(n)\n    }}\n}}\n"
        )),
        ["4:18 R12 `try` needs a result of type T!E or ?T, found []int | remove try"]
    );
    assert_eq!(
        diags(&format!(
            "{head}void f(map[str](int!E) m) {{\n    for str k, int v in m {{\n        print(k)\n        print(v)\n    }}\n}}\n"
        )),
        ["4:20 R8 expected int, found int!E"]
    );
}

/// Sources that hold their list or map in a result or an optional.
const HOLDERS: &str = "enum E { Bad }
enum Other { Far(E cause) }
[]str!E names() { return [\"a\"] }
?[]str maybe() { return none }
map[str]int!E ages() { return {\"a\": 1} }
?map[str]int maybe_ages() { return none }
[](int!E)!E layers() { return [1] }
?[](int!E) maybe_layers() { return none }
?[]str!E both() { return none }
int!E one() { return 1 }
str!E text() { return \"a\" }
";

/// The diagnostics of the loop `head` in a function that returns `ret`, without `line:col`.
fn in_loop(ret: &str, head: &str) -> Vec<String> {
    let end = if ret == "void" { "" } else { "\treturn 1\n" };
    let src = format!("{HOLDERS}{ret} f() {{\n\t{head} {{ print(1) }}\n{end}}}\n");
    let place = |d: String| d.split_once(' ').unwrap().1.to_string();
    diags(&src).into_iter().map(place).collect()
}

#[test]
fn a_loop_over_a_result_with_a_list_or_map_needs_try() {
    #[rustfmt::skip]
    let cases = [
        ("int!E", "for str s in names()", "[]str!E", "for str s in try names()"),
        ("int!E", "for int i, str s in names()", "[]str!E", "for int i, str s in try names()"),
        ("int!E", "for int s in names()", "[]str!E", "for str s in try names()"),
        ("int!E", "for str k, int n in ages()", "map[str]int!E", "for str k, int n in try ages()"),
        ("int!E", "for str k in ages()", "map[str]int!E", "for str k, int v in try ages()"),
        ("int!E", "for int!E x in layers()", "[](int!E)!E", "for int!E x in try layers()"),
        ("?int", "for str s in maybe()", "?[]str", "for str s in try maybe()"),
        ("?int", "for str k, int n in maybe_ages()", "?map[str]int", "for str k, int n in try maybe_ages()"),
        ("int!Other", "for str s in names()", "[]str!E", "for str s in try names() or …"),
        ("int!E", "for str s in maybe()", "?[]str", "for str s in try maybe() or …"),
        ("int!E", "for str s in try both()", "?[]str", "for str s in try (try both()) or …"),
        // `try` is no way out of these functions
        ("void", "for str s in names()", "[]str!E", "for str s in names() ?? []"),
        ("?int", "for str s in names()", "[]str!E", "for str s in names() ?? []"),
        ("void", "for str k, int n in ages()", "map[str]int!E", "for str k, int n in (ages() ?? {})"),
    ];
    for (ret, head, found, hint) in cases {
        let want = format!("R11 cannot loop over {found} | {hint}");
        assert_eq!(in_loop(ret, head), [want], "{ret}: {head}");
        let alt = if ret == "int!E" { "Bad" } else { "Far" };
        let hint = hint.replace('…', alt);
        assert_eq!(in_loop(ret, &hint), [""; 0], "{ret}: {hint}");
    }
}

#[test]
fn messages_behind_try_name_the_unpacked_type() {
    #[rustfmt::skip]
    let cases = [
        ("int!E", "for int s in try names()", "R8 expected int, found str"),
        ("int!E", "for str i, str s in try names()", "R8 expected str, found int"),
        ("int!E", "for str k, str n in try ages()", "R8 expected str, found int"),
        ("int!E", "for str k in try ages()", "R11 `try ages()` is a map, but this loop has only one variable for key and value | for str k, int v in try ages()"),
        ("int!E", "for int x in try layers()", "R8 expected int, found int!E | for int x in try (try layers())"),
        ("int!E", "for int i, int x in try layers()", "R8 expected int, found int!E | for int i, int x in try (try layers())"),
        ("int!Other", "for int x in try layers() or Far", "R8 expected int, found int!E | for int x in try (try layers() or Far) or …"),
        ("?int", "for int x in try maybe_layers()", "R8 expected int, found int!E | for int!E x in try maybe_layers(), and in its body x ?? … or switch x"),
        ("int!E", "for str v in try ages()", "R11 `try ages()` is a map, but this loop has only one variable for key and value | for str v, int value in try ages()"),
        ("int!E", "for int x in try one()", "R11 cannot loop over int | for int i in range(n)"),
        ("int!E", "for rune r in try text()", "R11 cannot loop over str | for rune r in s.runes()"),
        ("int!E", "for str s in try maybe()", "R12 `try` gives none, but the function returns int!E | translate it with try maybe() or E.Bad"),
        ("void", "for str s in try names()", "R12 `try` hands a failure to the caller, but this function returns nothing | change the return type to void!E, or use ?? or switch"),
        ("int!E", "for int x in try range(3)", "R12 `try` needs a result of type T!E or ?T, found []int | remove try"),
        ("int!E", "for str k, int n in try ({\"a\": 1})", "R12 `try` needs a result of type T!E or ?T, found map[str]int | remove try"),
    ];
    for (ret, head, want) in cases {
        assert_eq!(in_loop(ret, head), [want], "{ret}: {head}");
    }
    assert_eq!(in_loop("int!E", "for int x in try (try layers())"), [""; 0]);
    // `try` has unpacked each element already, so no loop head takes the second layer out
    let element = "enum E { Bad }\n\nint!E f([](?int!E) xs) {\n\tfor int x in try xs { print(x) }\n\treturn 1\n}\n";
    assert_eq!(diags(element), ["4:10 R8 expected int, found ?int"]);
    let twice = "for int x in try (try layers() or Far) or Far";
    assert_eq!(in_loop("int!Other", twice), [""; 0]);
}

#[test]
fn switch_over_widths_and_runes() {
    ok(&in_main("u8 b = 3\nswitch b {\ncase 1, 2:\n    print(1)\ndefault:\n    print(0)\n}\nrune r = 'x'\nswitch r {\ncase 'a':\n    print(1)\ndefault:\n    print(0)\n}"));
    bad(
        "u8 b = 3\nswitch b {\ncase 300:\n    print(1)\ndefault:\n    print(0)\n}",
        "4:10 R8 case 300 does not fit in u8",
    );
    bad(
        "rune r = 'x'\nswitch r {\ncase 'a':\n    print(1)\n}",
        "3:5 R10 switch over rune needs default | default:",
    );
    bad(
        "rune r = 'x'\nswitch r {\ncase 'a', 'a':\n    print(1)\ndefault:\n    print(0)\n}",
        "4:15 R10 case 'a' is already handled at main.dif:4:10",
    );
    bad(
        "f64 x = 1.5\nswitch x {\ndefault:\n    print(1)\n}",
        "3:12 R10 cannot switch over f64",
    );
}

#[test]
fn results_of_optional_type() {
    // in a `?T!E` function `return none` and `return n` are both fine (R12)
    ok("enum E { Bad }\n\n?int!E f(int n) {\n    if n == 0 {\n        return none\n    }\n    if n == 1 {\n        return err(E.Bad)\n    }\n    if n == 2 {\n        return some(5)\n    }\n    return n\n}\n\nvoid main() {\n    print(f(1))\n}\n");
    ok("enum E { Bad }\n\n?int!E f() {\n    ?int x = none\n    return x\n}\n");
    assert_eq!(
        diags("enum E { Bad }\n\n?int!E f() {\n    return \"x\"\n}\n"),
        ["4:12 R8 expected ?int!E, found str"]
    );
}

#[test]
fn part_2c_programs_compile_to_c() {
    let c = dif::compile(
        "main.dif",
        b"void main() {\n    []int xs = [1]\n    print(xs)\n}\n",
    )
    .unwrap();
    assert!(c.contains("int main(") && !c.contains("#error"), "{c}");
}

#[test]
fn f64_text_form() {
    // the checker prints constants like the runtime does (R29)
    for (src, want) in [
        ("int(1e30)", "1e30 does not fit in int"),
        ("int(0.5)", "0.5 is not an exact int"),
        (
            "int(100000000000000000000.5)",
            "100000000000000000000 does not fit in int",
        ),
        ("int(1.5e-7)", "1.5e-7 is not an exact int"),
        ("int(0.000001)", "0.000001 is not an exact int"),
        ("int(0.1 + 0.2)", "0.30000000000000004 is not an exact int"),
        ("u8(-0.5 * 4 - 1)", "-3 does not fit in u8"),
    ] {
        let d = diags(&in_main(&format!("print({src})")));
        assert!(d.len() == 1 && d[0].contains(want), "{src}: {d:?}");
    }
}

#[test]
fn pop_and_remove_are_changes_like_any_other() {
    bad("[]int xs = [1]\nprint(xs.pop())", "3:11 R6 `xs` is changed but never read afterwards | use xs.last() if the list is not needed afterwards");
    bad("[]int xs = [1]\nprint(xs.remove(0))", "3:11 R6 `xs` is changed but never read afterwards | use xs[0] if the list is not needed afterwards");
    ok(&in_main("[]int xs = [1]\nprint(xs.pop())\nprint(xs)"));
}

#[test]
fn negative_array_length_is_the_removed_array() {
    bad(
        "[-1]int a = [1]",
        "2:5 R5 `[-1]int` is an array of fixed size, which does not exist | use a list: []int",
    );
}

#[test]
fn file_cut_off_gives_one_message() {
    for (src, want) in [
        (
            "void main() {\n    [][][][",
            "2:8 S1 expected an expression, found `]`",
        ),
        (
            "void main() {\n    map[str",
            "2:8 S1 `[` is never closed | add `]`",
        ),
        (
            "void main() {\n  if true {\n    [3",
            "3:5 S1 `[` is never closed | add `]`",
        ),
    ] {
        assert_eq!(diags(src), [want], "{src}");
    }
}

#[test]
fn nested_optional_in_parens_is_s1() {
    let hint = "a type has at most one ? and one !E";
    let of = |ty: &str, pos: &str| {
        vec![format!(
            "{pos} S1 `{ty}` has a `?` or `!E` too many | {hint}"
        )]
    };
    let want = |pos: &str| of("?(?int)", pos);
    assert_eq!(diags(&in_main("?(?int) c = none")), want("2:5"));
    assert_eq!(diags(&in_main("??int c = none")), of("??int", "2:5"));
    assert_eq!(diags(&in_main("[]?(?int) c = []")), of("[]?(?int)", "2:5"));
    assert_eq!(diags("void f(?(?int) a) {\n}\n"), want("1:8"));
    assert_eq!(diags("struct S {\n    ?(?int) a\n}\n"), want("2:5"));
}

#[test]
fn small_std_extensions_check() {
    ok(&in_main("[]int xs = [1, 2]\nxs.swap(0, 1)\n[]str a = [\"a\", \"b\"]\na.swap(0, 1)\nmap[str]f64 m = {}\nm.add(\"k\", 1.5)\nprint(\"{xs}{a}{m}\")"));
    ok("use std.io\n\nvoid!io.IoErr main() {\n    try io.write_lines(\"f\", [\"a\"])\n    []str ls = try io.read_lines(\"f\")\n    print(ls)\n}\n");
    bad(
        "[]int xs = [1, 2]\nxs.swap(0)\nprint(xs)",
        "3:5 R8 `swap` takes 2 arguments, found 1",
    );
    bad(
        "[]str xs = [\"a\"]\nxs.swap(\"a\", 0)\nprint(xs)",
        "3:13 R8 expected int, found str",
    );
    bad(
        "map[str]str m = {}\nm.add(\"a\", \"b\")\nprint(m)",
        "3:5 R8 `add` needs number values, found str | use m[\"a\"] = \"b\"",
    );
    bad(
        "map[str]int m = {}\nm[\"a\"] -= 1",
        "3:12 R8 cannot apply `-=` to ?int and int | m[\"a\"] = (m[\"a\"] ?? 0) - 1",
    );
    bad(
        "[]int xs = [1, 2]\nxs[0] = 3\nxs.swap(0, 1)",
        "4:5 R6 `xs` is changed but never read afterwards | use the value, or remove the change",
    );
    let s = "void sw(mut int a, mut int b) {\n    int t = a\n    a = b\n    b = t\n}\n\nvoid main() {\n    []int xs = [1, 2]\n    sw(mut xs[0], mut xs[0])\n    print(xs)\n}\n";
    assert_eq!(
        diags(s),
        ["9:19 R6 `xs` goes into this call changeable twice | to swap two elements use xs.swap(i, j)"]
    );
}

/// The colon of a removed format counts only outside brackets and rune literals (§1.4).
#[test]
fn format_colon_outside_brackets_and_runes() {
    let head =
        "int f(int a) {\n    return a\n}\n\nvoid main() {\n    int n = 1\n    rune q = 'x'\n";
    let prog = |line: &str| format!("{head}    {line}\n}}\n");
    assert_eq!(
        diags(&prog(r#"print("{f(a: n)}")"#)),
        ["8:15 R25 `a` is an argument of `f`, so its value stands without the name | f(n)"]
    );
    let methods = "format with methods: x.fixed(2), n.pad(3, '0'), s.pad_left(8); \
                   put other values in a str variable first";
    assert_eq!(
        diags(&prog(r#"print("{q == '\'':5}")"#)),
        [format!(
            "8:22 S1 `{{q == '\\'':5}}` has a format after the `:`, which does not exist | {methods}"
        )]
    );
    ok(&prog(r#"print("{q == '\''} {f(n)}")"#));
}

/// Behind `or`, `E.V` is a value of the error type when `V` holds nothing; with a
/// payload it takes exactly the cause of a `T!E` (R12).
#[test]
fn or_variant_is_a_value_or_holds_the_cause() {
    let src = |x: &str, v: &str| {
        format!(
            "enum E {{\n\tNone\n\tText(str s)\n\tNum(int n)\n\tTwo(str s, int n)\n}}\n\n\
             int!E f({x} x) {{\n\treturn try x or E.{v}\n}}\n\n\
             int!E g([]({x}) xs) {{\n\tfor int n in try xs or E.{v} {{\n\t\tprint(n)\n\t}}\n\treturn 0\n}}\n\n\
             void main() {{\n\t_ = f(1)\n\t_ = g([1])\n}}\n"
        )
    };
    ok(&src("?int", "None"));
    ok(&src("int!str", "None"));
    ok(&src("int!str", "Text"));
    let hint = "handle the error with switch: case ok(…): … case err(…): …";
    for (x, v, id, said) in [
        (
            "int!str",
            "Num",
            "R8",
            format!("`E.Num` holds int, but the cause is str | {hint}"),
        ),
        (
            "int!str",
            "Two",
            "R8",
            format!("`E.Two` has 2 values, but the cause is one | {hint}"),
        ),
        (
            "?int",
            "Text",
            "R8",
            "`E.Text` needs its values: E.Text(str s)".into(),
        ),
        (
            "?int",
            "Num",
            "R8",
            "`E.Num` needs its values: E.Num(int n)".into(),
        ),
        (
            "?int",
            "Two",
            "R8",
            "`E.Two` needs its values: E.Two(str s, int n)".into(),
        ),
    ] {
        assert_eq!(
            diags(&src(x, v)),
            [format!("9:18 {id} {said}"), format!("13:25 {id} {said}")],
            "{x} {v}"
        );
    }
}
