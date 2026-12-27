//! `dif fmt` (spec §0): the layout itself, and the proof that it changes nothing but white space.
//! The proof has two halves that share no code: the tokens and comments stay the same, and the
//! compiler makes the same C from both texts.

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
    assert_body("if a &&\nb {\nreturn\n}\n", "if a &&\n\tb {\n\treturn\n}\n");
    // a function literal on a continued line closes on that line's level
    assert_body(
        "int(int) h =\nint( int q ) {\nreturn q\n}\n",
        "int(int) h =\n\tint(int q) {\n\t\treturn q\n\t}\n",
    );
    assert_body(
        "xs = ys\n.map(int(int q) {\nreturn q\n})\n",
        "xs = ys\n\t.map(int(int q) {\n\t\treturn q\n\t})\n",
    );
}

#[test]
fn a_comma_in_a_header_continues_the_line() {
    assert_body(
        "for int i,\nstr s in xs {\nf()\n}\n",
        "for int i,\n\tstr s in xs {\n\tf()\n}\n",
    );
}

#[test]
fn line_breaks_in_brackets_stay_and_only_the_line_counts_for_the_level() {
    assert_body(
        "f(1,\nx+\n3,\ng(\n[ 4,\n5 ]\n),\n)\n",
        "f(1,\n\tx +\n\t\t3,\n\tg(\n\t\t[4,\n\t\t\t5]\n\t),\n)\n",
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
    assert_layout("enum E {\nA,\nB\n}\n", "enum E {\n\tA,\n\tB\n}\n");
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
    let closing_line = "if a {\n\tb()\n} // 1\nbbbb() // 2\n";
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

/// The text of every token; a statement end is a line break, the last one left out.
fn tokens(src: &str) -> Vec<&str> {
    let mut all: Vec<&str> = (lexer::lex(src).0.iter())
        .map(|t| match t.tok {
            Tok::Nl => "\n",
            _ => &src[t.pos.offset as usize..t.end as usize],
        })
        .filter(|t| !t.is_empty())
        .collect();
    if all.last() == Some(&"\n") {
        all.pop();
    }
    all
}

/// The comments without the blanks at their ends, which `dif fmt` removes like all others.
fn comments(src: &str) -> Vec<&str> {
    let all = lexer::comments(src).into_iter();
    all.map(|(a, b)| src[a..b].trim_end_matches([' ', '\t', '\r']))
        .collect()
}

fn assert_same_tokens(name: &str, new: &str, old: &str) {
    let (new, old) = (tokens(new), tokens(old));
    let differ = new.iter().zip(&old).position(|(a, b)| a != b);
    let at = differ.unwrap_or(new.len().min(old.len())).saturating_sub(3);
    let near = |t: &[&str]| {
        t.iter()
            .skip(at)
            .take(8)
            .map(|t| t.to_string())
            .collect::<Vec<_>>()
    };
    assert!(
        new == old,
        "{name}: {:?} instead of {:?}",
        near(&new),
        near(&old)
    );
}

fn assert_only_space_changes(name: &str, src: &str) -> String {
    let once = formatted(src).unwrap_or_else(|d| panic!("{name}: {d:#?}\n{src}"));
    assert_same_tokens(name, &once, src);
    assert_eq!(comments(&once), comments(src), "{name}: comments");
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

#[test]
fn only_white_space_changes_in_every_source_and_the_layout_ignores_the_old_one() {
    let sources = sources();
    assert!(sources.len() >= 300, "{}", sources.len());
    let mut moved = 0;
    for (k, (name, src)) in sources.iter().enumerate() {
        let want = assert_only_space_changes(name, src);
        let mut dice = Dice(k as u64);
        for _ in 0..3 {
            let wide = scattered(src, "   ", &mut dice);
            assert_same_tokens(&format!("{name}, scattered"), &wide, src);
            let got = assert_only_space_changes(name, &wide);
            assert_eq!(got, want, "{name}: from\n{wide}");
            // without indentation a comment above a `case` may move, nothing else
            assert_only_space_changes(name, &scattered(src, "", &mut dice));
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
    let laid_out = assert_only_space_changes("every_form", EVERY_FORM);
    assert_eq!(laid_out, EVERY_FORM, "the sample is written in the layout");
    let toks = lexer::lex(EVERY_FORM).0;
    let (mut kept, mut refused) = (0, 0);
    let ends = toks
        .iter()
        .filter(|t| t.tok != Tok::Nl)
        .map(|t| t.end as usize);
    for end in std::iter::once(0).chain(ends) {
        for comment in [" // here\n", "\n// here\n", "\n\n   // here\n\n"] {
            let src = format!("{}{comment}{}", &EVERY_FORM[..end], &EVERY_FORM[end..]);
            if parses(&src) {
                kept += 1;
                let out = assert_only_space_changes(&format!("comment at {end}"), &src);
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
    let toks = lexer::lex(EVERY_FORM).0;
    for token in toks.iter().filter(|t| t.tok != Tok::Eof) {
        let (from, to) = (token.pos.offset as usize, token.end as usize);
        let (before, behind) = (&EVERY_FORM[..from], &EVERY_FORM[to..]);
        let twice = format!("{} {}", &EVERY_FORM[..to], &EVERY_FORM[from..]);
        for changed in [format!("{before}{behind}"), twice] {
            if parses(&changed) {
                laid_out += 1;
                assert_only_space_changes("one token changed", &changed);
            } else {
                refused += 1;
                assert!(formatted(&changed).is_err());
            }
        }
    }
    println!("{laid_out} changed texts laid out, {refused} refused");
    assert!(laid_out > 50 && refused > 200, "{laid_out} {refused}");
}

/// Runs of decimal digits as `#`: lines and columns move with the layout.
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

/// The programs start from a scattered text, so that the layout has something to do. Even those
/// that print a line and column of their source (`fn@main.dif:29:9`) keep their output.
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
        (output_of(name, &new) != want).then(|| name.to_string())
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
