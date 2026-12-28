//! `dif fmt` (spec §0): the layout and the canonical forms, and the proof that a program stays
//! the same. The proof has two halves that share no code: tokens differ only at the places a form
//! names (tests/fmt/tokens.rs) and comments never, and the compiler makes the same C from both texts.

#[path = "fmt/tokens.rs"]
mod tokens;

use std::collections::HashMap;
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

/// `assert_layout` for the body of a function, given without its indentation.
fn assert_body(src: &str, want: &str) {
    let indent = |line: &str| match line {
        "" => "\n".to_string(),
        line => format!("\t{line}\n"),
    };
    let want: String = want.lines().map(indent).collect();
    let (head, end) = ("void f() {\n", "}\n");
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
fn case_stands_below_switch_and_its_statements_one_deeper() {
    assert_body(
        "switch  x {\n\t\tcase 1 ,\n-2:\n\t\t\tprint( 1 )\n  default :\nswitch y {\ncase E.V( a,_ ):\nprint(a)\n}\n}\n",
        "switch x {\ncase 1,\n\t-2:\n\tprint(1)\ndefault:\n\tswitch y {\n\tcase E.V(a, _):\n\t\tprint(a)\n\t}\n}\n",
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
        "if !(a == ~b) && !!c { d() }\n",
    );
    assert_body(
        "x=if a{ -1 }else{ 2 }-3\n",
        "x = if a { -1 } else { 2 } - 3\n",
    );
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
    assert_body("for int x in [ ]{ f(x) }\n", "for int x in [] { f(x) }\n");
    assert_layout(
        "struct Tree[ T ]{\nT x\n}\nT  Tree [ T ] . top [ ordered U ]( mut self,? io . IoErr e ){\nreturn self . x [ 0 ] ( 1 )\n}\n",
        "struct Tree[T] {\n\tT x\n}\nT Tree[T].top[ordered U](mut self, ?io.IoErr e) {\n\treturn self.x[0](1)\n}\n",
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
    assert_body(
        "if p==( P{ x:1 } ){ f( ) }\n",
        "if p == (P{x: 1}) { f() }\n",
    );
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
    assert_body("if a {\nreturn 1\n}\n", "if a { return 1 }\n");
    assert_body("while a {\nf()\n\n}\n", "while a { f() }\n");
    assert_body(
        "for int i in xs {\nn += i\n} // sum\n",
        "for int i in xs { n += i } // sum\n",
    );
    assert_body("g(void() {\nf()\n}, 1)\n", "g(void() { f() }, 1)\n");
    assert_body(
        "int(int) g = int(int q) {\nreturn q\n}\n",
        "int(int) g = int(int q) { return q }\n",
    );
    assert_body(
        "int x = if a {\n1\n} else {\n2\n}\n",
        "int x = if a { 1 } else { 2 }\n",
    );
    assert_body("if a &&\nb {\nreturn\n}\n", "if a &&\n\tb { return }\n");
}

#[test]
fn every_other_block_spans_lines() {
    assert_body(
        "if a { while b { f() } }\n",
        "if a {\n\twhile b { f() }\n}\n",
    );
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
        "g(void() {\n\tif b { f() }\n})\n",
    );
    assert_body("if a { switch x() {} }\n", "if a {\n\tswitch x() {}\n}\n");
    assert_body(
        "if a { switch x {\ncase 1:\nf() } }\n",
        "if a {\n\tswitch x {\n\tcase 1:\n\t\tf()\n\t}\n}\n",
    );
    assert_body(
        "switch x {\ncase 1:\nf() }\n",
        "switch x {\ncase 1:\n\tf()\n}\n",
    );
    assert_layout("void f() { g() }\n", "void f() {\n\tg()\n}\n");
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

/// `head` and `tail` with a call between them, so that the line has `width` characters with its
/// one tab.
fn line_of(width: usize, head: &str, tail: &str) -> String {
    let used = 1 + format!("{head} {{ f() }}{tail}").chars().count();
    format!("{head} {{ f({}) }}{tail}\n", "n".repeat(width - used))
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
            let several = line.replace(" { f", " {\nf").replace(") }", ")\n}");
            let several_laid_out = line.replace(" { f", " {\n\t\tf").replace(") }", ")\n\t}");
            let want = if short { &line } else { &several_laid_out };
            for src in [&line, &several] {
                let program = |body: &str| format!("void f() {{\n\t{body}}}\n");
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
        "x = if a { N } else if b { 1 } else { 2 }\n",
        "x = if a {\n\tN\n} else if b {\n\t1\n} else {\n\t2\n}\n",
    );
    assert_short_up_to_100(
        "xs = [f(if a { 1 } else { N }), 3]\n",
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
    for body in bodies.into_iter().chain(["while b { f() }"]) {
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
        "if a &&\nb {\nf()\n} else { g() }\n",
        "if a &&\n\tb { f() } else { g() }\n",
    );
    assert_body("if a { f() } else {\n}\n", "if a {\n\tf()\n} else {\n}\n");
}

#[test]
fn if_as_a_value_is_no_block_of_its_own_and_the_outer_block_breaks_first() {
    assert_short_up_to_100(
        "return row.map(str(Seat s) { return if s == N { \"X\" } else { \".\" } }).join(\" \")\n",
        "return row.map(str(Seat s) {\n\treturn if s == N { \"X\" } else { \".\" }\n}).join(\" \")\n",
    );
    assert_short_up_to_100(
        "if a { x = if b { N } else { 2 } }\n",
        "if a {\n\tx = if b { N } else { 2 }\n}\n",
    );
    assert_short_up_to_100(
        "for int i in xs { x += if b { N } else { 2 } }\n",
        "for int i in xs {\n\tx += if b { N } else { 2 }\n}\n",
    );
    assert_short_up_to_100(
        "x = if a { if b { N } else { 1 } } else { 2 }\n",
        "x = if a {\n\tif b { N } else { 1 }\n} else {\n\t2\n}\n",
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
        "f()                                // a\nif a { x = if b { 1 } else { 2 } } // b\n",
    );
}

#[test]
fn what_a_form_takes_from_a_line_counts_for_its_length() {
    let name = "n".repeat(100);
    // parentheses, comma and pattern type would each make the line one or more too long
    let head = |n: usize| format!("if a == {}", &name[..n]);
    let short = format!("{} {{ f(1) }}", head(82));
    assert_eq!(1 + short.len(), 100);
    let old = format!("if (a == {}) {{\nf(1,)\n}}\n", &name[..82]);
    assert_body(&old, &format!("{short}\n"));
    let old = format!("if (a == {}) {{ f(1,) }}\n", &name[..83]);
    assert_body(&old, &format!("{} {{\n\tf(1)\n}}\n", head(83)));
    // a comment behind the block does not count, and stands behind the line that results
    let old = format!("a() // 1\n{} {{\nf(1)\n}} // 2\n", head(82));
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
    assert_body("if (x > 0) { f() }\n", "if x > 0 { f() }\n");
    assert_body("while ((x)) { f() }\n", "while x { f() }\n");
    assert_body("for int i in (xs) { f() }\n", "for int i in xs { f() }\n");
    assert_body(
        "switch (x) {\ndefault:\nf()\n}\n",
        "switch x {\ndefault:\n\tf()\n}\n",
    );
    assert_body(
        "if a { f() } else if (b) { f() }\n",
        "if a { f() } else if b { f() }\n",
    );
    assert_body(
        "x = if (a) { 1 } else { 2 }\n",
        "x = if a { 1 } else { 2 }\n",
    );
    assert_body("if (g(\n1\n)) { f() }\n", "if g(\n\t1,\n) { f() }\n");
    assert_body(
        "if (xs.any(bool(int x) { return x > 1 })) { f() }\n",
        "if xs.any(bool(int x) { return x > 1 }) { f() }\n",
    );
}

#[test]
fn parentheses_that_do_something_stay() {
    for header in [
        "if p == (P{x: 1}) { f() }\n",
        "if (P{x: 1}) == p { f() }\n",
        "if (P{x: 1} == p) { f() }\n",
        "if (P{}) { f() }\n",
        "for str k, int v in ({\"a\": 1}) { f() }\n",
        "switch (P{x: 1}.x) {\ndefault:\n\tf()\n}\n",
        "while (if a { b } else { c }) { f() }\n",
        "if (a) == (b) { f() }\n",
        "if (a ||\n\tb) { f() }\n",
        "if (a) || b { f() }\n",
        "x = (a)\n",
        "x = -(-y)\n",
        "return (x)\n",
        "for ?int x in (try f()) { g() }\n",
        "while (run) {}\n",
        "while (p.run) {}\n",
        "if g(void() {\n\tif (P{x: 1}) == p { f() }\n}) { f() }\n",
    ] {
        assert_stays(header);
    }
    assert_body(
        "for int x in ((try f())) { g() }\n",
        "for int x in (try f()) { g() }\n",
    );
    assert_body("if (try f()) { g() }\n", "if try f() { g() }\n");
    assert_body("while (run) {\n}\n", "while run {\n}\n");
    assert_body("while (f()) {}\n", "while f() {}\n");
    assert_body("if ((P{x: 1})) { f() }\n", "if (P{x: 1}) { f() }\n");
    let raw = "void f() {\n\tif (a == `\n\t\tb\n\t\t`) { f() }\n}\n";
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
    let switch = |pattern: &str| format!("switch s {{\ncase {pattern}:\n\tf()\n}}\n");
    for (old, new) in [
        ("Shape.Rect(int w, h)", "Shape.Rect(w, h)"),
        ("io.IoErr.NotFound(str p)", "io.IoErr.NotFound(p)"),
        ("ok([](int!E) n)", "ok(n)"),
        ("some(int(int, str) g)", "some(g)"),
        ("err(_)", "err(_)"),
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

const OLD_FORMS: &str = include_str!("fmt/old_forms.dif");
const NEW_FORMS: &str = include_str!("fmt/new_forms.dif");

#[test]
fn every_old_form_becomes_the_canonical_one_and_the_program_compiles() {
    assert_layout(OLD_FORMS, NEW_FORMS);
    for src in [OLD_FORMS, NEW_FORMS] {
        dif::compile("main.dif", src.as_bytes()).unwrap();
    }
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

fn assert_only_forms_change(name: &str, src: &str) -> String {
    let once = formatted(src).unwrap_or_else(|d| panic!("{name}: {d:#?}\n{src}"));
    if let Some(place) = tokens::unexplained(src, &once) {
        panic!("{name}: {place}\n{src}\n--- got\n{once}");
    }
    assert_eq!(comments(&once), comments(src), "{name}: comments");
    assert!(parses(&once), "{name}: no longer parses\n{once}");
    assert_eq!(formatted(&once).unwrap(), once, "{name}: a second run");
    once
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

/// A text in the layout with some of its forms changed back: blocks and brackets broken or
/// joined, headers in parentheses, no comma before a closing bracket on its own line.
fn reshaped(src: &str, headers: bool, dice: &mut Dice) -> String {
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
            let fields = header.contains("struct ") || header.contains("enum ");
            if let Some(end) = one.filter(|_| !fields && !header.contains("switch ")) {
                if !text(end).starts_with('`') && dice.roll(2) == 0 {
                    (gaps[k], gaps[end]) = (" ".into(), " ".into());
                }
            }
        }
        if matches!(text(k), "if" | "while" | "in" | "switch") {
            let (mut depth, mut j) = (0, k + 1);
            while !(depth == 0 && text(j) == "{") {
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
            assert_eq!(
                assert_only_forms_change(name, &other),
                want,
                "{name}\n{other}"
            );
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
            assert_eq!(got, want, "{name}: from\n{wide}");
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

fn c_of(files: &HashMap<String, String>) -> Option<String> {
    let bytes = files
        .iter()
        .map(|(k, v)| (k.clone(), v.clone().into_bytes()));
    let source = Memory(bytes.collect());
    dif::compile_program(
        &Start::single("main.dif", files["main.dif"].as_bytes()),
        &source,
    )
    .ok()
}

#[test]
fn the_c_of_every_program_stays_the_same_but_for_numbers() {
    let programs = programs();
    println!("{} programs", programs.len());
    assert!(programs.len() >= 100, "{}", programs.len());
    for (name, files) in programs {
        // a file that no `use` names may be broken on purpose
        let new = files
            .iter()
            .map(|(k, v)| (k.clone(), formatted(v).unwrap_or(v.clone())));
        let after = c_of(&new.collect()).unwrap_or_else(|| panic!("{name}: no longer compiles"));
        let before = c_of(&files).unwrap();
        assert!(masked(&after) == masked(&before), "{name}: other C");
    }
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
            files.insert("main.dif".into(), other);
            let after = c_of(&files).unwrap_or_else(|| panic!("{name}: no longer compiles"));
            assert!(masked(&after) == masked(&before), "{name}: other C");
        }
    }
    println!("{changed} programs with other blocks and commas");
    assert!(changed > 100);
}

fn output_of(name: &str, src: &str) -> String {
    let c = dif::compile("main.dif", src.as_bytes()).unwrap_or_else(|d| panic!("{name}: {d:#?}"));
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
    let ran = Command::new(&exe).current_dir(&dir).output().unwrap();
    assert_eq!(
        (text(&ran.stderr), ran.status.code()),
        (String::new(), Some(0)),
        "{name}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
    text(&ran.stdout)
}

/// The one program that prints lines and columns of its source (`fn@main.dif:29:9`): a block that
/// moves to one line moves what follows, so its numbers are not compared.
const PRINTS_POSITIONS: &str = "generic_nested_types";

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
        let same = got == want || name == PRINTS_POSITIONS && masked(&got) == masked(&want);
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
        assert_eq!(formatted(&old).unwrap(), new, "{name}");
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
    let mut child = Command::new(env!("CARGO_BIN_EXE_dif"))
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
const TIDY: &str = "void main() {\n\tprint(1)\n}\n";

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
