//! `tests/messages.txt`: wrong programs, the messages they give and the program that follows the
//! hints. Each case is `==`, the program, its messages (`-- line:col id: message`, the hint
//! indented below), `->` and the right program.

const CASES: &str = include_str!("messages.txt");

struct Case<'a> {
    wrong: String,
    messages: Vec<&'a str>,
    right: &'a str,
}

fn cases() -> Vec<Case<'static>> {
    let read = |text: &'static str| {
        let (before, right) = text.split_once("->\n").expect("a case has a right program");
        let first = before.find("-- ").expect("a case has a message");
        Case {
            wrong: before[..first].to_string(),
            messages: before[first..].lines().collect(),
            right,
        }
    };
    CASES.split("==\n").skip(1).map(read).collect()
}

#[test]
fn every_wrong_program_gives_these_messages() {
    for case in cases() {
        let mut got = Vec::new();
        for d in dif::check_source(&case.wrong) {
            got.push(format!(
                "-- {}:{} {}: {}",
                d.pos.line, d.pos.col, d.id, d.msg
            ));
            got.extend(d.hint.map(|h| format!("   {h}")));
        }
        assert_eq!(got, case.messages, "{}", case.wrong);
    }
}

#[test]
fn the_program_that_follows_the_hints_compiles() {
    let all = cases();
    assert!(all.len() > 100);
    for case in all {
        assert_eq!(dif::check_source(case.right), [], "{}", case.right);
    }
}

/// A message is one sentence without the end mark, a hint at most two, both on one line.
#[test]
fn messages_and_hints_are_short() {
    for case in cases() {
        for line in case.messages {
            assert!(!line.ends_with('.'), "{line}");
            assert!(line.chars().count() <= 170, "{line}");
        }
    }
}

/// Only `[]` and `[T]` have a sure repair; the end of `a..b` is a choice of the author.
#[test]
fn empty_brackets_have_a_fix_and_a_range_of_dots_has_none() {
    let cases = [
        (
            "int one() { return 1 }\n\nvoid main() { print(one[]()) }\n",
            Some("print(one())"),
        ),
        (
            "struct P {\n\tint x\n}\n\nint P[].get() { return self.x }\n",
            Some("int P.get()"),
        ),
        ("void main() { for int i in 0..3 { print(i) } }\n", None),
    ];
    for (wrong, fixed) in cases {
        let (out, left, _) = dif::fix_source("main.dif", wrong, false);
        assert_eq!(left.is_empty(), fixed.is_some(), "{wrong}");
        assert!(out.contains(fixed.unwrap_or(wrong)), "{out}");
    }
}

/// Forms of other languages with one certain meaning: `dif fix` writes the right program itself.
#[test]
fn a_fix_writes_what_the_hint_says_for_structs_lists_and_else() {
    let fixed_by = |line: &str, count: usize| {
        let cases = cases();
        let case = cases.iter().find(|c| c.wrong.contains(line)).unwrap();
        let (out, left, n) = dif::fix_source("main.dif", &case.wrong, false);
        assert_eq!((left, n), (vec![], count), "{out}");
        assert_eq!(out.trim_end(), case.right.trim_end());
    };
    fixed_by("\tprint(Point(x: 1))\n", 6);
    fixed_by("\tCell[int] named = Cell(v: 1, name: \"a\")\n", 1);
    fixed_by("\tos.append(none)\n", 5);
    fixed_by("\tif c: a() else: print(\"{n}\")\n", 4);
    for line in ["print(Point(1, y: 2))", "xs += [4, 5]"] {
        let all = cases();
        let case = all.iter().find(|c| c.wrong.contains(line)).unwrap();
        let (out, _, n) = dif::fix_source("main.dif", &case.wrong, false);
        assert_eq!((out, n), (case.wrong.clone(), 0));
    }
    // the meaning or the place of a comment is not certain
    for rest in [
        "a() // why\n\telse: a()",
        "a() else { a() }",
        "a() else: if c: a()",
    ] {
        let wrong = format!(
            "void a() {{ print(1) }}\nvoid main() {{\n\tbool c = true\n\tif c: {rest}\n}}\n"
        );
        let (out, left, n) = dif::fix_source("main.dif", &wrong, false);
        assert_eq!((out, n), (wrong, 0));
        assert_eq!(left[0].id, "R3.else_one_line");
    }
}
