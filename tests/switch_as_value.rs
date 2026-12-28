//! `switch` where a value stands (R10, R15): it is read in every place of an expression, and a
//! mistake in it is one message that does not hide the rest of the file.

const PLACES: [&str; 11] = [
    "str s = §",
    "str s = \"\"\n\ts = §\n\tprint(s)",
    "_ = §",
    "print(§)",
    "print(\"a\" + § + \"b\")",
    "_ = pick(§, \"c\")",
    "[]str xs = [\"a\", §, \"b\"]",
    "_ = (§)",
    "_ = {\"k\": §}",
    "print(pick(\n\t\t§,\n\t\t\"c\",\n\t))",
    "if \"a\" == § {\n\t\tprint(1)\n\t}",
];

const SUBJECTS: [&str; 3] = ["n", "add(n, 1)", "(n + [1, 2].len())"];

fn program(place: &str, subject: &str, cases: &str) -> String {
    let body = place.replace('§', &format!("switch {subject} {cases}"));
    format!("str pick(str a, str b) {{\n\treturn a + b\n}}\n\nint add(int a, int b) {{\n\treturn a + b\n}}\n\nvoid main() {{\n\tint n = 3\n\t{body}\n}}\n")
}

#[test]
fn test_switch_is_a_value_in_every_place() {
    let cases = [
        "{\n\t\tcase 1: \"a\"\n\t\tdefault: \"b\"\n\t}",
        "{\n\t\tcase 1:\n\t\t\tprint(n)\n\t\t\t\"a\"\n\t\tdefault:\n\t\t\treturn\n\t}",
    ];
    for place in PLACES {
        for (cases, subject) in cases.iter().flat_map(|c| SUBJECTS.map(|s| (c, s))) {
            let src = program(place, subject, cases);
            assert_eq!(dif::check_source(&src), [], "{src}");
        }
    }
}

#[test]
fn test_a_mistake_in_a_switch_value_is_one_message_and_the_file_is_read_on() {
    let wrong = [
        ("{ case 1: \"a\", default: \"b\" }", "R3.case_next_line"),
        (
            "{\n\t\tcase 1: \"a\",\n\t\tdefault: \"b\"\n\t}",
            "R3.case_next_line",
        ),
        (
            "{\n\t\tcase 1 => \"a\"\n\t\tdefault: \"b\"\n\t}",
            "S1.expected_op",
        ),
        (
            "{\n\t\tcase 1:\n\t\tdefault: \"b\"\n\t}",
            "R15.branch_no_value",
        ),
    ];
    for place in PLACES {
        for (cases, id) in wrong {
            let src = program(place, "n", cases) + "\nvoid last() {\n\tprint(1 + )\n}\n";
            let got: Vec<_> = dif::check_source(&src).iter().map(|d| d.id).collect();
            assert_eq!(got, [id, "S1.expected_expr"], "{src}");
        }
    }
}
