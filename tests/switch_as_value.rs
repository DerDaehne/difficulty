//! `switch` where a value stands (R10): one message at `switch` with the way out, whatever its
//! cases hold, and the rest of the file is still read.

const HINT: &str = "switch gives no value: declare a variable first and set it in each case, or call a function with a return in each case";

/// Cases in three forms; none of them may add a message.
const CASES: [&str; 3] = [
    "{\n\t\tcase 1: \"a\"\n\t\tdefault: \"b\"\n\t}",
    "{\n\t\tcase 1:\n\t\t\tghost()\n\t\t\t{\"a\": [1]}\n\t\tdefault => 2,\n\t}",
    "{ case 1: 2, default: 3 }",
];

const PLACES: [&str; 11] = [
    "str s = §",
    "str s = \"\"\n\ts = §",
    "return §",
    "print(§)",
    "print(1 + § + 2)",
    "n = pick(§, 2)",
    "[]int xs = [1, §, 2]",
    "n = (§)",
    "_ = §",
    "print(pick(\n\t\t§,\n\t\t2,\n\t))",
    "if n == § {\n\t\tprint(1)\n\t}",
];

const SUBJECTS: [&str; 3] = ["n", "pick(n, 1)", "(n + [1, 2].len())"];

#[test]
fn test_switch_as_a_value_is_one_message_with_the_way_out() {
    for place in PLACES {
        for (cases, subject) in CASES.iter().flat_map(|c| SUBJECTS.map(|s| (c, s))) {
            let body = place.replace('§', &format!("switch {subject} {cases}"));
            // the second mistake proves that reading goes on behind the switch
            let src = format!("void main() {{\n\tint n = 3\n\t{body}\n\tprint(1 + )\n}}\n");
            let got: Vec<_> = dif::check_source(&src)
                .into_iter()
                .map(|d| (d.pos.offset as usize, d.id, d.hint))
                .collect();
            let at = src.find("switch").unwrap();
            let end = src.rfind(')').unwrap();
            let want = [
                (at, "S1.expected_expr", Some(HINT.to_string())),
                (end, "S1.expected_expr", None),
            ];
            assert_eq!(got, want, "{src}");
        }
    }
}

#[test]
fn test_both_ways_of_the_hint_compile() {
    let src = "str word(int n) {\n\tswitch n {\n\t\tcase 1:\n\t\t\treturn \"a\"\n\t\tdefault:\n\t\t\treturn \"b\"\n\t}\n}\n\nvoid main() {\n\tint n = 3\n\tstr s = \"\"\n\tswitch n {\n\t\tcase 1:\n\t\t\ts = \"a\"\n\t\tdefault:\n\t\t\ts = \"b\"\n\t}\n\tprint(s + word(n))\n}\n";
    assert_eq!(dif::check_source(src), []);
}
