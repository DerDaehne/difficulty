//! `dif fmt` (spec §0): the layout and the canonical forms, and the proof that a program stays
//! the same. The proof has two halves that share no code: tokens differ only at the places a form
//! names (tests/fmt/tokens.rs) and comments never, and the compiler makes the same C from both texts.

mod dif_command;
#[path = "fmt/meaning.rs"]
mod meaning;
#[path = "fmt/tokens.rs"]
mod tokens;

use std::collections::{HashMap, HashSet};
use std::fs::Permissions;
use std::io::Write;
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use dif::lexer::{self, Tok};
use dif::{Memory, Start};

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn formatted(src: &str) -> Result<String, Vec<dif::diag::Diag>> {
    dif::format_program(
        &Start::single("main.dif", src.as_bytes()),
        &Memory::default(),
    )
}

fn assert_layout(src: &str, want: &str) {
    let got = formatted(src).unwrap_or_else(|d| panic!("{d:#?}\n{src}"));
    assert_eq!(got, want, "\n--- got\n{got}\n--- want\n{want}");
    assert_eq!(
        formatted(&got).unwrap(),
        got,
        "a second run changes nothing"
    );
}

/// `assert_layout` for the body of a function, given without its indentation. A statement behind
/// it keeps the function in braces.
fn assert_body(src: &str, want: &str) {
    let indent = |line: &str| match line {
        "" => "\n".to_string(),
        line => format!("\t{line}\n"),
    };
    let want: String = want.lines().map(indent).collect();
    let (head, end) = ("void f() {\n", "\tend()\n}\n");
    assert_layout(&format!("{head}{src}{end}"), &format!("{head}{want}{end}"));
}

#[test]
fn indentation_is_one_tab_per_level_and_spaces_follow_the_tokens() {
    assert_body(
        "if x>0{ // why\n    print( x )\n}\n",
        "if x > 0 { // why\n\tprint(x)\n}\n",
    );
    assert_body(
        "while  a{\nfor int i,str  s in xs{\nif b{ return }else{x+=1}\n}\n}\n",
        "while a {\n\tfor int i, str s in xs {\n\t\tif b { return } else { x += 1 }\n\t}\n}\n",
    );
}

#[test]
fn try_in_the_head_of_a_loop_keeps_its_or() {
    let head = "enum E { Bad }\n\n[]str!E names(): [\"a\"]\n\n";
    let body =
        |line: &str| format!("{head}str!E f() {{\n\tstr all = \"\"\n\t{line}\n\treturn all\n}}\n");
    assert_layout(
        &body("for int i,str  s in   try names( )  or  E.Bad{ all+=s }"),
        &body("for int i, str s in try names() or Bad: all += s"),
    );
}

#[test]
fn case_stands_below_switch_and_its_statements_one_deeper() {
    assert_body(
        "switch  x {\n\t\tcase 1 ,\n-2:\n\t\t\tprint( 1 )\n  default :\nswitch y {\ncase E.V( a,_ ):\nprint(a)\n}\n}\n",
        "switch x {\ncase 1,\n\t-2:\n\tprint(1)\ndefault:\n\tswitch y {\n\tcase E.V(a, _): print(a)\n\t}\n}\n",
    );
}

#[test]
fn a_deferred_call_is_laid_out_like_the_call_without_defer() {
    assert_body(
        "defer   f( a,b )\nif x{\ndefer  _=xs . len( )\n}\n    defer g(\n1,\n2\n) // last\n",
        "defer f(a, b)\nif x { defer _ = xs.len() }\ndefer g(\n\t1,\n\t2,\n) // last\n",
    );
    assert_body(
        "defer each(xs,void(int q){\nf(q)\ng(q)\n})\nfor int i in xs{\ndefer f(i)\ng(i)\n}\n",
        "defer each(xs, void(int q) {\n\tf(q)\n\tg(q)\n})\nfor int i in xs {\n\tdefer f(i)\n\tg(i)\n}\n",
    );
}

#[test]
fn a_continued_line_is_one_level_deeper_than_its_statement() {
    assert_body("int x=a+\nb*\nc\n", "int x = a +\n\tb *\n\tc\n");
    assert_body(
        "int n=xs\n.map( f )\n.len( )\n",
        "int n = xs\n\t.map(f)\n\t.len()\n",
    );
    // the block of a statement stays at the level of the statement
    assert_body(
        "if a &&\nb {\nf()\nreturn\n}\n",
        "if a &&\n\tb {\n\tf()\n\treturn\n}\n",
    );
    // a function literal on a continued line closes on that line's level
    assert_body(
        "int(int) h =\nint( int q ) {\nf()\nreturn q\n}\n",
        "int(int) h =\n\tint(int q) {\n\t\tf()\n\t\treturn q\n\t}\n",
    );
    assert_body(
        "xs = ys\n.map(int(int q) {\nf()\nreturn q\n})\n",
        "xs = ys\n\t.map(int(int q) {\n\t\tf()\n\t\treturn q\n\t})\n",
    );
}

#[test]
fn a_comma_in_a_header_continues_the_line() {
    assert_body(
        "for int i,\nstr s in xs {\nf()\ng()\n}\n",
        "for int i,\n\tstr s in xs {\n\tf()\n\tg()\n}\n",
    );
}

#[test]
fn line_breaks_in_brackets_stay_and_only_the_line_counts_for_the_level() {
    assert_body(
        "f(1,\nx+\n3,\ng(\n[ 4,\n5 ]\n),\n)\n",
        "f(1,\n\tx +\n\t\t3,\n\tg(\n\t\t[4,\n\t\t\t5],\n\t),\n)\n",
    );
    assert_body("f(g(\n1,\n))\n", "f(g(\n\t1,\n))\n");
    assert_body("f(a,b+\nc)\n", "f(a, b +\n\tc)\n");
    assert_layout(
        "int f(\nint a,\n) {\nreturn a\n}\n",
        "int f(\n\tint a,\n) {\n\treturn a\n}\n",
    );
    assert_layout(
        "int f(int a,\nint b) {\nreturn a\n}\n",
        "int f(int a,\n\tint b) {\n\treturn a\n}\n",
    );
}

#[test]
fn a_sign_touches_its_operand_and_an_operator_does_not() {
    assert_body("x=- a- -b*( -3 )\n", "x = -a - -b * (-3)\n");
    assert_body("x=[ -1,-y ][ -z ]-1\n", "x = [-1, -y][-z] - 1\n");
    assert_body("return - x\n", "return -x\n");
    assert_body(
        "if ! ( a==~b )&&! !c{ d( ) }\n",
        "if !(a == ~b) && !!c: d()\n",
    );
    assert_body("x=if a{ -1 }else{ 2 }-3\n", "x = (if a: -1 else: 2) - 3\n");
    assert_body("b=x<y||x>>1!=y|z\n", "b = x < y || x >> 1 != y | z\n");
    assert_body("s=o??none\n", "s = o ?? none\n");
}

#[test]
fn tokens_that_would_become_another_token_keep_their_space() {
    assert_body("x = - -y\n", "x = - -y\n");
    assert_body("x = 5  .abs( )\n", "x = 5 .abs()\n");
    assert_body("x = 0x1f  .abs( )\n", "x = 0x1f .abs()\n");
}

#[test]
fn brackets_of_types_touch_the_element_type() {
    assert_body("[ ] ? int xs=[ ]\n", "[]?int xs = []\n");
    assert_body(
        "map [ str ] [ ] ( int ! E ) m={ }\n",
        "map[str][](int!E) m = {}\n",
    );
    assert_body(
        "[ ]void( mut int ,? str ) fs=[ ]\n",
        "[]void(mut int, ?str) fs = []\n",
    );
    assert_layout(
        "struct Pair[ A,B ]{\nA a\n}\nconst  Pair [ int,str ] P=q\n",
        "struct Pair[A, B] {\n\tA a\n}\nconst Pair[int, str] P = q\n",
    );
    assert_body("for int x in [ ]{ f(x) }\n", "for int x in []: f(x)\n");
    assert_layout(
        "struct Tree[ T ]{\nT x\n}\nT  Tree [ T ] . top [ ordered U ]( mut self,? io . IoErr e ){\nreturn self . x [ 0 ] ( 1 )\n}\n",
        "struct Tree[T] {\n\tT x\n}\nT Tree[T].top[ordered U](mut self, ?io.IoErr e): self.x[0](1)\n",
    );
}

#[test]
fn braces_of_values_hold_no_space_and_those_of_blocks_do() {
    assert_body("p=P { x:1,y : 2 }\n", "p = P{x: 1, y: 2}\n");
    assert_layout(
        "use  geo\nconst  geo . P Q=geo . P { }\n",
        "use geo\nconst geo.P Q = geo.P{}\n",
    );
    assert_body("m={ \"a\":1,\"b\":{ } }\n", "m = {\"a\": 1, \"b\": {}}\n");
    assert_body("return { 1:2 }\n", "return {1: 2}\n");
    assert_body("if p==( P{ x:1 } ){ f( ) }\n", "if p == (P{x: 1}): f()\n");
    assert_body("while true{ }\n", "while true {}\n");
    assert_body("switch x {\n}\n", "switch x {\n}\n");
    assert_layout("struct P{\nint  x=1\n}\n", "struct P {\n\tint x = 1\n}\n");
    assert_layout("enum E{ A,B( int n ) }\n", "enum E { A, B(int n) }\n");
    assert_layout("enum E {\nA,\nB\n}\n", "enum E {\n\tA\n\tB\n}\n");
    assert_layout("test  \"t\"{\n}\n", "test \"t\" {\n}\n");
    assert_layout("use  a . b  as  c\n", "use a.b as c\n");
}

#[test]
fn blank_lines_are_single_and_never_at_an_edge() {
    assert_layout(
        "\n \n// a\n\n\n\nvoid f( ) {\n\n\nx( )\n\t\n\n\ny( )\n\n\n}\n\n\nvoid g( ) { // c\n\nx( )\n\n// d\n\n}\n\n\n",
        "// a\n\nvoid f() {\n\tx()\n\n\ty()\n}\n\nvoid g() { // c\n\tx()\n\n\t// d\n}\n",
    );
    assert_body("f(\n\n1,\n\n2,\n\n)\n", "f(\n\t1,\n\n\t2,\n)\n");
    assert_layout("", "");
    assert_layout(" \n\n", "");
    assert_layout("// only  \t", "// only\n");
}

#[test]
fn comments_behind_code_on_neighbouring_lines_are_aligned() {
    assert_body(
        "a() // 1\nbbbb()// 2\ncc()     // 3\n",
        "a()    // 1\nbbbb() // 2\ncc()   // 3\n",
    );
    // a character is one column, however wide a terminal draws it
    assert_body(
        "a(\"漢字\") // 1\na(\"abc\") // 2\n",
        "a(\"漢字\")  // 1\na(\"abc\") // 2\n",
    );
}

#[test]
fn a_group_of_aligned_comments_ends_where_the_spec_says() {
    let blank_line = "a() // 1\n\nbbbb() // 2\n";
    assert_body(blank_line, blank_line);
    let no_comment = "a() // 1\nb()\nbbbb() // 2\n";
    assert_body(no_comment, no_comment);
    let only_comment = "a() // 1\n// x\nbbbb() // 2\n";
    assert_body(only_comment, only_comment);
    let deeper = "if a { // 1\n\tb() // 2\n}\n";
    assert_body(deeper, deeper);
    let closing_line = "if a {\n\tb()\n\tc()\n} // 1\nbbbb() // 2\n";
    assert_body(closing_line, closing_line);
    let raw_string = "void f() {\n\tg(`\n\t\tx\n\t\t`) // 1\n\tb() // 2\n}\n";
    assert_layout(raw_string, raw_string);
    // the line that opens a block belongs to the lines above it
    assert_body(
        "a() // 1\nif b { // 2\n}\n",
        "a()    // 1\nif b { // 2\n}\n",
    );
}

#[test]
fn a_comment_line_stands_like_the_code_it_belongs_to() {
    assert_body(
        "if a {\nb()\n// end of the block\n}\nf(\n// first\n1,\n// last\n)\nx = a +\n// more\nb\ny = xs\n// chain\n.len()\n",
        "if a {\n\tb()\n\t// end of the block\n}\nf(\n\t// first\n\t1,\n\t// last\n)\nx = a +\n\t// more\n\tb\ny = xs\n\t// chain\n\t.len()\n",
    );
}

#[test]
fn a_comment_above_a_case_belongs_to_the_case_if_it_has_its_column() {
    assert_body(
        "switch x {\n      // first\n  case 1:\n    a()\n    // still 1\n  // for 2\n  case 2:\n    b()\n  // tail\n}\n",
        "switch x {\n// first\ncase 1:\n\ta()\n\t// still 1\n// for 2\ncase 2:\n\tb()\n\t// tail\n}\n",
    );
}

fn assert_stays(body: &str) {
    assert_body(body, body);
}

#[test]
fn a_block_of_one_statement_stands_on_one_line() {
    assert_body("if a {\nreturn 1\n}\n", "if a: return 1\n");
    assert_body("while a {\nf()\n\n}\n", "while a: f()\n");
    assert_body(
        "for int i in xs {\nn += i\n} // sum\n",
        "for int i in xs: n += i // sum\n",
    );
    assert_body("g(void() {\nf()\n}, 1)\n", "g(void() { f() }, 1)\n");
    assert_body(
        "int(int) g = int(int q) {\nreturn q\n}\n",
        "int(int) g = int(int q) { return q }\n",
    );
    assert_body(
        "int x = if a {\n1\n} else {\n2\n}\n",
        "int x = if a: 1 else: 2\n",
    );
}

#[test]
fn every_other_block_spans_lines() {
    assert_body("if a { while b { f() } }\n", "if a {\n\twhile b: f()\n}\n");
    assert_body(
        "if a { return xs.map(int(int q) { return q }) }\n",
        "if a {\n\treturn xs.map(int(int q) { return q })\n}\n",
    );
    assert_body(
        "if a { if b { f() } else { g() } }\n",
        "if a {\n\tif b { f() } else { g() }\n}\n",
    );
    assert_body(
        "g(void() { if b { f() } })\n",
        "g(void() {\n\tif b: f()\n})\n",
    );
    assert_body("if a { switch x() {} }\n", "if a {\n\tswitch x() {}\n}\n");
    assert_body(
        "if a { switch x {\ncase 1:\nf() } }\n",
        "if a {\n\tswitch x {\n\tcase 1: f()\n\t}\n}\n",
    );
    assert_body(
        "switch x {\ncase 1:\nf() }\n",
        "switch x {\ncase 1: f()\n}\n",
    );
    assert_layout("void f() { g()\nh() }\n", "void f() {\n\tg()\n\th()\n}\n");
    assert_layout("test \"t\" { g() }\n", "test \"t\" {\n\tg()\n}\n");
    assert_layout("struct P {\nint x }\n", "struct P {\n\tint x\n}\n");
    // a function in a constant is a literal, not a declaration
    assert_layout(
        "const int(int) F = int(int x) {\nreturn x\n}\n",
        "const int(int) F = int(int x) { return x }\n",
    );
    for empty in ["while true {}\n", "while true {\n}\n"] {
        assert_stays(empty);
    }
}

#[test]
fn a_comment_a_line_break_and_a_raw_string_keep_a_block_on_several_lines() {
    assert_stays("if a { // why\n\tf()\n}\n");
    assert_stays("if a {\n\tf() // why\n}\n");
    assert_stays("if a {\n\t// why\n\tf()\n}\n");
    assert_stays("if a {\n\tf()\n\t// why\n}\n");
    assert_stays("if a {\n\tf(1,\n\t\t2)\n}\n");
    assert_stays("if a {\n\tx = 1 +\n\t\t2\n}\n");
    assert_stays("if a {\n\txs\n\t\t.sort()\n}\n");
    let raw = "void f() {\n\tif a {\n\t\tx = `\n\t\t\tb\n\t\t\t`\n\t}\n}\n";
    assert_layout(raw, raw);
    assert_body("if a { f(1,\n2) }\n", "if a {\n\tf(1,\n\t\t2)\n}\n");
}

#[test]
fn a_block_behind_a_header_of_several_lines_spans_lines() {
    let literal = "bool(int q) {\nf(q)\nreturn q\n}";
    let laid_out = "bool(int q) {\n\tf(q)\n\treturn q\n}";
    for word in ["if", "while", "for int i in"] {
        assert_body(
            &format!("{word} g({literal}) {{ h() }}\n"),
            &format!("{word} g({laid_out}) {{\n\th()\n}}\n"),
        );
        assert_body(
            &format!("{word} a ||\nb {{ h() }}\n"),
            &format!("{word} a ||\n\tb {{\n\th()\n}}\n"),
        );
    }
    // in an `else` chain every branch spans lines, wherever the long header is
    let chain = "if a {\n\tx()\n} else if g(bool(int q) {\n\tf(q)\n\treturn q\n}) {\n\ty()\n}\n";
    assert_body(
        "if a { x() } else if g(bool(int q) {\nf(q)\nreturn q\n}) { y() }\n",
        chain,
    );
    assert_body(
        &format!("if g({literal}) {{ x() }} else {{ y() }}\n"),
        &format!("if g({laid_out}) {{\n\tx()\n}} else {{\n\ty()\n}}\n"),
    );
    assert_body(
        &format!("v = if g({literal}) {{ 1 }} else {{ 2 }}\n"),
        &format!("v = if g({laid_out}) {{\n\t1\n}} else {{\n\t2\n}}\n"),
    );
    let raw = "void f() {\n\tif g(`\n\t\tb\n\t\t`) { h() }\n\ti()\n}\n";
    let broken = raw.replace(") { h() }", ") {\n\t\th()\n\t}");
    assert_layout(raw, &broken);
    // a raw string before the word on its line is no part of the header
    let before = "void f() {\n\tg(`\n\t\tb\n\t\t`, if a { 1 } else { 2 })\n\th()\n}\n";
    assert_layout(
        before,
        &before.replace("a { 1 } else { 2 }", "a: 1 else: 2"),
    );
    // only the header counts: a literal of several lines before the statement does not
    assert_body(
        &format!("g({literal}, if a {{ 1 }} else {{ 2 }})\n"),
        &format!("g({laid_out}, if a: 1 else: 2)\n"),
    );
}

#[test]
fn a_header_that_dif_fmt_breaks_itself_takes_its_block_along() {
    let name = "n".repeat(100);
    assert_body(
        &format!("if g(bool(int q) {{ return {name} }}) {{ h() }}\n"),
        &format!("if g(bool(int q) {{\n\treturn {name}\n}}) {{\n\th()\n}}\n"),
    );
}

/// `head` and `tail` with a call between them, so that the line has `width` characters with its
/// one tab.
fn line_of(width: usize, head: &str, tail: &str) -> String {
    let (open, close) = if head.starts_with('g') {
        (" {", " }")
    } else {
        (":", "")
    };
    let used = 1 + format!("{head}{open} f(){close}{tail}").chars().count();
    let name = "n".repeat(width - used);
    format!("{head}{open} f({name}){close}{tail}\n")
}

#[test]
fn a_line_of_100_characters_is_short_and_one_of_101_is_not() {
    for (head, tail) in [
        ("if a", ""),
        ("while a", ""),
        ("for int i in xs", ""),
        ("g(void()", ", 1)"),
        ("g(1, void()", ")"),
        ("if s == \"é漢\"", ""),
    ] {
        for (width, short) in [(100, true), (101, false)] {
            let line = line_of(width, head, tail);
            assert_eq!(1 + line.trim_end().chars().count(), width, "{line}");
            let braces = match line.contains('{') {
                true => line.clone(),
                false => line.replace(": f", " { f").trim_end().to_string() + " }\n",
            };
            let several = braces.replace(" { f", " {\nf").replace(") }", ")\n}");
            let several_laid_out = braces.replace(" { f", " {\n\t\tf").replace(") }", ")\n\t}");
            let want = if short { &line } else { &several_laid_out };
            for src in [&line, &braces, &several] {
                if width == 101 && src == &braces && !line.contains('{') {
                    continue; // the braces alone make it longer
                }
                let program = |body: &str| format!("void f() {{\n\t{body}\tend()\n}}\n");
                assert_layout(&program(src), &program(want));
            }
        }
    }
}

/// `short` has 100 characters with its tab once `N` is a name of the right length. It stays from
/// every start; with a longer name all of them become `long`.
fn assert_short_up_to_100(short: &str, long: &str) {
    let name = "n".repeat(100 - short.trim_end().chars().count());
    for (name, want) in [(name.clone(), short), (name + "n", long)] {
        let with_name = |text: &str| text.replace('N', &name);
        let half = short.replacen(" { ", " {\n", 1).replacen(" }", "\n}", 1);
        for src in [short, long, &half] {
            assert_body(&with_name(src), &with_name(want));
            let commented = |text: &str| with_name(text).trim_end().to_string() + " // c\n";
            assert_body(&commented(src), &commented(want));
        }
    }
}

#[test]
fn the_branches_of_a_chain_stand_all_on_one_line_or_all_on_several() {
    let two = "if a {\n\tf(N)\n} else {\n\tg()\n}\n";
    assert_short_up_to_100("if a { f(N) } else { g() }\n", two);
    assert_short_up_to_100(
        "if a { f() } else if b { g(N) } else { h() }\n",
        "if a {\n\tf()\n} else if b {\n\tg(N)\n} else {\n\th()\n}\n",
    );
    assert_short_up_to_100(
        "x = if a: N else if b: 1 else: 2\n",
        "x = if a {\n\tN\n} else if b {\n\t1\n} else {\n\t2\n}\n",
    );
    assert_short_up_to_100(
        "xs = [f(if a: 1 else: N), 3]\n",
        "xs = [f(if a {\n\t1\n} else {\n\tN\n}), 3]\n",
    );
    // characters count, not bytes
    assert_short_up_to_100(
        "if a { f(N) } else { g(\"漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢\") }\n",
        "if a {\n\tf(N)\n} else {\n\tg(\"漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢\")\n}\n",
    );
    // a function literal in a header is no block in a branch
    assert_short_up_to_100(
        "if a { f(N) } else if g(bool(int q) { return q }) { h() }\n",
        "if a {\n\tf(N)\n} else if g(bool(int q) { return q }) {\n\th()\n}\n",
    );
    // the chain behind a literal in its first header is judged for itself
    assert_short_up_to_100(
        "if h(bool(int q) { return q }) {} else { f(N) }\n",
        "if h(bool(int q) { return q }) {} else {\n\tf(N)\n}\n",
    );
    // an empty branch stays as it is
    assert_short_up_to_100("if a() {} else { f(N) }\n", "if a() {} else {\n\tf(N)\n}\n");
}

#[test]
fn one_branch_that_is_not_short_breaks_all_of_a_chain() {
    let bodies = ["f()\n\tg()", "// why\n\tf()", "f() // why", "f(1,\n\t\t2)"];
    for body in bodies.into_iter().chain(["while b: f()"]) {
        for (first, middle, last) in [
            (body, "x()", "y()"),
            ("x()", body, "y()"),
            ("x()", "y()", body),
        ] {
            assert_body(
                &format!("if a {{\n{first}\n}} else if b {{\n{middle}\n}} else {{\n{last}\n}}\n"),
                &format!(
                    "if a {{\n\t{first}\n}} else if b {{\n\t{middle}\n}} else {{\n\t{last}\n}}\n"
                ),
            );
        }
    }
    assert_body(
        "if a { f() } else if b &&\nc { g() }\n",
        "if a {\n\tf()\n} else if b &&\n\tc {\n\tg()\n}\n",
    );
    assert_body(
        "if a &&\nb { f() } else { g() }\n",
        "if a &&\n\tb {\n\tf()\n} else {\n\tg()\n}\n",
    );
    assert_body("if a { f() } else {\n}\n", "if a {\n\tf()\n} else {\n}\n");
}

#[test]
fn if_as_a_value_is_no_block_of_its_own_and_the_outer_block_breaks_first() {
    assert_short_up_to_100(
        "return row.map(str(Seat s) { return if s == N: \"X\" else: \".\" }).join(\" \")\n",
        "return row.map(str(Seat s) {\n\treturn if s == N: \"X\" else: \".\"\n}).join(\" \")\n",
    );
    assert_short_up_to_100(
        "if a: x = if b: N else: 2\n",
        "if a {\n\tx = if b: N else: 2\n}\n",
    );
    assert_short_up_to_100(
        "for int i in xs: x += if b: N else: 2\n",
        "for int i in xs {\n\tx += if b: N else: 2\n}\n",
    );
    assert_short_up_to_100(
        "x = if a { if b: N else: 1 } else { 2 }\n",
        "x = if a {\n\tif b: N else: 1\n} else {\n\t2\n}\n",
    );
    // both blocks are too long
    let name = "n".repeat(100);
    assert_body(
        &format!("if a {{ x = if b {{ {name} }} else {{ 2 }} }}\n"),
        &format!("if a {{\n\tx = if b {{\n\t\t{name}\n\t}} else {{\n\t\t2\n\t}}\n}}\n"),
    );
    assert_body(
        "if a { x = if b {\nf()\n1 } else { 2 } }\n",
        "if a {\n\tx = if b {\n\t\tf()\n\t\t1\n\t} else {\n\t\t2\n\t}\n}\n",
    );
    assert_body(
        "f() // a\nif a {\nx = if b { 1 } else { 2 }\n} // b\n",
        "f()                       // a\nif a: x = if b: 1 else: 2 // b\n",
    );
}

#[test]
fn what_a_form_takes_from_a_line_counts_for_its_length() {
    let name = "n".repeat(100);
    // parentheses, comma and pattern type would each make the line one or more too long
    let head = |n: usize| format!("if a == {}", &name[..n]);
    let short = format!("{}: f(1)", head(85));
    assert_eq!(1 + short.len(), 100);
    let old = format!("if (a == {}) {{\nf(1,)\n}}\n", &name[..85]);
    assert_body(&old, &format!("{short}\n"));
    let old = format!("if (a == {}) {{ f(1,) }}\n", &name[..86]);
    assert_body(&old, &format!("{} {{\n\tf(1)\n}}\n", head(86)));
    // a comment behind the block does not count, and stands behind the line that results
    let old = format!("a() // 1\n{} {{\nf(1)\n}} // 2\n", head(85));
    let want = format!("a(){} // 1\n{short} // 2\n", " ".repeat(short.len() - 3));
    assert_body(&old, &want);
}

#[test]
fn a_literal_in_a_block_is_judged_at_its_own_level() {
    for (width, short) in [(100, true), (101, false)] {
        // two tabs, and the characters around the name
        let name = "n".repeat(width - 2 - "g(void() { f() }, void() {})".len());
        let old = format!("if (a) {{ g(void() {{\nf({name})\n}}, void() {{}}) }} // c\n");
        let inner = match short {
            true => format!("{{ f({name}) }}"),
            false => format!("{{\n\t\tf({name})\n\t}}"),
        };
        let want = format!("if a {{\n\tg(void() {inner}, void() {{}})\n}} // c\n");
        let line = format!("\t\tg(void() {{ f({name}) }}, void() {{}})");
        assert_eq!(line.chars().count(), width);
        assert_body(&old, &want);
    }
}

#[test]
fn blocks_on_one_line_are_judged_from_left_to_right() {
    let long = "n".repeat(60);
    let both = format!("g(void() {{ f({long}) }}, void() {{ f({long}) }})\n");
    let want = format!("g(void() {{ f({long}) }}, void() {{\n\tf({long})\n}})\n");
    assert_body(&both, &want);
    let split = both.replace("{ f", "{\nf").replace(") }", ")\n}");
    assert_body(&split, &want);
    // a raw string behind the block: only the line of the block counts
    let raw = format!("void f() {{\n\tg(void() {{ f() }}, `\n\t\t{long}{long}\n\t\t`)\n}}\n");
    assert_layout(&raw, &raw);
}

#[test]
fn parentheses_around_a_header_go() {
    assert_body("if (x > 0) { f() }\n", "if x > 0: f()\n");
    assert_body("while ((x)) { f() }\n", "while x: f()\n");
    assert_body("for int i in (xs) { f() }\n", "for int i in xs: f()\n");
    assert_body(
        "switch (x) {\ndefault:\nf()\n}\n",
        "switch x {\ndefault: f()\n}\n",
    );
    assert_body(
        "if a { f() } else if (b) { f() }\n",
        "if a { f() } else if b { f() }\n",
    );
    assert_body("x = if (a) { 1 } else { 2 }\n", "x = if a: 1 else: 2\n");
    assert_body("if (g(\n1\n)) { f() }\n", "if g(\n\t1,\n) {\n\tf()\n}\n");
    assert_body(
        "if (xs.any(bool(int x) { return x > 1 })) { f() }\n",
        "if xs.any(bool(int x) { return x > 1 }): f()\n",
    );
}

#[test]
fn parentheses_that_do_something_stay() {
    for header in [
        "if p == (P{x: 1}): f()\n",
        "if (P{x: 1}) == p: f()\n",
        "if (P{x: 1} == p): f()\n",
        "if (P{}): f()\n",
        "for str k, int v in ({\"a\": 1}): f()\n",
        "switch (P{x: 1}.x) {\ndefault: f()\n}\n",
        "while (if a: b else: c): f()\n",
        "if (a) == (b): f()\n",
        "if (a ||\n\tb) {\n\tf()\n}\n",
        "if (a) || b: f()\n",
        "x = (a)\n",
        "x = -(-y)\n",
        "return (x)\n",
        "for ?int x in (try f()): g()\n",
        "while (run) {}\n",
        "while (p.run) {}\n",
        "if g(void() {\n\tif (P{x: 1}) == p: f()\n}) {\n\tf()\n}\n",
    ] {
        assert_stays(header);
    }
    assert_body(
        "for int x in ((try f())) { g() }\n",
        "for int x in (try f()): g()\n",
    );
    assert_body("if (try f()) { g() }\n", "if try f(): g()\n");
    assert_body("while (run) {\n}\n", "while run {\n}\n");
    assert_body("while (f()) {}\n", "while f() {}\n");
    assert_body("if ((P{x: 1})) { f() }\n", "if (P{x: 1}): f()\n");
    let raw = "void f() {\n\tif (a == `\n\t\tb\n\t\t`) {\n\t\tf()\n\t}\n\tg()\n}\n";
    assert_layout(raw, raw);
}

#[test]
fn parentheses_around_an_element_type_stay_only_where_they_group() {
    assert_body("[](?int) xs = []\n", "[]?int xs = []\n");
    assert_body("map[(str)]([]int) m = {}\n", "map[str][]int m = {}\n");
    assert_body("?(int) x = none\n", "?int x = none\n");
    assert_layout("void f([](?int) xs) {}\n", "void f([]?int xs) {}\n");
    assert_stays("?(int(int)) g = none\n");
    assert_stays("[](int!E) xs = []\n");
    assert_stays("map[str](int!E) xs = {}\n");
    assert_layout(
        "void f([]( // why\n\t?int) xs) {}\n",
        "void f([]( // why\n\t?int) xs) {}\n",
    );
}

#[test]
fn a_comma_stands_behind_the_last_value_above_a_closing_bracket_only() {
    assert_body("f(\n1,\n2\n)\n", "f(\n\t1,\n\t2,\n)\n");
    assert_body(
        "xs = [\n1 // one\n// end\n]\n",
        "xs = [\n\t1, // one\n\t// end\n]\n",
    );
    assert_body("p = P{\nx: 1\n}\n", "p = P{\n\tx: 1,\n}\n");
    assert_body("m = {\n1: 2\n}\n", "m = {\n\t1: 2,\n}\n");
    assert_body("f(1 // one\n, )\n", "f(1, // one\n)\n");
    assert_body(
        "f(1,)\nxs = [1, 2,]\np = P{x: 1,}\nm = {1: 2,}\n",
        "f(1)\nxs = [1, 2]\np = P{x: 1}\nm = {1: 2}\n",
    );
    assert_layout("int f(int a,) {}\n", "int f(int a) {}\n");
    assert_layout("int f(\nint a\n) {}\n", "int f(\n\tint a,\n) {}\n");
    for no_list in [
        "x = (\n\t1\n)\n",
        "x = y[\n\t1\n]\n",
        "x = some(\n\t1\n)\n",
        "f(1,\n\t2)\n",
        "f(\n)\n",
        "f(void() {\n\ta()\n\tb()\n})\n",
    ] {
        assert_stays(no_list);
    }
    let raw = "void f() {\n\tg(`\n\t\ta\n\t\t`)\n\tx = [`\n\t\ta\n\t\t`,]\n}\n";
    assert_layout(raw, raw);
}

#[test]
fn variants_have_commas_on_one_line_and_lines_of_their_own_else() {
    let one_line = "enum E { A, B(int n) }\n";
    let lines = "enum E {\n\tA\n\tB(int n)\n}\n";
    assert_layout(one_line, one_line);
    assert_layout("enum E{A,B(int n),}\n", one_line);
    assert_layout(lines, lines);
    for old in [
        "enum E {\nA,\nB(int n),\n}\n",
        "enum E { A, B(int n)\n}\n",
        "enum E { A,\nB(int n) }\n",
    ] {
        assert_layout(old, lines);
    }
    assert_layout(
        "enum E {\nA, // a\n// b\nB, C\n}\n",
        "enum E {\n\tA // a\n\t// b\n\tB\n\tC\n}\n",
    );
    let commas = "enum E {\n\tA(int a, int b)\n\tB\n}\n";
    assert_layout(commas, commas);
}

#[test]
fn patterns_have_no_types() {
    let switch = |pattern: &str| format!("switch s {{\ncase {pattern}: f()\n}}\n");
    for (old, new) in [
        ("Shape.Rect(int w, h)", "Shape.Rect(w, h)"),
        ("io.IoErr.NotFound(str p)", "io.IoErr.NotFound(p)"),
        ("ok([](int!E) n)", "ok n"),
        ("some(int(int, str) g)", "some g"),
        ("err(_)", "err _"),
        ("err(E.V(int w))", "err E.V(w)"),
        ("E.V(_, map[str]int m, _)", "E.V(_, m, _)"),
        ("ok", "ok"),
    ] {
        assert_layout(
            &format!("use std.io\nvoid f() {{\n{}}}\n", switch(old)),
            &format!(
                "use std.io\nvoid f() {{\n\t{}\n}}\n",
                switch(new).trim_end().replace('\n', "\n\t")
            ),
        );
    }
    assert_stays("switch s {\ncase ok(int // why\n\tn):\n\tf()\n}\n");
}

/// The body of a function with a line of 100 and one of 101 characters: `N` is a long name.
fn assert_case_up_to_100(short: &str, long: &str) {
    let line = short.lines().find(|l| l.contains('N')).unwrap();
    let name = "n".repeat(100 - line.chars().count());
    for (name, want) in [(name.clone(), short), (name + "n", long)] {
        for src in [short, long] {
            assert_body(&src.replace('N', &name), &want.replace('N', &name));
        }
    }
}

#[test]
fn a_body_behind_a_colon_goes_into_braces_when_the_line_is_too_long() {
    assert_short_up_to_100("if a: return N\n", "if a {\n\treturn N\n}\n");
    assert_short_up_to_100("while a: x = N\n", "while a {\n\tx = N\n}\n");
    assert_short_up_to_100(
        "xs.map(int q: q + N)\n",
        "xs.map(int q {\n\treturn q + N\n})\n",
    );
    assert_short_up_to_100("on(mut A q: q.n = N)\n", "on(mut A q {\n\tq.n = N\n})\n");
    assert_short_up_to_100("on(mut A q: _ = f(N))\n", "on(mut A q {\n\t_ = f(N)\n})\n");
    assert_case_up_to_100(
        "switch x {\ncase 1, 2: f(N)\ndefault: g()\n}\n",
        "switch x {\ncase 1, 2:\n\tf(N)\ndefault: g()\n}\n",
    );
    assert_case_up_to_100(
        "s = switch x {\ncase 1: N\ndefault: 2\n}\n",
        "s = switch x {\ncase 1:\n\tN\ndefault: 2\n}\n",
    );
}

#[test]
fn a_loop_takes_one_short_if_behind_its_colon_and_no_other_block() {
    let long = "for int x in xs {\n\tif x > 0: f(N)\n}\n";
    assert_short_up_to_100("for int x in xs: if x > 0: f(N)\n", long);
    assert_stays("while a: if b: break\n");
    assert_stays("if a {\n\tif b: f()\n}\n");
    assert_stays("for int x in xs {\n\tfor int y in ys: f()\n}\n");
    assert_stays("for int x in xs {\n\tif x > 0 { f() } else { g() }\n}\n");
    assert_stays("for int x in xs {\n\tif x > 0 { int y = x }\n}\n");
    assert_body(
        "while a { while b { if c { f() } } }\n",
        "while a {\n\twhile b: if c: f()\n}\n",
    );
}

/// Only braces keep this `else` with the outer `if`.
#[test]
fn an_else_stays_with_its_if() {
    assert_stays("if a {\n\tif b: f()\n} else {\n\tg()\n}\n");
    assert_stays("if a { f() } else { g() }\n");
    assert_stays("if a { f() } else if b { g() }\n");
    assert_body("if a { f() }\nif b { g() }\n", "if a: f()\nif b: g()\n");
}

#[test]
fn a_declaration_a_defer_and_a_bare_return_of_a_literal_keep_their_braces() {
    assert_stays("if a { int x = 1 }\n");
    assert_stays("if a { defer f() }\n");
    assert_stays("g(void() { return })\n");
    assert_stays("g(() { return })\n");
    assert_stays("x = if a { return } else { 2 }\n");
    assert_body("if a { return }\n", "if a: return\n");
    assert_body(
        "x = if a { return 1 } else { 2 }\n",
        "x = if a: return 1 else: 2\n",
    );
}

#[test]
fn a_function_of_one_statement_stands_behind_a_colon() {
    for (old, new) in [
        ("int f(int a) { return a * 2 }", "int f(int a): a * 2"),
        ("void f() { g() }", "void f(): g()"),
        ("void f() { x += 1 }", "void f(): x += 1"),
        ("void!E f() { try g() }", "void!E f(): try g()"),
        ("void!E f() { return g() }", "void!E f(): g()"),
        ("void!E f() { return err(E.V) }", "void!E f(): err E.V"),
        ("map[str]int f() { return {} }", "map[str]int f(): {}"),
        (
            "map[str]int f() { return {\"a\": 1} }",
            "map[str]int f(): {\"a\": 1}",
        ),
        ("pub int f(mut P p) { return 1 }", "pub int f(mut P p): 1"),
        (
            "int(int) f() { return int(int a) {\nreturn a } }",
            "int(int) f() {\n\treturn int(int a) { return a }\n}",
        ),
        (
            "int(int) f() { return int a { return a } }",
            "int(int) f(): int a: a",
        ),
        (
            "map[int]int f() { return {switch n {\ncase 1: 1\ndefault: 2\n}: 3} }",
            "map[int]int f() {\n\treturn {switch n {\n\tcase 1: 1\n\tdefault: 2\n\t}: 3}\n}",
        ),
        // behind a `:` the literal would call its own value
        (
            "int f() { return int a { return a }(3) }",
            "int f(): int a { return a }(3)",
        ),
        ("void!E f() { return }", "void!E f() {\n\treturn\n}"),
        ("int f() { g() }", "int f() {\n\tg()\n}"),
        ("void f() { int x = 1 }", "void f() {\n\tint x = 1\n}"),
        ("void f() { if a { g() } }", "void f() {\n\tif a: g()\n}"),
        (
            "int f(int a,\nint b) { return a }",
            "int f(int a,\n\tint b) {\n\treturn a\n}",
        ),
        ("void f() { g(1,\n2) }", "void f() {\n\tg(1,\n\t\t2)\n}"),
        (
            "map[int]int f() { return {if a { 1 } else { 2 }: 3} }",
            "map[int]int f(): {(if a: 1 else: 2): 3}",
        ),
    ] {
        assert_layout(&format!("{old}\n"), &format!("{new}\n"));
    }
    let name = |n: usize| "n".repeat(n);
    let fits = format!("int f(): {}\n", name(91));
    assert_layout(&fits, &fits);
    let long = format!("int f() {{\n\treturn {}\n}}\n", name(92));
    assert_layout(&format!("int f(): {}\n", name(92)), &long);
}

#[test]
fn a_switch_as_the_value_of_a_function_starts_on_its_line() {
    let short = "int f(E e): switch e {\ncase A: 1\ndefault:\n\tg()\n\t2\n}\n";
    let braces =
        "int f(E e) {\n\treturn switch e {\n\tcase A: 1\n\tdefault:\n\t\tg()\n\t\t2\n\t}\n}\n";
    assert_layout(braces, short);
    assert_layout(short, short);
    assert_stays("xs.map(E e: switch e {\ncase A: 1\ndefault: 2\n}).len()\n");
    // a comment, a second part of the value and a long header keep the braces
    let comment = braces.replace("\t}\n}\n", "\t} // why\n}\n");
    assert_layout(&comment, &comment);
    let part = braces.replace("\t}\n}\n", "\t} + 1\n}\n");
    assert_layout(&part, &part);
    let long = |text: &str| text.replace("(E e)", &format!("(E e, int {})", "n".repeat(80)));
    assert_layout(&long(short), &long(braces));
}

#[test]
fn a_call_that_is_too_long_behind_a_colon_needs_its_type_for_the_braces() {
    let name = "n".repeat(60);
    let head = format!("enum E {{ Bad }}\n\nvoid!E save(int {name}): err Bad\n\n");
    let head = format!("{head}void log(int n): print(n)\n\nint count(int n): n\n\n");
    let call =
        |f: &str| format!("{f}(1111111111 + 2222222222 + 3333333333 + 4444444444 + 5555555555)");
    let main = "void main(): print(1)\n";
    for (short, braces) in [
        (
            "void!E one_function_that_saves(int first): ",
            (call("save"), "return "),
        ),
        (
            "void!E one_function_that_logs(int first_): ",
            (call("log"), ""),
        ),
        (
            "void!E one_function_that_tries(int first): ",
            (format!("try {}", call("save")), ""),
        ),
    ] {
        let (body, word) = braces;
        let old = format!("{head}{short}{body}\n\n{main}");
        let head_line = short.trim_end_matches(": ");
        let new = format!("{head}{head_line} {{\n\t{word}{body}\n}}\n\n{main}");
        assert_layout(&old, &new);
        let broken = old.replace("print(1)", "print(gone)");
        assert_layout(&broken, &broken);
        dif::compile("main.dif", new.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}\n{new}"));
    }
    for (ty, f, word) in [("int", "count", "return "), ("void", "log", "")] {
        let body = call(f);
        let program = |lit: &str| {
            format!("{head}void main() {{\n\t{ty}(int) first_function = {lit}\n\tprint(1)\n\t_ = first_function\n}}\n")
        };
        let old = program(&format!("int q: {body}"));
        let new = program(&format!("int q {{\n\t\t{word}{body}\n\t}}"));
        assert_layout(&old, &new);
    }
}

#[test]
fn an_if_as_a_value_gets_parentheses_where_its_last_branch_would_reach_too_far() {
    for (old, new) in [
        ("x = if c { 2 } else { 3 } * 4", "x = (if c: 2 else: 3) * 4"),
        (
            "x = if c { 2 } else { 3 } == y",
            "x = (if c: 2 else: 3) == y",
        ),
        ("x = if c { p } else { q }.n", "x = (if c: p else: q).n"),
        ("x = if c { p } else { q }[0]", "x = (if c: p else: q)[0]"),
        (
            "x = if c { p } else { q } ?? 1",
            "x = (if c: p else: q) ?? 1",
        ),
        ("x = 4 * if c { 2 } else { 3 }", "x = 4 * if c: 2 else: 3"),
        ("x = [if c { 2 } else { 3 }, 4]", "x = [if c: 2 else: 3, 4]"),
        (
            "x = {if c { 2 } else { 3 }: 4}",
            "x = {(if c: 2 else: 3): 4}",
        ),
        (
            "x = (if c { 2 } else { 3 }) * 4",
            "x = (if c: 2 else: 3) * 4",
        ),
        (
            "if (if c { a } else { b }) { f() }",
            "if (if c: a else: b): f()",
        ),
    ] {
        assert_body(&format!("{old}\n"), &format!("{new}\n"));
    }
    let long = "x = if c {\n\tf()\n\t2\n} else {\n\t3\n} * 4\n";
    assert_stays(long);
    assert_eq!(output_of("far-old", FAR_BRANCH), "12\n8\n");
    assert_eq!(
        output_of("far-new", &formatted(FAR_BRANCH).unwrap()),
        "12\n8\n"
    );
}

const FAR_BRANCH: &str = "int f(bool c) {\n\treturn if c { 2 } else { 3 } * 4\n}\n\nvoid main() {\n\tprint(f(false))\n\tprint(f(true))\n}\n";

#[test]
fn some_and_err_stand_without_parentheses_where_they_take_the_same_value() {
    for (old, new) in [
        ("return err(e)", "return err e"),
        ("return err(E.V(1, 2))", "return err E.V(1, 2)"),
        ("return err (e)", "return err e"),
        ("return err(-1)", "return err -1"),
        ("return err(!a)", "return err !a"),
        ("return err([1, 2])", "return err [1, 2]"),
        ("return err({\"a\": 1})", "return err {\"a\": 1}"),
        ("return err(P{x: 1})", "return err P{x: 1}"),
        ("return err(xs[0].n)", "return err xs[0].n"),
        ("return some(err(e))", "return some err e"),
        ("return some(some(e))", "return some some e"),
        ("return err(try f())", "return err try f()"),
        ("print(r == err(e) && a)", "print(r == err e && a)"),
        ("if r == err(e) { f() }", "if r == err e: f()"),
        ("return err(\n\te\n)", "return err(\n\te\n)"),
        ("return err(n + 1)", "return err(n + 1)"),
        ("return err(n < 1)", "return err(n < 1)"),
        ("return err(a && b)", "return err(a && b)"),
        ("return err((a + b).n)", "return err((a + b).n)"),
        ("return err((a))", "return err((a))"),
        (
            "return err(if a { 1 } else { 2 })",
            "return err(if a: 1 else: 2)",
        ),
        ("return err(try f() or g)", "return err(try f() or g)"),
        ("return err(int a: a)", "return err(int a: a)"),
        ("print(err(a) + 1)", "print(err(a) + 1)"),
        ("print(err(a) < 1)", "print(err(a) < 1)"),
        ("print(err(a).b)", "print(err((a).b))"),
        ("return err( // why\n\te)", "return err( // why\n\te)"),
        ("return err(e // why\n)", "return err(e // why\n)"),
        // the `{` would start the body
        ("if r == err(P{x: 1}) { f() }", "if r == err(P{x: 1}): f()"),
        ("while r == err(run) {}", "while r == err(run) {}"),
    ] {
        if new != "print(err((a).b))" {
            assert_body(&format!("{old}\n"), &format!("{new}\n"));
        }
    }
    assert_stays("print(err(a).b)\n");
}

#[test]
fn a_field_with_the_variable_of_its_name_stands_alone() {
    assert_body("p = P{x: x, y: 1}\n", "p = P{x, y: 1}\n");
    assert_body("p = P{x: x}\n", "p = P{x}\n");
    assert_body("p = P{\nx: x,\ny: y }\n", "p = P{\n\tx,\n\ty}\n");
    assert_stays("p = P{x: y, y: x.y, z: (z), w: w + 1}\n");
    assert_stays("p = {x: x}\n");
}

/// A variant goes without its enum only where the compiler accepts it, with the same meaning.
#[test]
fn a_variant_stands_without_its_enum_where_the_place_tells_it() {
    let program = |statement: &str| {
        format!(
            "use std.io\n\nenum Seat {{\n\tFree\n\tTaken\n\tHeld(int days)\n\tRow\n\tLIMIT\n\tsmall\n}}\n\nstruct Row {{\n\tSeat seat\n}}\n\nconst int LIMIT = 3\n\nT same[T](T x): x\n\nSeat id(Seat s): s\n\nvoid!io.IoErr read(): err NotFound(\"p\")\n\nvoid main() {{\n\tSeat s = id(Free)\n{statement}\tprint(\"{{s}} {{LIMIT}} {{read()}}\")\n\tprint(Row{{seat: s}})\n}}\n"
        )
    };
    for (old, new) in [
        ("s = Seat.Free", "s = Free"),
        ("s = Seat.Held(2)", "s = Held(2)"),
        ("s = id(Seat.Free)", "s = id(Free)"),
        ("print(s == Seat.Free)", "print(s == Free)"),
        ("print(s != (Seat.Free))", "print(s != (Free))"),
        ("print([s] == [Seat.Free])", "print([s] == [Free])"),
        ("print(Row{seat: Seat.Free})", "print(Row{seat: Free})"),
        ("s = if s == Seat.Free { Seat.Taken } else { Seat.Free }", "s = if s == Free: Taken else: Free"),
        ("for Seat x in [Seat.Free, Seat.Taken] { print(x) }", "for Seat x in [Free, Taken]: print(x)"),
        ("print(read() == err(io.IoErr.NotFound(\"x\")))", "print(read() == err NotFound(\"x\"))"),
        ("print(Seat.Free)", "print(Seat.Free)"),
        ("print(Seat.Free == s)", "print(Seat.Free == s)"),
        ("print(same(Seat.Free))", "print(same(Seat.Free))"),
        ("print(same([Seat.Free]))", "print(same([Seat.Free]))"),
        (
            "print(same(switch s {\ncase Seat.Free: Seat.Taken\ndefault: Seat.Free\n}))",
            "print(same(switch s {\ncase Free: Seat.Taken\ndefault: Seat.Free\n}))",
        ),
        ("print({\"a\": s} == {\"a\": Seat.Free})", "print({\"a\": s} == {\"a\": Seat.Free})"),
        // a type, a const and a lower case name mean something else or nothing alone
        ("s = Seat.Row", "s = Seat.Row"),
        ("s = Seat.LIMIT", "s = Seat.LIMIT"),
        ("s = Seat.small", "s = Seat.small"),
        ("print(\"{s == Seat.Free}\")", "print(\"{s == Seat.Free}\")"),
        (
            "switch s {\ncase Seat.Free, Seat.Row: print(1)\ncase Seat.Held(n): print(n)\ndefault: print(2)\n}",
            "switch s {\ncase Free, Seat.Row: print(1)\ncase Held(n): print(n)\ndefault: print(2)\n}",
        ),
    ] {
        let lines = |text: &str| text.lines().map(|l| format!("\t{l}\n")).collect::<String>();
        // a second place shows that one name that stays does not hold back the others
        let old = program(&lines(old)).replace("s = id(Free)\n\t", "s = id(Seat.Free)\n\t");
        let new = program(&lines(new));
        dif::compile("main.dif", old.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}\n{old}"));
        assert_layout(&old, &new);
        let (a, b) = (dif::compile("main.dif", old.as_bytes()), dif::compile("main.dif", new.as_bytes()));
        assert_eq!(other_line(&a.unwrap(), &b.unwrap()), None);
        let broken = |text: &str| text.replace("Seat s = id(Seat.Free)", "Seat s = gone(Seat.Free)");
        let untyped = formatted(&broken(&old)).unwrap();
        assert_eq!(untyped.matches("Seat.").count(), old.matches("Seat.").count());
    }
}

#[test]
fn a_variant_with_the_name_of_a_type_parameter_keeps_its_enum() {
    let program = |other: &str| {
        format!(
            "enum E {{ T, U }}\n\nstruct Box[A] {{\n\tA value\n}}\n\nE g[T](T a) {{\n\tprint(a)\n\tE e = {other}\n\tprint(e)\n\treturn E.T\n}}\n\nE Box[U].other() {{\n\tprint(self.value)\n\treturn E.U\n}}\n\nvoid main() {{\n\tprint(g(1))\n\tBox[int] box = Box{{value: 1}}\n\tprint(box.other())\n}}\n"
        )
    };
    let new = program("U");
    dif::compile("main.dif", new.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}"));
    assert_layout(&program("E.U"), &new);
}

#[test]
fn a_comment_in_the_way_keeps_the_long_form() {
    assert_stays("if a { // why\n\treturn 1\n}\n");
    assert_stays("switch x {\ncase 1: // why\n\tf()\ncase 2:\n\t// why\n\tf()\ncase 3:\n\tf()\n\t// why\n}\n");
    assert_stays("switch x {\ncase 1:\n\tf()\n\t// about 1\n// about 2\ncase 2: f()\n}\n");
    assert_stays("switch x {\n// about 1\ncase 1: f() // why\n// about 2\ncase 2: f()\n}\n");
    assert_stays("x = if a { // why\n\t1\n} else {\n\t2\n}\n");
    let function = "int f(int a) {\n\t// why\n\treturn a\n}\n";
    assert_layout(function, function);
    assert_body("if a { return 1 } // why\n", "if a: return 1 // why\n");
}

/// On a line of its own `int a: a + 1` would be a declaration.
#[test]
fn a_function_literal_as_the_value_of_a_branch_stays_on_its_line() {
    let long = "n".repeat(90);
    assert_stays(&format!("g = if a: int q: {long} else: int q: q\n"));
    assert_body(
        &format!("g = switch x {{\ncase 1: int q: {long}\ndefault: h\n}}\n"),
        &format!("g = switch x {{\ncase 1: int q {{\n\treturn {long}\n}}\ndefault: h\n}}\n"),
    );
    assert_stays("g = switch x {\ncase 1: int q {\n\tf()\n\treturn q\n}\ndefault: h\n}\n");
}

/// `{}` stands for a value of type `int`; so does the whole.
const INTS: [&str; 20] = [
    "({})",
    "{} * 2",
    "2 * {}",
    "-{}",
    "if c { {} } else { 3 }",
    "if c { 3 } else { {} }",
    "if c { 1 } else if d { {} } else { 2 }",
    "if c {\nx += 1\n{}\n} else {\n2\n}",
    "add({}, 4)",
    "[{}, 4][0]",
    "{}.min(7)",
    "P{x: {}}.x",
    "{{}: 1}.len()",
    "{1: {}}.len()",
    "(some({}) ?? 5)",
    "calc(int(int q) { return {} })",
    "calc(int q { return {} })",
    "calc(int q {\nint n = {}\nreturn n + q\n})",
    "(switch n {\ncase 1:\n{}\ndefault:\n3\n})",
    "(try half({}) or 1)",
];

/// Statements around a value of type `int`.
const AROUND: [&str; 15] = [
    "x = {}",
    "int y = {}\nprint(y)",
    "if {} > 1 { x = 2 }",
    "if c { x = {} }",
    "if c { x = {} } else { x = 1 }",
    "if c { if d { x = {} } } else { x = 4 }",
    "while x < {} { x += 9 }",
    "while d { if x > {} { break } }",
    "for int i in [{}] { x += i }",
    "for int i in [{}] { if i > 1 { x = i } }",
    "for int i in [1] { if i > 1 { x = {} } else { x = 3 } }",
    "if half(3) == err({}) { x = 1 }",
    "switch half({}) {\ncase ok(v):\nx = v\ncase err(e):\nx = e\n}",
    "each(void(int q) { print({} + q) })",
    "each(int q { print({}) })",
];

const NAMES: &str = "struct P {\n\tint x\n}\n\nint add(int a, int b) {\n\treturn a + b\n}\n\nint calc(int(int) f) {\n\treturn f(3)\n}\n\nvoid each(void(int) f) {\n\tf(2)\n}\n\nint!int half(int n) {\n\tif n % 2 == 1 { return err(n) }\n\treturn n / 2\n}\n\n";

/// Every form inside every other one: where the program compiles, its C stays the same.
#[test]
fn forms_inside_each_other_keep_their_meaning() {
    let mut programs = Vec::new();
    for (outer, inner) in INTS.iter().flat_map(|o| INTS.iter().map(move |i| (o, i))) {
        for (k, around) in AROUND.iter().enumerate() {
            let value = ["n", "1 + n", "(n)", "-1", "add(n, 1)"][(programs.len() + k) % 5];
            let whole = around.replace("{}", &outer.replace("{}", &inner.replace("{}", value)));
            programs.push(format!(
                "{NAMES}void main() {{\nint x = 0\nint n = 1\nbool c = n > x\nbool d = n < x\n{whole}\nprint(\"{{x}} {{n}} {{c}} {{d}}\")\n}}\n"
            ));
        }
    }
    let compiled = |src: &String| {
        let before = compile_shorter(src).ok()?;
        let new = assert_only_forms_change("forms", src);
        let after =
            compile_shorter(&new).unwrap_or_else(|d| panic!("{d:#?}\n{src}\n--- got\n{new}"));
        assert_eq!(other_line(&before, &after), None, "{src}\n--- got\n{new}");
        Some(())
    };
    let count = std::thread::scope(|s| {
        let parts = programs.chunks(programs.len().div_ceil(4));
        let parts: Vec<_> = parts
            .map(|p| s.spawn(move || p.iter().filter_map(compiled).count()))
            .collect();
        parts.into_iter().map(|p| p.join().unwrap()).sum::<usize>()
    });
    println!("{count} of {} programs compile", programs.len());
    assert!(count > 3000, "{count}");
}

const OLD_FORMS: &str = include_str!("fmt/old_forms.dif");
const NEW_FORMS: &str = include_str!("fmt/new_forms.dif");

#[test]
fn every_old_form_becomes_the_canonical_one_and_the_program_compiles() {
    assert_layout(OLD_FORMS, NEW_FORMS);
    compile_shorter(NEW_FORMS).unwrap();
}

/// The `.dif` files of the repository that parse, by path, and the examples of the spec.
fn sources() -> Vec<(String, String)> {
    let mut files = Vec::new();
    for folder in ["bench", "editors", "eval", "examples", "tests"] {
        dif_files(&Path::new(ROOT).join(folder), &mut files);
    }
    files.sort();
    let text = |p: PathBuf| Some((p.display().to_string(), std::fs::read_to_string(&p).ok()?));
    let mut all: Vec<_> = files.into_iter().filter_map(text).collect();
    let spec = std::fs::read_to_string(Path::new(ROOT).join("docs/spec.md")).unwrap();
    for (k, block) in spec.split("\n```dif").skip(1).enumerate() {
        let code = block.split_once('\n').unwrap().1;
        let code = code.split("\n```").next().unwrap();
        all.push((format!("spec example {k}"), format!("{code}\n")));
    }
    all.retain(|(_, src)| parses(src));
    all
}

fn dif_files(folder: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            dif_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "dif") {
            out.push(path);
        }
    }
}

fn parses(src: &str) -> bool {
    let (toks, lexical) = lexer::lex(src);
    lexical.is_empty() && dif::parser::parse(src, &toks, &lexical).1.is_empty()
}

/// The comments without the blanks at their ends, which `dif fmt` removes like all others.
fn comments(src: &str) -> Vec<&str> {
    let all = lexer::comments(src).into_iter();
    all.map(|(a, b)| src[a..b].trim_end_matches([' ', '\t', '\r']))
        .collect()
}

/// `dif fmt` leaves the return type of a function literal; `dif fix` removes it where it is an
/// error, and nothing else here.
fn without_long_literals(src: &str) -> String {
    let found = dif::check_source(src);
    match found.iter().all(|d| d.id == "R26.literal_return_type") {
        true => dif::fix_source("main.dif", src, false).0,
        false => src.to_string(),
    }
}

fn compile_shorter(src: &str) -> Result<String, Vec<dif::diag::Diag>> {
    dif::compile("main.dif", without_long_literals(src).as_bytes())
}

fn assert_only_forms_change(name: &str, src: &str) -> String {
    let once = formatted(src).unwrap_or_else(|d| panic!("{name}: {d:#?}\n{src}"));
    assert_eq!(comments(&once), comments(src), "{name}: comments");
    assert!(parses(&once), "{name}: no longer parses\n{once}");
    let types = dif::check_source(&without_long_literals(&once)).is_empty();
    let (before, after) = (meaning::tree(src, types), meaning::tree(&once, types));
    if before != after {
        let differs = before.lines().zip(after.lines()).find(|(a, b)| a != b);
        panic!("{name}: another meaning, {differs:?}\n{src}\n--- got\n{once}");
    }
    assert_eq!(formatted(&once).unwrap(), once, "{name}: a second run");
    once
}

/// Fails with the first line that differs.
fn assert_same_text(name: &str, got: &str, want: &str, from: &str) {
    if got != want {
        let differs = got.lines().zip(want.lines()).find(|(a, b)| a != b);
        panic!("{name}: {differs:#?}\nfrom\n{from}");
    }
}

/// Small repeatable random numbers.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: u64) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) % below) as usize
    }
}

/// `src` with other white space between the same tokens and comments. Line breaks stay; an
/// indentation of n characters becomes n times `unit`.
fn scattered(src: &str, unit: &str, dice: &mut Dice) -> String {
    let toks = lexer::lex(src).0;
    let toks = toks.iter().filter(|t| !matches!(t.tok, Tok::Nl | Tok::Eof));
    let mut items: Vec<(usize, usize)> = toks
        .map(|t| (t.pos.offset as usize, t.end as usize))
        .collect();
    items.extend(lexer::comments(src));
    items.sort();
    let mut out = String::new();
    let (mut end, mut before) = (0, "");
    for (from, to) in items {
        let (gap, text) = (&src[end..from], &src[from..to]);
        out.push_str(&match gap.rsplit_once('\n') {
            None => blanks(before, text, gap, dice),
            Some((above, indent)) => {
                let edge = before.is_empty()
                    || matches!(before, "{" | "(" | "[")
                    || matches!(text, "}" | ")" | "]");
                let extra = if edge || above.contains('\n') {
                    dice.roll(3)
                } else {
                    0
                };
                let lines = 1 + usize::from(above.contains('\n')) + extra;
                let line_end =
                    ["\n", "\r\n", " \t\n"][dice.roll(if before.starts_with('`') { 2 } else { 3 })];
                line_end.repeat(lines) + &unit.repeat(indent.chars().count())
            }
        });
        out.push_str(text);
        (end, before) = (to, text);
    }
    out + ["", "\n", "\n\n \n"][dice.roll(3)]
}

/// Blanks between two items of one line, none only where the two stay two.
fn blanks(before: &str, text: &str, gap: &str, dice: &mut Dice) -> String {
    if before.starts_with('`') {
        return String::new(); // a blank behind the closing backtick makes it text
    }
    let pair = format!("{before}{text}");
    let (toks, diags) = lexer::lex(&pair);
    let number = before.starts_with(|c: char| c.is_ascii_digit()) && text == ".";
    let apart = toks.len() == 3 && toks[1].pos.offset as usize == before.len() && diags.is_empty();
    let least = usize::from(!gap.is_empty() && (number || !apart) && !text.starts_with("//"));
    [" ", "\t"][dice.roll(2)].repeat(least + dice.roll(3))
}

/// `src` with some of the bodies behind a `:` in braces, and some cases on the next line.
fn in_braces(src: &str, dice: &mut Dice) -> String {
    let toks = lexer::lex(src).0;
    let statement_end = |at: usize| {
        let mut depth = 0;
        let from = toks.partition_point(|t| (t.pos.offset as usize) < at);
        let line_end = toks[from..].iter().position(|t| {
            depth += i32::from(matches!(t.tok, Tok::Op("(" | "[" | "{")));
            depth -= i32::from(matches!(t.tok, Tok::Op(")" | "]" | "}")));
            depth < 0 || depth == 0 && matches!(t.tok, Tok::Nl | Tok::Eof)
        });
        toks[from + line_end.unwrap() - 1].end as usize
    };
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    // the end of a loop that keeps its `:`: an `if` behind it does so too
    let mut kept = None;
    for (k, body) in meaning::bodies(src).into_iter().enumerate() {
        if !src[body.at..].starts_with(':') {
            continue;
        }
        let end = body.end.unwrap_or_else(|| statement_end(body.at));
        if body.end.is_none() && kept == Some(end) || dice.roll(2) == 0 {
            kept = body.end.is_none().then_some(end).or(kept);
        } else {
            edits.push((body.at, 0, format!(" {{ {}", body.word)));
            // of two bodies that end together the inner one closes first
            edits.push((end, usize::MAX - k, " }".into()));
        }
    }
    for pair in toks.windows(2) {
        if matches!(pair[0].tok, Tok::Kw("case" | "default")) && dice.roll(2) == 0 {
            let colon = case_colon(&toks, pair[0].pos.offset).filter(|&at| {
                let next = toks.partition_point(|t| t.pos.offset as usize <= at);
                let literal = matches!(toks[next + 1].tok, Tok::Ident(_));
                src[at..].starts_with(": ") && !literal
            });
            edits.extend(colon.map(|at| (at, 1, ":\n".into())));
        }
    }
    edits.sort();
    let mut out = String::new();
    let mut done = 0;
    for (at, place, text) in edits {
        out.push_str(&src[done..at]);
        out.push_str(&text);
        done = if place <= 1 { at + 1 } else { at };
    }
    out + &src[done..]
}

fn case_colon(toks: &[lexer::Token], case: u32) -> Option<usize> {
    let mut depth = 0;
    let behind = toks.iter().skip_while(|t| t.pos.offset <= case);
    for t in behind {
        match t.tok {
            Tok::Op("(") => depth += 1,
            Tok::Op(")") => depth -= 1,
            Tok::Op(":") if depth == 0 => return Some(t.pos.offset as usize),
            _ => {}
        }
    }
    None
}

/// A text in the layout with some of its forms changed back: bodies behind a `:` in braces,
/// blocks and brackets broken or joined, headers in parentheses, no comma before a closing bracket on its own line.
fn reshaped(src: &str, headers: bool, dice: &mut Dice) -> String {
    let src = &in_braces(src, dice)[..];
    let toks: Vec<(usize, usize)> = (lexer::lex(src).0.iter())
        .filter(|t| !matches!(t.tok, Tok::Nl | Tok::Eof))
        .map(|t| (t.pos.offset as usize, t.end as usize))
        .collect();
    let text = |k: usize| toks.get(k).map_or("", |&(a, b)| &src[a..b]);
    let gap = |k: usize| toks.get(k + 1).map_or("\n", |next| &src[toks[k].1..next.0]);
    let in_enum = |k: usize| {
        let line = src[..toks[k].0].rfind('\n').map_or(0, |i| i + 1);
        src[line..].starts_with("enum") || src[line..].starts_with("pub enum")
    };
    let mut gaps: Vec<String> = (0..toks.len()).map(|k| gap(k).to_string()).collect();
    let mut dropped = vec![false; toks.len()];
    let mut parens = vec![""; toks.len() + 1];
    for k in 0..toks.len() {
        if text(k) == "{" && gap(k) == " " && !in_enum(k) && dice.roll(2) == 0 {
            gaps[k] = "\n".into();
        }
        if text(k + 1) == "}" && gap(k) == " " && !in_enum(k) && dice.roll(2) == 0 {
            gaps[k] = "\n".into();
        }
        let line = |k: usize| gap(k).starts_with('\n') && gap(k).trim().is_empty();
        if text(k) == "," && line(k) && matches!(text(k + 1), ")" | "]" | "}") {
            dropped[k] = dice.roll(2) == 0;
        }
        if text(k) == "{" && text(k + 1) != "}" && line(k) && k > 0 && gap(k - 1) == " " {
            let end = (k + 1..toks.len()).find(|&j| !matches!(gap(j), "" | " "));
            let one = end.filter(|&e| text(e + 1) == "}" && line(e));
            let header = src[..toks[k].0].rsplit('\n').next().unwrap();
            let fields = ["struct ", "enum ", "extern "]
                .iter()
                .any(|word| header.contains(word));
            if let Some(end) = one.filter(|_| !fields && !header.contains("switch ")) {
                if !text(end).starts_with('`') && dice.roll(2) == 0 {
                    (gaps[k], gaps[end]) = (" ".into(), " ".into());
                }
            }
        }
        if matches!(text(k), "if" | "while" | "in" | "switch") {
            let (mut depth, mut j) = (0, k + 1);
            while !(depth == 0 && matches!(text(j), "{" | ":")) {
                depth += i32::from(matches!(text(j), "(" | "[" | "{"));
                depth -= i32::from(matches!(text(j), ")" | "]" | "}"));
                j += 1;
            }
            let one_line = (k..j).all(|k| !gap(k).contains('\n'));
            // `for T x in (try xs)` means something else
            let per_element = text(k) == "in" && text(k + 1) == "try";
            if headers && !per_element && one_line && dice.roll(2) == 0 {
                parens[k + 1] = "(";
                parens[j] = ")";
            }
        }
    }
    let mut out = src[..toks.first().map_or(0, |t| t.0)].to_string();
    for k in 0..toks.len() {
        if parens[k] == "(" {
            out.push('(');
        }
        out.push_str(if dropped[k] { "" } else { text(k) });
        if parens[k + 1] == ")" {
            out.push(')');
        }
        out.push_str(&gaps[k]);
    }
    out
}

#[test]
fn the_layout_does_not_depend_on_the_forms_it_starts_from() {
    let mut changed = 0;
    let sources = sources();
    for (k, (name, src)) in sources.iter().enumerate() {
        let want = formatted(src).unwrap();
        let mut dice = Dice(k as u64);
        for _ in 0..3 {
            let other = reshaped(&want, true, &mut dice);
            assert!(parses(&other), "{name}\n{other}");
            let got = assert_only_forms_change(name, &other);
            assert_same_text(name, &got, &want, &other);
            changed += usize::from(other != want);
        }
    }
    println!("{changed} texts in other forms");
    assert!(changed > sources.len());
}

#[test]
fn only_forms_change_in_every_source_and_the_layout_ignores_the_old_one() {
    let sources = sources();
    assert!(sources.len() >= 300, "{}", sources.len());
    let mut moved = 0;
    for (k, (name, src)) in sources.iter().enumerate() {
        let want = assert_only_forms_change(name, src);
        let mut dice = Dice(k as u64);
        for _ in 0..3 {
            let wide = scattered(src, "   ", &mut dice);
            assert!(tokens::same(&wide, src), "{name}, scattered:\n{wide}");
            let got = assert_only_forms_change(name, &wide);
            assert_same_text(name, &got, &want, &wide);
            // without indentation a comment above a `case` may move, nothing else
            assert_only_forms_change(name, &scattered(src, "", &mut dice));
            moved += usize::from(wide != want);
        }
    }
    println!("{} sources, {moved} scattered texts", sources.len());
    assert!(moved > 2 * sources.len());
}

const EVERY_FORM: &str = include_str!("fmt/every_form.dif");

/// A comment behind every token, once at the end of the line and once on a line of its own.
/// Where a line break ends a statement too early, the text no longer parses and stays as it is.
#[test]
fn a_comment_at_every_token_boundary_survives() {
    let laid_out = assert_only_forms_change("every_form", EVERY_FORM);
    assert_eq!(laid_out, EVERY_FORM, "the sample is written in the layout");
    comments_everywhere(EVERY_FORM);
    comments_everywhere(OLD_FORMS);
}

fn comments_everywhere(sample: &str) {
    let toks = lexer::lex(sample).0;
    let (mut kept, mut refused) = (0, 0);
    let ends = toks
        .iter()
        .filter(|t| t.tok != Tok::Nl)
        .map(|t| t.end as usize);
    for end in std::iter::once(0).chain(ends) {
        for comment in [" // here\n", "\n// here\n", "\n\n   // here\n\n"] {
            let src = format!("{}{comment}{}", &sample[..end], &sample[end..]);
            if parses(&src) {
                kept += 1;
                let out = assert_only_forms_change(&format!("comment at {end}"), &src);
                assert_eq!(out.matches("// here").count(), 1);
            } else {
                refused += 1;
                assert!(formatted(&src).is_err());
            }
        }
    }
    println!("{kept} comments kept, {refused} texts with a syntax error");
    assert!(kept >= 250, "{kept} {refused}");
}

/// Every token of the sample left out once and written twice once.
#[test]
fn a_text_with_one_token_less_or_more_is_refused_or_keeps_its_tokens() {
    let (mut laid_out, mut refused) = (0, 0);
    for sample in [EVERY_FORM, OLD_FORMS] {
        one_token_changed(sample, &mut laid_out, &mut refused);
    }
    println!("{laid_out} changed texts laid out, {refused} refused");
    assert!(laid_out > 100 && refused > 400, "{laid_out} {refused}");
}

fn one_token_changed(sample: &str, laid_out: &mut usize, refused: &mut usize) {
    let toks = lexer::lex(sample).0;
    for token in toks.iter().filter(|t| t.tok != Tok::Eof) {
        let (from, to) = (token.pos.offset as usize, token.end as usize);
        let (before, behind) = (&sample[..from], &sample[to..]);
        let twice = format!("{} {}", &sample[..to], &sample[from..]);
        for changed in [format!("{before}{behind}"), twice] {
            if parses(&changed) {
                *laid_out += 1;
                assert_only_forms_change("one token changed", &changed);
            } else {
                *refused += 1;
                assert!(formatted(&changed).is_err());
            }
        }
    }
}

/// Runs of decimal name as `#`: lines and columns move with the layout.
fn masked(c: &str) -> String {
    let mut out = String::new();
    for ch in c.chars() {
        if !ch.is_ascii_digit() {
            out.push(ch);
        } else if !out.ends_with('#') {
            out.push('#');
        }
    }
    out
}

/// Every program of the repository without errors, as its files; the start file is `main.dif`.
fn programs() -> Vec<(String, HashMap<String, String>)> {
    let root = Path::new(ROOT);
    let mut all = Vec::new();
    let mut single = Vec::new();
    for folder in ["examples", "tests/ok", "eval"] {
        dif_files(&root.join(folder), &mut single);
    }
    for path in single {
        let src = std::fs::read_to_string(&path).unwrap();
        all.push((
            path.display().to_string(),
            HashMap::from([("main.dif".to_string(), src)]),
        ));
    }
    for case in std::fs::read_dir(root.join("tests/modules")).unwrap() {
        let case = case.unwrap().path();
        let mut files = Vec::new();
        dif_files(&case, &mut files);
        let name = |p: &Path| p.strip_prefix(&case).unwrap().display().to_string();
        let texts = files
            .iter()
            .filter_map(|p| Some((name(p), std::fs::read_to_string(p).ok()?)));
        all.push((case.display().to_string(), texts.collect()));
    }
    all.retain(|(_, files)| files.contains_key("main.dif") && c_of(files).is_some());
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

fn modules_of(files: &HashMap<String, String>) -> Memory {
    let bytes = |(k, v): (&String, &String)| (k.clone(), v.clone().into_bytes());
    Memory(files.iter().map(bytes).collect())
}

fn c_of(files: &HashMap<String, String>) -> Option<String> {
    let start = Start::single("main.dif", files["main.dif"].as_bytes());
    dif::compile_program(&start, &modules_of(files)).ok()
}

/// The first line that differs in two C texts, numbers aside.
fn other_line(a: &str, b: &str) -> Option<String> {
    let (a, b) = (masked(a), masked(b));
    let mut lines = a.lines().zip(b.lines());
    let differs = lines.find(|(a, b)| a != b && !same_fields(a, b));
    let shown = differs.map(|(a, b)| format!("{a}\n{b}"));
    shown.or_else(|| (a.lines().count() != b.lines().count()).then(|| "one is longer".into()))
}

/// Two lines that set the fields of a struct in another order.
fn same_fields(a: &str, b: &str) -> bool {
    let parts = |line: &str| {
        let mut parts: Vec<String> = line
            .split([';', '{', '}'])
            .map(|p| p.trim().into())
            .collect();
        parts.sort();
        parts
    };
    a.contains(".f_") && parts(a) == parts(b)
}

/// `programs`, every other `.dif` file of the repository that compiles alone, and the valid
/// examples of the documents.
fn all_programs() -> Vec<(String, HashMap<String, String>)> {
    let mut all = programs();
    let known: HashSet<String> = all.iter().map(|p| p.0.clone()).collect();
    let paths = repository_files()
        .into_iter()
        .filter(|p| !p.starts_with(MODULE_CASES));
    for path in paths {
        let name = Path::new(ROOT).join(&path).display().to_string();
        let text = std::fs::read_to_string(&name);
        if let (false, Ok(src)) = (known.contains(&name), text) {
            all.push((name, HashMap::from([("main.dif".to_string(), src)])));
        }
    }
    for doc in ["docs/spec.md", "README.md", "README.de.md", "llms.txt"] {
        for (line, _, src, modules) in valid_blocks(doc) {
            let modules = modules.0.into_iter();
            let mut files: HashMap<String, String> = modules.map(|(k, v)| (k, text(&v))).collect();
            files.insert("main.dif".into(), src);
            all.push((format!("{doc}:{line}"), files));
        }
    }
    all.retain(|(_, files)| codes(files).iter().any(Option::is_some));
    all
}

/// The C of the program and that of its tests; a failing `expect` prints its condition as it is
/// written, so that text is left out.
fn codes(files: &HashMap<String, String>) -> [Option<String>; 2] {
    let start = Start::single("main.dif", files["main.dif"].as_bytes());
    let tests = dif::tests_code(&start, &modules_of(files));
    let tests = tests.ok().filter(|(_, tests)| !tests.is_empty());
    [
        c_of(files),
        tests.map(|(code, _)| without_operand_texts(&code.whole())),
    ]
}

fn without_operand_texts(c: &str) -> String {
    let line = |line: &str| match line.contains("dif_expect_fail(") {
        // a text between escaped quotes stays and is compared, too
        true => line.split('"').step_by(2).collect(),
        false => line.to_string(),
    };
    c.lines().map(|l| line(l) + "\n").collect()
}

/// Every file of a program as `dif fmt` writes it where it finds the others; one that is broken
/// on purpose stays.
fn all_formatted(files: &HashMap<String, String>) -> HashMap<String, String> {
    let modules = modules_of(files);
    let format = |(path, src): (&String, &String)| {
        let start = Start::single(path, src.as_bytes());
        let new = dif::format_program(&start, &modules).unwrap_or(src.clone());
        (path.clone(), new)
    };
    files.iter().map(format).collect()
}

#[test]
fn the_c_of_every_program_stays_the_same_but_for_numbers() {
    let programs = all_programs();
    let (mut changed, mut examples) = (0, 0);
    for (name, files) in &programs {
        let new = all_formatted(files);
        for (before, after) in codes(files).iter().zip(codes(&new)) {
            let Some(before) = before else { continue };
            let after = after.unwrap_or_else(|| panic!("{name}: no longer compiles\n{new:#?}"));
            assert_eq!(other_line(before, &after), None, "{name}");
        }
        changed += usize::from(new != *files);
        examples += usize::from(name.contains(':'));
    }
    println!(
        "{} programs, {changed} changed, {examples} examples",
        programs.len()
    );
    assert!(
        programs.len() >= 240 && examples >= 90,
        "{} {examples}",
        programs.len()
    );
}

/// Backwards from the layout: a program with other blocks and commas makes the same C.
/// Parentheses around a header are left to `ok_programs_mean_the_same_with_headers_in_parentheses`.
#[test]
fn the_c_of_every_program_is_the_same_with_other_blocks_and_commas() {
    let mut changed = 0;
    for (k, (name, mut files)) in programs().into_iter().enumerate() {
        let want = formatted(&files["main.dif"]).unwrap();
        for round in 0..3 {
            files.insert("main.dif".into(), want.clone());
            let before = c_of(&files).unwrap();
            let other = reshaped(&want, false, &mut Dice((3 * k + round) as u64));
            changed += usize::from(other != want);
            files.insert("main.dif".into(), other.clone());
            let after =
                c_of(&files).unwrap_or_else(|| panic!("{name}: no longer compiles\n{other}"));
            assert_eq!(other_line(&before, &after), None, "{name}");
        }
    }
    println!("{changed} programs with other blocks and commas");
    assert!(changed > 100);
}

fn output_of(name: &str, src: &str) -> String {
    let c = dif::compile("main.dif", src.as_bytes()).unwrap_or_else(|d| panic!("{name}: {d:#?}"));
    let ran = run_c(name, &c);
    assert_eq!((ran.1, ran.2), (String::new(), Some(0)), "{name}");
    ran.0
}

/// What the program prints on both channels, and its exit code.
fn run_c(name: &str, c: &str) -> (String, String, Option<i32>) {
    let dir = fresh_dir(&format!("run-{name}"));
    let (c_file, exe) = (dir.join("main.c"), dir.join("main"));
    std::fs::write(&c_file, c).unwrap();
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let built = Command::new(cc)
        .args(["-std=c11", "-O0", "-o"])
        .args([&exe, &c_file])
        .arg("-lm")
        .output()
        .unwrap();
    assert!(built.status.success(), "{name}: {}", text(&built.stderr));
    let mut run = Command::new(&exe);
    let ran = run.current_dir(&dir).stdin(Stdio::null()).output().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    (text(&ran.stdout), text(&ran.stderr), ran.status.code())
}

/// The programs that print lines and columns of their source (`fn@main.dif:29:9`): a block that
/// moves to one line moves what follows, so their numbers are not compared.
const PRINTS_POSITIONS: [&str; 2] = ["fn_values", "generic_nested_types"];

/// The programs start from a scattered text, so that the layout has something to do.
#[test]
fn ok_programs_print_the_same_after_formatting() {
    let mut files = Vec::new();
    dif_files(&Path::new(ROOT).join("tests/ok"), &mut files);
    assert!(files.len() >= 80);
    let run = |path: &PathBuf| {
        let name = path.file_stem().unwrap().to_str().unwrap();
        let src = std::fs::read_to_string(path).unwrap();
        let new = formatted(&scattered(&src, "  ", &mut Dice(7))).unwrap();
        let want = std::fs::read_to_string(path.with_extension("out")).unwrap();
        let got = output_of(name, &new);
        let same = got == want || PRINTS_POSITIONS.contains(&name) && masked(&got) == masked(&want);
        (!same).then(|| name.to_string())
    };
    let wrong: Vec<String> = std::thread::scope(|s| {
        let parts = files.chunks(files.len().div_ceil(4));
        let parts: Vec<_> = parts
            .map(|p| s.spawn(|| p.iter().filter_map(run).collect::<Vec<_>>()))
            .collect();
        parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
    });
    assert_eq!(wrong, Vec::<String>::new());
}

/// The compiler reads some headers only without parentheses in a special way: `range(n)` without
/// a list, `x > 0` as a bound, `while true` as endless. The C differs then, so these programs run.
#[test]
fn ok_programs_mean_the_same_with_headers_in_parentheses() {
    let mut files = Vec::new();
    dif_files(&Path::new(ROOT).join("tests/ok"), &mut files);
    files.sort();
    let (mut ran, mut refused) = (0, Vec::new());
    for (k, path) in files.iter().enumerate() {
        let name = path.file_stem().unwrap().to_str().unwrap();
        let new = formatted(&std::fs::read_to_string(path).unwrap()).unwrap();
        let old = reshaped(&new, true, &mut Dice(k as u64));
        assert_same_text(name, &formatted(&old).unwrap(), &new, &old);
        let c = |src: &str| dif::compile("main.dif", src.as_bytes());
        match c(&old) {
            Err(_) => refused.push(name.to_string()),
            Ok(old_c) if masked(&old_c) == masked(&c(&new).unwrap()) => {}
            Ok(_) => {
                ran += 1;
                let want = std::fs::read_to_string(path.with_extension("out")).unwrap();
                let got = output_of(&format!("{name}-parentheses"), &old);
                assert_eq!(masked(&got), masked(&want), "{name}");
            }
        }
    }
    println!("{ran} programs ran, {refused:?} compile only without the parentheses");
    assert!(ran > 10 && refused.len() < 5, "{ran} {refused:?}");
}

fn fresh_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("fmt-{name}"));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).unwrap();
    }
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `dif <args>` in `dir`, with `input` on stdin; returns (stdout, stderr, exit code).
fn dif(dir: &Path, args: &[&str], input: &str) -> (String, String, i32) {
    let mut child = dif_command::dif()
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // a wrong call ends without reading
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    let out = child.wait_with_output().unwrap();
    (
        text(&out.stdout),
        text(&out.stderr),
        out.status.code().unwrap_or(-1),
    )
}

fn said(stdout: &str, code: i32) -> (String, String, i32) {
    (stdout.to_string(), String::new(), code)
}

const MESSY: &str = "void main(){\n  print( 1 )\n}\n";
const TIDY: &str = "void main(): print(1)\n";

#[test]
fn command_writes_and_names_only_the_files_that_change() {
    let dir = fresh_dir("folder");
    std::fs::create_dir(dir.join("sub")).unwrap();
    for (name, src) in [
        ("b.dif", MESSY),
        ("sub/a.dif", MESSY),
        ("tidy.dif", TIDY),
        ("no.txt", MESSY),
    ] {
        std::fs::write(dir.join(name), src).unwrap();
    }
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
    let differ = said("not formatted b.dif\nnot formatted sub/a.dif\n", 1);
    assert_eq!(dif(&dir, &["fmt", "--check", "."], ""), differ);
    assert_eq!(
        (read("b.dif"), read("sub/a.dif")),
        (MESSY.to_string(), MESSY.to_string())
    );
    let old = std::fs::metadata(dir.join("tidy.dif")).unwrap().ino();
    assert_eq!(
        dif(&dir, &["fmt", "."], ""),
        said("formatted b.dif\nformatted sub/a.dif\n", 0)
    );
    assert_eq!(
        (read("b.dif"), read("sub/a.dif")),
        (TIDY.to_string(), TIDY.to_string())
    );
    assert_eq!(read("no.txt"), MESSY);
    assert_eq!(
        std::fs::metadata(dir.join("tidy.dif")).unwrap().ino(),
        old,
        "not written"
    );
    assert_eq!(dif(&dir, &["fmt", "--check", "."], ""), said("", 0));
    assert_eq!(dif(&dir, &["fmt", "b.dif"], ""), said("", 0));
}

#[test]
fn command_lays_out_standard_input() {
    let dir = fresh_dir("stdin");
    assert_eq!(dif(&dir, &["fmt", "-"], MESSY), said(TIDY, 0));
    assert_eq!(dif(&dir, &["fmt", "-"], TIDY), said(TIDY, 0));
    assert_eq!(
        dif(&dir, &["fmt", "-", "--check"], MESSY),
        said("not formatted <stdin>\n", 1)
    );
    assert_eq!(dif(&dir, &["fmt", "--check", "-"], TIDY), said("", 0));
    let error = "<stdin>:1:12: error[S1]: this block is never closed\n  hint: add `}`\n";
    let want = (String::new(), error.to_string(), 1);
    assert_eq!(
        dif(&dir, &["fmt", "-"], "void main(){\n  print( 1 )\n"),
        want
    );
}

#[test]
fn command_leaves_a_file_with_a_lexical_or_syntax_error_alone() {
    let dir = fresh_dir("errors");
    let broken = [
        "void main(){\n  print( 1 )\n",
        "void main(){\n  int x  = 08\n}\n",
        "void main(){\n  var x  = 1\n}\n",
    ];
    for (args, src) in [["fmt", "a.dif"], ["fmt", "."]]
        .iter()
        .flat_map(|a| broken.map(|b| (a, b)))
    {
        std::fs::write(dir.join("a.dif"), src).unwrap();
        let (out, err, code) = dif(&dir, args, "");
        assert_eq!((out, code), (String::new(), 1), "{src}");
        assert_eq!(err, dif(&dir, &["check", "a.dif"], "").1);
        assert!(!err.is_empty());
        assert_eq!(std::fs::read_to_string(dir.join("a.dif")).unwrap(), src);
    }
    std::fs::write(dir.join("a.dif"), b"void main( ) {}\n// \xff\n").unwrap();
    let (_, err, code) = dif(&dir, &["fmt", "a.dif"], "");
    assert_eq!((err, code), (dif(&dir, &["check", "a.dif"], "").1, 1));
    assert_eq!(
        std::fs::read(dir.join("a.dif")).unwrap(),
        b"void main( ) {}\n// \xff\n"
    );
    // the other files of a folder are laid out all the same
    std::fs::write(dir.join("b.dif"), MESSY).unwrap();
    let (out, _, code) = dif(&dir, &["fmt", "."], "");
    assert_eq!((out.as_str(), code), ("formatted b.dif\n", 1));
}

#[test]
fn command_formats_a_file_with_errors_in_names_types_or_modules() {
    let dir = fresh_dir("type-errors");
    let src = "use  gone\nvoid main(){\n  int x  = \"a\"+y\n}\n";
    std::fs::write(dir.join("a.dif"), src).unwrap();
    assert_eq!(
        dif(&dir, &["fmt", "a.dif"], ""),
        said("formatted a.dif\n", 0)
    );
    let want = "use gone\nvoid main() {\n\tint x = \"a\" + y\n}\n";
    assert_eq!(std::fs::read_to_string(dir.join("a.dif")).unwrap(), want);
}

#[test]
fn command_reports_the_errors_of_the_named_file_only() {
    let dir = fresh_dir("broken-module");
    std::fs::write(dir.join("a.dif"), "use b\nvoid main(){\n  var x  = 1\n}\n").unwrap();
    std::fs::write(dir.join("b.dif"), "void f( {}\n").unwrap();
    let (out, err, code) = dif(&dir, &["fmt", "a.dif"], "");
    assert_eq!((out.as_str(), code), ("", 1));
    assert!(err.starts_with("a.dif:3:"), "{err}");
    assert!(!err.contains("b.dif"), "{err}");
    assert!(dif(&dir, &["check", "a.dif"], "").1.contains("b.dif"));
}

#[test]
fn command_names_the_files_of_a_folder_in_order() {
    let dir = fresh_dir("order");
    let names: Vec<String> = (10..40).map(|k| format!("f{k}.dif")).collect();
    for name in names.iter().rev() {
        std::fs::write(dir.join(name), MESSY).unwrap();
    }
    let want: String = names.iter().map(|n| format!("formatted {n}\n")).collect();
    assert_eq!(dif(&dir, &["fmt", "."], ""), said(&want, 0));
}

#[test]
fn command_exit_2() {
    let dir = fresh_dir("usage");
    for args in [
        &["fmt"][..],
        &["fmt", "a.dif", "b.dif"],
        &["fmt", "--hints", "a.dif"],
    ] {
        let (out, err, code) = dif(&dir, args, "");
        assert_eq!((out.as_str(), code), ("", 2), "{args:?}");
        assert!(
            err.contains("dif fmt [--check] <file.dif | dir | ->"),
            "{err}"
        );
    }
    let (out, err, code) = dif(&dir, &["fmt", "gone.dif"], "");
    assert_eq!((out.as_str(), code), ("", 2));
    assert!(err.starts_with("dif: cannot read gone.dif: "), "{err}");
}

#[test]
fn command_keeps_mode_and_link_and_does_not_write_a_read_only_file() {
    let dir = fresh_dir("modes");
    let file = dir.join("real.dif");
    let set_mode = |mode| std::fs::set_permissions(&file, Permissions::from_mode(mode)).unwrap();
    std::fs::write(&file, MESSY).unwrap();
    set_mode(0o640);
    symlink("real.dif", dir.join("link.dif")).unwrap();
    assert_eq!(
        dif(&dir, &["fmt", "link.dif"], ""),
        said("formatted link.dif\n", 0)
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), TIDY);
    assert_eq!(std::fs::metadata(&file).unwrap().mode() & 0o777, 0o640);
    assert!(dir.join("link.dif").is_symlink());

    std::fs::write(&file, MESSY).unwrap();
    set_mode(0o440);
    if std::fs::OpenOptions::new().write(true).open(&file).is_ok() {
        return; // root may write every file
    }
    let refused = "dif: cannot write real.dif: file is read-only\n".to_string();
    assert_eq!(
        dif(&dir, &["fmt", "real.dif"], ""),
        (String::new(), refused, 2)
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), MESSY);
    assert_eq!(
        dif(&dir, &["fmt", "--check", "real.dif"], ""),
        said("not formatted real.dif\n", 1)
    );
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        2,
        "no temporary file stays"
    );
}

#[test]
fn strings_keep_every_byte_and_line_ends_outside_become_lf() {
    let raw = "`\r\n   two  spaces // no comment\t\r\n\r\n   `";
    let texts = [
        "\"a  { x+1 }\\u{1F600}\t// \"",
        "\"{ f( y ,'b' ) }\"",
        "'\\u{41}'",
        raw,
    ];
    let [a, b, c, d] = texts;
    let src = format!("void f(){{\r\n  g({a},{b} ,{c})// c \r\n\r\n\r\n  s={d}\r\n}}\r\n");
    let want = format!("void f() {{\n\tg({a}, {b}, {c}) // c\n\n\ts = {d}\n}}\n");
    assert_layout(&src, &want);
}

const TYPES: &str = "\
struct P {
	?int x
	int y = 0
}

struct Box[T] {
	T v
	int n
}

void Box[T].put(mut self, T v): self.v = v

struct Defaults {
	int a = make(1)
	int b = 2
}

struct Outer {
	Defaults first
	int second
}

struct Named {
	int n
	str text
}

enum E { Bad, Of(?int v) }

enum Tree[T] { Leaf(T v), Maybe(?T v), Plain(?int v) }

typedef ?int Perhaps

int make(int n): 6 / n

?int give(?int a): a

T same[T](T x): x

T first[T](?T a, T b, ?int c) {
	print(c)
	return a ?? b
}

?int!E both(?int n): n

B call[B](B() f): f()

";

/// The statement in a function where these names are declared: `a`, `n`, `xs`, `m` and `p`.
fn with_types(statement: &str) -> String {
    let names =
        "\t?int a = none\n\tint n = 1\n\t[]?int xs = []\n\tmap[str]?int m = {}\n\tP p = P{x: a}\n";
    let names = format!("{names}\tprint(\"{{a}} {{n}} {{xs}} {{m}} {{p}}\")\n");
    let tail = "\tprint(\"{a} {n} {xs} {m} {p}\")\n";
    let statement: String = statement.lines().map(|l| format!("\t{l}\n")).collect();
    format!("{TYPES}void main() {{\n{names}{statement}{tail}}}\n")
}

fn assert_typed(old: &str, new: &str) {
    let (old, new) = (with_types(old), with_types(new));
    compile_shorter(&old).unwrap_or_else(|d| panic!("{d:#?}\n{old}"));
    assert_layout(&old, &new);
    compile_shorter(&new).unwrap_or_else(|d| panic!("{d:#?}\n{new}"));
}

/// The statement stays although another one in the same function changes.
fn assert_typed_stays(statement: &str) {
    let next_to = |other: &str| format!("{statement}\n?int other = {other}\nprint(other)");
    assert_typed(&next_to("some(1)"), &next_to("1"));
}

#[test]
fn some_at_a_target_of_an_optional_type_becomes_its_value() {
    for (old, new) in [
        // declaration, assignment, argument, `return`
        ("?int d = some(3)", "?int d = 3"),
        ("const ?int D = some(3)", "const ?int D = 3"),
        ("a = some(n + 1)", "a = n + 1"),
        ("xs[0] = some(3)", "xs[0] = 3"),
        ("m[\"k\"] = some(3)", "m[\"k\"] = 3"),
        ("p.x = some(3)", "p.x = 3"),
        ("a = give(some(3))", "a = give(3)"),
        ("xs.push(some(3))", "xs.push(3)"),
        ("?int(int) f = int q: some q", "?int(int) f = int q: q"),
        (
            "?int(int) f = ?int(int q) { return some(q) }",
            "?int(int) f = ?int(int q) { return q }",
        ),
        (
            "?int!E(int) f = ?int!E(int q) { return some(q) }",
            "?int!E(int) f = ?int!E(int q) { return q }",
        ),
        ("print(first(none, 1, some(2)))", "print(first(none, 1, 2))"),
        // a branch, a field, an element, the value of a variant
        (
            "a = if n > 0 { some(1) } else if n < 0 { some(2) } else { none }",
            "a = if n > 0: 1 else if n < 0: 2 else: none",
        ),
        ("p = P{x: some(3)}", "p = P{x: 3}"),
        ("print(P{x: some(3)} == p)", "print(P{x: 3} == p)"),
        ("print(same(P{x: some(3)}))", "print(same(P{x: 3}))"),
        (
            "Box[?int] b = Box{v: some(3), n: 1}",
            "Box[?int] b = Box{v: 3, n: 1}",
        ),
        (
            "Box[?int] b = Box{v: a, n: 1}\nb.put(some(3))\nprint(b)",
            "Box[?int] b = Box{v: a, n: 1}\nb.put(3)\nprint(b)",
        ),
        ("xs = [some(1), none, some(n)]", "xs = [1, none, n]"),
        ("xs = repeat(some(1), 3)", "xs = repeat(1, 3)"),
        (
            "m = {\"a\": some(1), \"b\": none}",
            "m = {\"a\": 1, \"b\": none}",
        ),
        ("E e = E.Of(some(3))", "E e = Of(3)"),
        (
            "Tree[int] t = Tree.Plain(some(3))",
            "Tree[int] t = Plain(3)",
        ),
        // without its enum the variant takes its type from the place alone
        (
            "Tree[?int] t = Tree.Leaf(some(3))",
            "Tree[?int] t = Leaf(3)",
        ),
        (
            "Tree[int] t = Tree.Maybe(some(3))",
            "Tree[int] t = Maybe(3)",
        ),
        // one inside the other
        ("?P q = some(P{y: 1, x: some(2)})", "?P q = P{x: 2, y: 1}"),
        ("?[]?int q = some([some(1), a])", "?[]?int q = [1, a]"),
        // parentheses, line breaks and numbers
        ("a = (some(3))", "a = (3)"),
        ("a = some((3))", "a = (3)"),
        ("a = some(\n\t3\n)", "a = 3"),
        ("a = give(some(\n\t3\n))", "a = give(3)"),
        ("?str s = some(`\n\ta\n\t`)", "?str s = `\n\ta\n\t`"),
        ("?f64 h = some(1)", "?f64 h = 1"),
        ("?f64 h = some(-5)", "?f64 h = -5"),
        ("?f64 h = some(1.0 / 2.0)", "?f64 h = 1.0 / 2.0"),
    ] {
        let used = |s: &str| {
            if let Some(name) = declared(s) {
                format!("{s}\nprint({name})")
            } else {
                s.into()
            }
        };
        assert_typed(&used(old), &used(new));
    }
}

#[test]
fn some_changes_in_a_file_without_struct_literals() {
    assert_layout(
        "void main() {\n?int a = some(1)\nprint(a)\n}\n",
        "void main() {\n\t?int a = 1\n\tprint(a)\n}\n",
    );
}

/// The name that a line declares, if it is no name of `with_types`; a function has no text.
fn declared(line: &str) -> Option<String> {
    let (left, _) = line.split_once(" = ")?;
    let (ty, name) = left.rsplit_once(' ')?;
    (!ty.ends_with(')')).then(|| name.to_string())
}

#[test]
fn some_stays_where_its_value_alone_would_mean_something_else() {
    for line in [
        // no place, or the operand of a comparison
        "print(some 3)",
        "print(a == some 3)",
        "print(some 3 != a)",
        "print(a == (some 3))",
        "print(a == if n > 0: some 3 else: none)",
        "print(xs == [some 3])",
        "print([some 3, a])",
        "print(Tree.Leaf(a) == Tree.Leaf(some 3))",
        // the argument tells a type parameter
        "print(same(some 3))",
        "print(same((some 3)))",
        "print(same(if n > 0: some 3 else: a))",
        "print(same([some 3]))",
        "print(same([[some 3]]))",
        "print(same({\"k\": some 3}))",
        "print(same(repeat(some 3, 2)))",
        "print(same(if n > 0: some 3 else: none))",
        "print(same(switch n {\ncase 1: some 3\ndefault: none\n}))",
        "print(first(some 3, 1, none))",
        // the value of a function literal tells a type parameter
        "print(call((): some 3))",
        "print(call((): [some 3]))",
        "print(call((): call((): some 3)))",
        "print(call((): if n > 0: some 3 else: none))",
        "print(call(() {\n\tif n > 0: return some 3\n\treturn a\n}))",
        "print([1].map(int q: some q))",
        // `??T` and `?(T!E)`
        "?Perhaps d = some 3\nprint(d)",
        "?(int!E) d = some 3\nprint(d)",
        "?(int!E) d = some err Bad\nprint(d)",
        // no target of R12
        "a = (both(none) ?? some 3)",
        "int!Perhaps d = err some 3\nprint(d)",
        "?int!Perhaps(int) f = ?int!Perhaps(int q) { return try both(q) or some 3 }\nprint(f(1))",
        // a calculation of `int` would become one of `f64`
        "?f64 h = some(1 / 2)\nprint(h)",
        "?[]f64 h = some [1 / 2, 2.5]\nprint(h)",
        // comments, and a line break that would end the statement
        "a = some( // why\n\t3)",
        "a = some(3 // why\n)",
        "a = some(n\n\t+ 1)",
        // behind the end of a raw string stands no `]`
        "[]?str t = [some(`\n\ta\n\t`)]\nprint(t)",
        // in a string every byte stays
        "print(\"{give( some(3) )}\")",
    ] {
        assert_typed_stays(line);
    }
}

#[test]
fn fields_follow_the_declaration_if_no_value_can_have_an_effect() {
    for (old, new) in [
        ("p = P{y: 2, x: 1}", "p = P{x: 1, y: 2}"),
        ("p = P{y: p.y, x: a}", "p = P{x: a, y: p.y}"),
        ("p = P{y: -2, x: none,}", "p = P{x: none, y: -2}"),
        ("p = P{\n\ty: 2, x: 1\n}", "p = P{\n\tx: 1, y: 2,\n}"),
        ("p = P{\n\ty: 2,\n\tx: 1,\n}", "p = P{\n\tx: 1,\n\ty: 2,\n}"),
        (
            "Box[[]P] b = Box{n: 1, v: [P{y: 1, x: 2}]}\nprint(b)",
            "Box[[]P] b = Box{v: [P{x: 2, y: 1}], n: 1}\nprint(b)",
        ),
        (
            "Box[map[str]str] b = Box{n: n, v: {\"{n}\": \"{p.y}\"}}\nprint(b)",
            "Box[map[str]str] b = Box{v: {\"{n}\": \"{p.y}\"}, n}\nprint(b)",
        ),
        (
            "Box[str] b = Box{n: 1, v: `\n\ta\n\t`,}\nprint(b)",
            "Box[str] b = Box{v: `\n\ta\n\t`, n: 1}\nprint(b)",
        ),
        (
            "Named s = Named{text: `\n\ta\n\t`, n: 1}\nprint(s)",
            "Named s = Named{n: 1, text: `\n\ta\n\t`,}\nprint(s)",
        ),
        (
            "Outer o = Outer{second: 1, first: Defaults{b: 1, a: 2}}\nprint(o)",
            "Outer o = Outer{first: Defaults{a: 2, b: 1}, second: 1}\nprint(o)",
        ),
    ] {
        assert_typed(old, new);
    }
    for line in [
        "p = P{y: make(1), x: make(2)}",
        "p = P{y: make(1), x: 2}",
        "p = P{y: 1, x: xs[0]}",
        "p = P{y: n + 1, x: 2}",
        "p = P{y: -n, x: 2}",
        "p = P{y: 1, x: if n > 0: 1 else: 2}",
        "p = P{y: 1, x: \"{make(1)}\".len()}",
        "p = P{y: 1, x: P{y: make(1), x: 1}.x}",
        "p = P{\n\ty: 2, // the larger one\n\tx: 1,\n}",
        "p = P{\n\t// the larger one\n\ty: 2,\n\tx: 1,\n}",
        "p = P{y: 2, x: 1, // the smaller one\n}",
        "Box[str] b = Box{n: 1, v: \"{make(1)}\"}\nprint(b)",
        // the default of `a` may abort
        "Outer o = Outer{second: 1, first: Defaults{b: 1}}\nprint(o)",
    ] {
        assert_typed_stays(line);
    }
}

#[test]
fn a_struct_of_another_module_gives_the_order_of_its_own_declaration() {
    let dir = fresh_dir("module-order");
    std::fs::create_dir(dir.join("lib")).unwrap();
    let shapes =
        "pub struct Size {\n\tint w\n\t?int h\n}\n\npub struct Pair[A, B] {\n\tA a\n\tB b\n}\n";
    std::fs::write(dir.join("lib/shapes.dif"), shapes).unwrap();
    let old = "use lib.shapes\n\n// another order than in the module\nstruct Size {\n\t?int h\n\tint w\n}\n\nvoid main() {\n\tshapes.Size s = shapes.Size{h: some(2), w: 1}\n\tSize t = Size{w: 1, h: some(2)}\n\tshapes.Pair[int, ?Size] p = shapes.Pair{b: some(Size{w: 3, h: none}), a: 1}\n\tprint(\"{s} {t} {p}\")\n}\n";
    let new = old
        .replace("{h: some(2), w: 1}", "{w: 1, h: 2}")
        .replace("{w: 1, h: some(2)}", "{h: 2, w: 1}")
        .replace(
            "{b: some(Size{w: 3, h: none}), a: 1}",
            "{a: 1, b: Size{h: none, w: 3}}",
        );
    std::fs::write(dir.join("main.dif"), old).unwrap();
    let ran = dif(&dir, &["run", "main.dif"], "");
    assert_eq!(ran.2, 0, "{ran:?}");
    assert_eq!(dif(&dir, &["fmt", "-"], old), said(&new, 0));
    assert_eq!(
        dif(&dir, &["fmt", "main.dif"], ""),
        said("formatted main.dif\n", 0)
    );
    assert_eq!(std::fs::read_to_string(dir.join("main.dif")).unwrap(), new);
    assert_eq!(dif(&dir, &["run", "main.dif"], ""), ran);
    // the modules of a file below the named folder are found from that folder
    std::fs::write(dir.join("lib/user.dif"), old).unwrap();
    assert_eq!(
        dif(&dir, &["fmt", "."], ""),
        said("formatted lib/user.dif\n", 0)
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("lib/user.dif")).unwrap(),
        new
    );
    // only the named file is written
    assert_eq!(
        std::fs::read_to_string(dir.join("lib/shapes.dif")).unwrap(),
        shapes
    );
}

#[test]
fn with_an_error_in_types_or_modules_only_the_forms_with_types_stay_out() {
    let dir = fresh_dir("no-types");
    let program = |head: &str, value: &str| {
        format!("{head}struct P {{\n\tint x\n\tint y\n}}\nvoid main() {{\n\t?int a = some(1)\n\tprint(\"{{a}} {{P{{y: 2, x: 1}}}}\")\n\tP p = P{{y: 2, x: {value}}}\n\tprint(p)\n}}\n").replace("{P{y: 2, x: 1}}", "")
    };
    std::fs::write(
        dir.join("broken.dif"),
        "pub int one() {\n\treturn \"1\"\n}\n",
    )
    .unwrap();
    let untidy = |s: &str| s.replace("(p)", "( p )");
    for (head, value) in [("", "\"1\""), ("use gone\n", "1"), ("use broken\n", "1")] {
        let src = program(head, value);
        let new = src.replace("some(1)", "some 1");
        assert_eq!(dif(&dir, &["fmt", "-"], &untidy(&src)), said(&new, 0));
    }
    let fine = program("", "1");
    let typed = fine
        .replace("some(1)", "1")
        .replace("{y: 2, x: 1}", "{x: 1, y: 2}");
    assert_eq!(dif(&dir, &["fmt", "-"], &untidy(&fine)), said(&typed, 0));
}

/// `some(…)` around the values of the programs of the repository, one at a time and then around
/// all that take it. The C of the new text is that of the old one, or both programs print the same.
#[test]
fn some_around_any_value_means_the_same_after_formatting() {
    let (mut gone, mut kept, mut ran) = (0, 0, 0);
    for (k, (name, mut files)) in programs().into_iter().enumerate() {
        let src = formatted(&files["main.dif"]).unwrap();
        let mut other_c = Vec::new();
        // every fourth, as all of them take minutes in a debug build
        for (from, to) in values(&src).into_iter().skip(k % 4).step_by(4) {
            let old = with_some(&src, &[(from, to)]);
            files.insert("main.dif".into(), old.clone());
            let Some(before) = c_of(&files) else {
                continue;
            };
            let new = assert_only_forms_change(&name, &old);
            files.insert("main.dif".into(), new.clone());
            let after = c_of(&files).unwrap_or_else(|| panic!("{name}: no longer compiles\n{new}"));
            let stays = somes(&old) == somes(&new);
            kept += usize::from(stays);
            gone += usize::from(!stays);
            if other_line(&before, &after).is_some() {
                assert!(!stays, "{name}: {old}\n--- got\n{new}");
                let inside = other_c.last().is_some_and(|l: &(usize, usize)| from < l.1);
                if !inside {
                    other_c.push((from, to));
                }
            }
        }
        if other_c.is_empty() {
            continue;
        }
        let old = with_some(&src, &other_c);
        files.insert("main.dif".into(), old.clone());
        let before = c_of(&files).unwrap();
        files.insert("main.dif".into(), formatted(&old).unwrap());
        let after = c_of(&files).unwrap();
        assert_eq!(
            run_c("some-old", &before),
            run_c("some-new", &after),
            "{name}\n{old}"
        );
        ran += 1;
    }
    println!("{gone} values lost their some(…), {kept} kept it, {ran} programs ran");
    assert!(gone >= 20 && kept >= 100, "{gone} {kept}");
}

fn somes(src: &str) -> usize {
    let toks = lexer::lex(src).0;
    toks.iter().filter(|t| t.tok == Tok::Kw("some")).count()
}

fn with_some(src: &str, values: &[(usize, usize)]) -> String {
    let mut out = src.to_string();
    for &(from, to) in values.iter().rev() {
        out.replace_range(from..to, &format!("some({})", &src[from..to]));
    }
    out
}

/// The spans of the values that fill the space behind `=`, `return`, `(`, `[`, `,` or `:`.
fn values(src: &str) -> Vec<(usize, usize)> {
    let toks = lexer::lex(src).0;
    let text = |k: usize| {
        toks.get(k)
            .map_or("", |t| &src[t.pos.offset as usize..t.end as usize])
    };
    let mut found = Vec::new();
    for k in 1..toks.len() {
        let starts = matches!(text(k - 1), "=" | "return" | "(" | "[" | "," | ":");
        // `map` takes any type of value there, but only functions have C
        let of_map = k > 1 && text(k - 2) == "map" && text(k - 1) == "(";
        let empty = matches!(toks[k].tok, Tok::Nl | Tok::Eof) || text(k) == ")";
        if !starts || of_map || empty {
            continue;
        }
        let (mut depth, mut end) = (0, k);
        while end < toks.len() {
            let closes = matches!(text(end), ")" | "]" | "}");
            let ends = closes || text(end) == "," || matches!(toks[end].tok, Tok::Nl | Tok::Eof);
            if depth == 0 && ends {
                break;
            }
            depth += i32::from(matches!(text(end), "(" | "[" | "{")) - i32::from(closes);
            end += 1;
        }
        if end > k {
            found.push((toks[k].pos.offset as usize, toks[end - 1].end as usize));
        }
    }
    found
}

/// The fields of every struct literal in the programs of the repository backwards, one literal at
/// a time: they come back in order, or stay because a value may have an effect.
#[test]
fn fields_written_backwards_come_back_or_stay() {
    let (mut sorted, mut kept) = (0, 0);
    for (name, mut files) in programs() {
        let src = formatted(&files["main.dif"]).unwrap();
        for fields in struct_literals(&src) {
            let mut old = src.clone();
            for (place, field) in fields.iter().rev().zip(&fields) {
                old.replace_range(place.0..place.1, &src[field.0..field.1]);
            }
            files.insert("main.dif".into(), old.clone());
            let Some(before) = c_of(&files) else { continue };
            let new = assert_only_forms_change(&name, &old);
            files.insert("main.dif".into(), new.clone());
            let after = c_of(&files).unwrap_or_else(|| panic!("{name}: no longer compiles\n{new}"));
            assert_eq!(
                other_line(&before, &after),
                None,
                "{name}\n{old}\n--- got\n{new}"
            );
            if new == src {
                sorted += 1;
            } else {
                assert_eq!(new, old, "{name}");
                kept += 1;
            }
        }
    }
    println!("{sorted} literals sorted, {kept} kept");
    assert!(sorted >= 50 && kept >= 20, "{sorted} {kept}");
}

/// The spans of the fields of each struct literal with at least two that have different lengths
/// or texts, on one line.
fn struct_literals(src: &str) -> Vec<Vec<(usize, usize)>> {
    let toks = lexer::lex(src).0;
    let text = |k: usize| {
        toks.get(k)
            .map_or("", |t| &src[t.pos.offset as usize..t.end as usize])
    };
    let mut found = Vec::new();
    for open in 1..toks.len() {
        let named = matches!(toks[open - 1].tok, Tok::Ident(_));
        if text(open) != "{" || !named || text(open + 2) != ":" {
            continue;
        }
        let (mut depth, mut k) = (0, open + 1);
        let mut fields = vec![(toks[k].pos.offset as usize, 0)];
        while depth > 0 || text(k) != "}" {
            depth += i32::from(matches!(text(k), "(" | "[" | "{"));
            depth -= i32::from(matches!(text(k), ")" | "]" | "}"));
            if depth == 0 && text(k) == "," && text(k + 1) != "}" {
                fields.last_mut().unwrap().1 = toks[k - 1].end as usize;
                fields.push((toks[k + 1].pos.offset as usize, 0));
            }
            k += 1;
        }
        fields.last_mut().unwrap().1 = toks[k - 1].end as usize;
        let one_line = !src[fields[0].0..fields[fields.len() - 1].1].contains('\n');
        if fields.len() > 1 && one_line {
            found.push(fields);
        }
    }
    found
}

/// Where a `.dif` file of the repository may differ from the form `dif fmt` writes: in tests/err
/// the text is the test case, tests/fmt holds inputs of the layout, the programs of tests/forms
/// test the forms `dif fmt` removes, and editors/sample is the sample for highlighting and
/// indentation, with `some(x)` and blocks over several lines.
/// The last two show on the web page what `dif fix` and `dif fmt` do.
const OTHER_FORMS: [&str; 6] = [
    "editors/sample",
    "tests/err",
    "tests/fmt",
    "tests/forms",
    "site/examples/fix.dif",
    "site/examples/messy.dif",
];

/// Programs of several files, one per folder; some do not parse on purpose.
const MODULE_CASES: &str = "tests/modules";

/// Every `.dif` file of the repository, by its path from the root.
fn repository_files() -> Vec<String> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(ROOT).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() && name != "target" && !name.starts_with('.') {
            dif_files(&path, &mut files);
        }
    }
    let relative = |f: &PathBuf| f.strip_prefix(ROOT).unwrap().display().to_string();
    let mut paths: Vec<String> = files.iter().map(relative).collect();
    paths.sort();
    paths
}

/// What `dif fmt --check` is run on: each `.dif` file outside `OTHER_FORMS`, and each case of
/// `MODULE_CASES` as a whole, so that its modules are found.
fn checked_paths() -> Vec<String> {
    let mut paths: Vec<String> = repository_files()
        .into_iter()
        .filter(|f| !OTHER_FORMS.iter().any(|o| Path::new(f).starts_with(o)))
        .map(|f| match f.strip_prefix("tests/modules/") {
            Some(rest) => format!("{MODULE_CASES}/{}", rest.split('/').next().unwrap()),
            None => f,
        })
        .collect();
    paths.sort();
    paths.dedup();
    paths
}

/// The paths where `dif fmt --check` in `dir` names a file or fails without a syntax error.
fn not_formatted(dir: &Path, paths: &[String]) -> Vec<String> {
    let wrong = |path: &String| {
        let (out, err, code) = dif(dir, &["fmt", "--check", path], "");
        // 1 without a name on stdout: a file has a syntax error on purpose
        let broken = path.starts_with(MODULE_CASES) && code == 1;
        let ok = out.is_empty() && (code == 0 || broken);
        (!ok).then(|| format!("{path}: {out}{err}"))
    };
    paths.iter().filter_map(wrong).collect()
}

#[test]
fn every_dif_file_of_the_repository_is_in_the_form_of_dif_fmt() {
    let wrong = not_formatted(Path::new(ROOT), &checked_paths());
    assert!(wrong.is_empty(), "run `dif fmt` on:\n{}", wrong.join("\n"));
}

/// The files of `OTHER_FORMS` are the ones a first run has something to do on.
#[test]
fn a_second_run_changes_no_file_of_the_repository() {
    let dir = fresh_dir("repository");
    let paths: Vec<String> = repository_files()
        .into_iter()
        .filter(|f| OTHER_FORMS.iter().any(|o| Path::new(f).starts_with(o)))
        .collect();
    assert!(paths.len() >= 150, "{}", paths.len());
    for path in &paths {
        let copy = dir.join(path);
        std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
        std::fs::write(&copy, std::fs::read(Path::new(ROOT).join(path)).unwrap()).unwrap();
    }
    let (mut written, mut parsed) = (0, Vec::new());
    for path in &paths {
        let (out, _, code) = dif(&dir, &["fmt", path], "");
        written += out.lines().count();
        // 1: a syntax error on purpose
        if code == 0 {
            parsed.push(path.clone());
        }
    }
    assert!(written >= 100, "{written}");
    assert_eq!(not_formatted(&dir, &parsed), Vec::<String>::new());
}

/// The ```dif blocks of a document that are no `error` example, as the programs they stand for:
/// (line, path, text, modules of the ```dif file blocks before it).
fn valid_blocks(doc: &str) -> Vec<(usize, String, String, Memory)> {
    let text = std::fs::read_to_string(Path::new(ROOT).join(doc)).unwrap();
    let mut lines = text.lines().enumerate();
    let (mut blocks, mut modules) = (Vec::new(), Memory::default());
    while let Some((at, line)) = lines.next() {
        let Some(kind) = line.strip_prefix("```dif") else {
            continue;
        };
        let kind = kind.trim();
        let body = lines.by_ref().map(|(_, l)| l).take_while(|l| *l != "```");
        let body: Vec<&str> = body.collect();
        let src = if kind.starts_with("snippet") || kind.starts_with("panic") {
            let inner: String = body.iter().map(|l| indented(l)).collect();
            format!("void main() {{\n{inner}}}\n")
        } else {
            body.join("\n") + "\n"
        };
        if let Some(path) = kind.strip_prefix("file ") {
            modules.0.insert(path.into(), src.clone().into_bytes());
            blocks.push((at + 1, path.to_string(), src, Memory::default()));
        } else if !kind.starts_with("error") {
            let modules = std::mem::take(&mut modules);
            blocks.push((at + 1, "main.dif".to_string(), src, modules));
        }
    }
    blocks
}

/// A line of a body, one level deeper.
fn indented(line: &str) -> String {
    match line {
        "" => "\n".to_string(),
        line => format!("\t{line}\n"),
    }
}

#[test]
fn every_valid_example_of_the_documents_is_in_the_form_of_dif_fmt() {
    let documents = [
        ("docs/spec.md", 60),
        ("README.md", 7),
        ("README.de.md", 7),
        ("llms.txt", 8),
    ];
    for (doc, at_least) in documents {
        let blocks = valid_blocks(doc);
        assert!(blocks.len() >= at_least, "{doc}: {}", blocks.len());
        for (line, path, src, modules) in blocks {
            let start = Start::single(&path, src.as_bytes());
            let got = dif::format_program(&start, &modules)
                .unwrap_or_else(|d| panic!("{doc}:{line}: {d:#?}\n{src}"));
            assert_eq!(got, src, "{doc}:{line}: not as `dif fmt` writes it:\n{got}");
        }
    }
}

#[test]
fn an_extern_block_has_one_function_per_line() {
    assert_layout(
        "extern   \"math.h\"{\nf64  cbrt( f64 x ) // root\n\n\n  c . int f(  )\n void g(c.long a,bool b)}\nextern \"a.h\"{\n}\n",
        "extern \"math.h\" {\n\tf64 cbrt(f64 x) // root\n\n\tc.int f()\n\tvoid g(c.long a, bool b)\n}\nextern \"a.h\" {\n}\n",
    );
}
