//! A name that is declared a second time is one message (R4); after it the name counts as the
//! new variable with its declared type, so only real mistakes are reported beside it.

const TOP: &str = "const int LIMIT = 3\n\nf64 percent(int part, int whole) {\n\treturn f64(part) / f64(whole)\n}\n\nT same[T](T x) {\n\treturn x\n}\n\nstruct Shape {\n\tint a\n}\n\nenum Color { Red }\n\n";

/// Line of `rest` (counted from 1), id and message of each diagnostic of `TOP` and `rest`.
fn found(rest: &str) -> Vec<String> {
    let above = TOP.matches('\n').count() as u32;
    dif::check_source(&format!("{TOP}{rest}"))
        .iter()
        .map(|d| format!("{} {} {}", d.pos.line - above, d.id, d.msg))
        .collect()
}

fn in_main(body: &str) -> Vec<String> {
    found(&format!("void main() {{\n\t{body}\n}}\n"))
}

/// Each case is the declaration of a name that exists with uses that are right for its type.
#[test]
fn test_a_second_declaration_is_the_only_message() {
    let main = "\nvoid main() {\n\tprint(percent(1, 2))\n}\n";
    let functions = [
        (
            "percent",
            "bool f(int percent) {\n\treturn 5 <= percent && percent < 50\n}\n",
        ),
        ("LIMIT", "str f(str LIMIT) {\n\treturn LIMIT + \"!\"\n}\n"),
        ("percent", "void f(mut int percent) {\n\tpercent += 1\n}\n"),
        ("f", "int f(int f) {\n\treturn f(f - 1)\n}\n"),
    ];
    for (name, f) in functions {
        only_r4(name, &found(&format!("{f}{main}")), f);
    }
    let bodies = [
        ("percent", "int percent = 3\n\tprint(percent + 1)"),
        ("percent", "int percent = 3\n\tprint(percent(percent, 2))"),
        ("same", "int same = 3\n\tprint(same + same(4))"),
        (
            "LIMIT",
            "str LIMIT = \"a\"\n\tLIMIT = \"b\"\n\tprint(LIMIT + \"c\")",
        ),
        (
            "percent",
            "int(int) percent = int(int x) { return x }\n\tprint(percent(3))",
        ),
        (
            "Shape",
            "int Shape = 3\n\tprint(Shape + 1)\n\tprint(Shape{a: 1})",
        ),
        (
            "Color",
            "int Color = 3\n\tprint(Color + 1)\n\tprint(Color.Red)",
        ),
        (
            "percent",
            "for int percent in [1, 2] {\n\t\tprint(percent + 1)\n\t}",
        ),
        (
            "LIMIT",
            "for int i, str LIMIT in [\"a\"] {\n\t\tprint(\"{i}\" + LIMIT)\n\t}",
        ),
        (
            "percent",
            "int(int) g = int(int percent) { return percent * 2 }\n\tprint(g(1))",
        ),
        (
            "n",
            "int n = 3\n\tprint(n)\n\tstr n = \"a\"\n\tprint(n + \"b\")",
        ),
    ];
    for (name, body) in bodies {
        only_r4(name, &in_main(body), body);
    }
}

#[track_caller]
fn only_r4(name: &str, got: &[String], src: &str) {
    let [message] = got else {
        panic!("{got:?} in {src}")
    };
    let start = format!("R4.already_declared `{name}` is already declared at ");
    assert!(message.contains(&start), "{message} in {src}");
}

#[test]
fn test_a_real_mistake_beside_the_conflict_names_the_new_type() {
    let got = found(
        "bool f(int percent) {\n\treturn percent == \"a\"\n}\n\nvoid main() {\n\tprint(f(1))\n}\n",
    );
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(got[1], "2 R8.binary_types cannot apply `==` to int and str");
    let got = in_main("for int LIMIT in [1] {\n\t\tstr s = LIMIT\n\t\tprint(s)\n\t}");
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(got[1], "3 R8.type_mismatch expected str, found int");
}

#[test]
fn test_the_new_type_ends_with_its_block() {
    let got = in_main("int n = 3\n\tif n > 2 {\n\t\tstr n = \"a\"\n\t\tprint(n + \"b\")\n\t}\n\tprint(n + 1)\n\tprint(n + \"b\")");
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(got[1], "8 R8.binary_types cannot apply `+` to int and str");
}
