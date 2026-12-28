//! An `if` used as a value hands the type of its place to its branches (R15): a value that does
//! not fit is one message at that value, and its hint leads to a program that compiles.

/// The messages for `body` in `main`, which knows `c`, `n` and `q`: the source text at the
/// position, the id, the message and the hint.
fn messages(body: &str) -> Vec<String> {
    let src = format!(
        "enum E {{ Neg }}\n\nvoid nothing() {{\n\tprint(0)\n}}\n\nvoid main() {{\n\tbool c = true\n\tint n = 3\n\t?int q = 3\n\tprint(\"{{c}} {{n}} {{q}}\")\n\t{body}\n}}\n"
    );
    found(&src)
}

fn found(src: &str) -> Vec<String> {
    let line = |d: &dif::diag::Diag| {
        let at = &src[d.pos.offset as usize..];
        let word = at.split([' ', '\n']).next().unwrap_or_default();
        let hint = d.hint.as_deref().unwrap_or("-");
        format!("{word} | {} | {} | {hint}", d.id, d.msg)
    };
    dif::check_source(src).iter().map(line).collect()
}

/// `T x = value` as a declaration that is used.
fn declared(ty: &str, value: &str) -> Vec<String> {
    messages(&format!("{ty} x = {value}\n\tprint(x)"))
}

const NONE: [&str; 0] = [];

#[test]
fn test_a_branch_that_does_not_fit_is_one_message_at_its_value() {
    let got = declared("u8", "if c { n } else { 4 }");
    assert_eq!(
        got,
        ["n | R8.type_mismatch | expected u8, found int | u8(n)"]
    );
    assert_eq!(declared("u8", "if c { u8(n) } else { 4 }"), NONE);
    let got = declared("u8", "if c { 3 } else { 300 }");
    let range = "300 | R8.type_mismatch | expected u8, found 300 | the value does not fit in u8";
    assert_eq!(got, [range]);
    let got = declared("str", "if c { \"a\" } else if n > 1 { n } else { \"b\" }");
    assert_eq!(got, ["n | R8.type_mismatch | expected str, found int | -"]);
}

#[test]
fn test_each_wrong_branch_of_a_nested_if_has_its_message() {
    let got = declared("str", "if c { 1 } else { if n > 1 { \"a\" } else { (2) } }");
    let at = |v| format!("{v} | R8.type_mismatch | expected str, found int | -");
    assert_eq!(got, [at("1"), at("2)")]);
}

#[test]
fn test_a_missing_value_in_a_branch_is_unwrapped_there() {
    let hint = "a value may be missing: q ?? …, or switch";
    let got = declared("int", "if c { q } else { 3 }");
    let want = format!("q | R8.type_mismatch | expected int, found ?int | {hint}");
    assert_eq!(got, [want]);
    assert_eq!(declared("int", "if c { q ?? 0 } else { 3 }"), NONE);
}

#[test]
fn test_a_declaration_is_offered_the_type_that_takes_every_branch() {
    // the declared type, the two branches, the type the hints name, how many of them there are
    let cases = [
        ("int", "3", "none", "?int", 1),
        ("int", "3", "err(E.Neg)", "int!E", 1),
        ("int", "some(3)", "none", "?int", 2),
        ("int", "none", "err(E.Neg)", "?int!E", 2),
        ("int", "some(3)", "err(E.Neg)", "?int!E", 2),
        ("?int", "none", "err(E.Neg)", "?int!E", 1),
        ("?int", "some(3)", "err(E.Neg)", "?int!E", 1),
        ("?int", "3", "err(E.Neg)", "int!E", 1),
        ("int!E", "err(E.Neg)", "none", "?int!E", 1),
        ("int!E", "3", "none", "?int", 1),
    ];
    for (ty, a, b, better, count) in cases {
        for (a, b) in [(a, b), (b, a)] {
            let value = format!("if c {{ {a} }} else {{ {b} }}");
            let got = declared(ty, &value);
            let hint = format!("declare it as {better} x");
            assert_eq!(got.len(), count, "{ty} {value}: {got:?}");
            assert!(got.iter().all(|m| m.ends_with(&hint)), "{got:?}");
            assert_eq!(declared(better, &value), NONE, "{better} {value}");
        }
    }
}

#[test]
fn test_two_error_types_offer_no_declaration() {
    let got = declared("int", "if c { err(\"x\") } else { err(E.Neg) }");
    let at = |v| format!("{v} | R8.type_mismatch | expected int, found err(…) | -");
    assert_eq!(got, [at("err(\"x\")"), at("err(E.Neg)")]);
}

#[test]
fn test_a_declaration_inside_a_branch_has_its_own_hint() {
    let block = "\n\t\tint y = err(E.Neg)\n\t\tprint(y)\n\t\t3\n\t";
    let inner =
        "err(E.Neg) | R8.type_mismatch | expected int, found err(…) | declare it as int!E y";
    let outer = "none | R8.type_mismatch | expected int, found none | declare it as ?int x";
    let got = declared("int", &format!("if c {{{block}}} else {{ none }}"));
    assert_eq!(got, [inner, outer]);
    let got = declared("int", &format!("if c {{ none }} else {{{block}}}"));
    assert_eq!(got, [outer, inner]);
}

#[test]
fn test_a_return_is_offered_the_type_that_takes_every_branch() {
    let body = |ret: &str| {
        format!(
            "{ret} f(int n) {{\n\treturn if n > 1 {{ none }} else if n > 0 {{ err(\"x\") }} else {{ n }}\n}}\n\nvoid main() {{\n\tprint(f(1))\n}}\n"
        )
    };
    let hint = "change the return type of `f` to ?int!str";
    let want = [
        format!("none | R8.type_mismatch | expected int, found none | {hint}"),
        format!("err(\"x\") | R8.type_mismatch | expected int, found err(…) | {hint}"),
    ];
    assert_eq!(found(&body("int")), want);
    assert_eq!(found(&body("?int!str")), NONE);
}

#[test]
fn test_an_operand_of_equality_is_not_wrapped() {
    let want = ["n | R8.type_mismatch | expected ?int, found int | some(n)"];
    assert_eq!(messages("print(q == if c { n } else { none })"), want);
    assert_eq!(messages("print(if c { none } else { n } != q)"), want);
    assert_eq!(messages("print(q == if c { some(n) } else { none })"), NONE);
    let got = messages("int!E r = 3\n\tprint(r == if c { n } else { err(E.Neg) })");
    let hint = "use switch to look at the value";
    let want = format!("n | R8.type_mismatch | expected int!E, found int | {hint}");
    assert_eq!(got, [want]);
}

#[test]
fn test_the_call_of_a_chosen_function_is_no_branch() {
    let got = messages("print((if c { nothing } else { nothing })() == n)");
    let want = "== | R8.binary_types | cannot apply `==` to void and int | -";
    assert_eq!(got, [want]);
}

#[test]
fn test_an_unknown_name_beside_equality_hides_no_other() {
    let got = messages("print(ghost1 == if c { ghost2 } else { 3 })");
    let ids: Vec<_> = got.iter().map(|m| &m[..m.rfind(" | ").unwrap()]).collect();
    let at = |v| format!("{v} | R4.unknown_name | unknown name `{v}`");
    assert_eq!(ids, [at("ghost1"), at("ghost2")]);
}

#[test]
fn test_a_branch_without_a_value_stays_r15() {
    let msg = "R15.branch_no_value | this branch of if gives no value | end the branch with the value on a line of its own";
    let want = [format!("nothing() | {msg}")];
    assert_eq!(declared("int", "if c { nothing() } else { 3 }"), want);
    assert_eq!(declared("?int", "if c { 3 } else { nothing() }"), want);
    let got = declared("int", "if c { return } else { return }");
    let msg = "R15.no_branch_value | no branch of this if gives a value | -";
    assert_eq!(got, [format!("if | {msg}")]);
}

#[test]
fn test_without_a_place_the_messages_stay() {
    let got = messages("print(if c { 1 } else { \"a\" })");
    let msg = "R8.branch_types | the branches of if give int and str | -";
    assert_eq!(got, [format!("if | {msg}")]);
    let got = messages("print(if c { 1 } else { none })");
    let msg = "R12.none_place | `none` has no type here: it needs a place of type ?T | give it a variable with a type first, for example ?int x = none";
    assert_eq!(got, [format!("none | {msg}")]);
    // an operand of `+` has no place, so the sum is an int
    let got = declared("u8", "if c { 1 } else { 2 } + 3");
    let hint = "u8(if c { 1 } else { 2 } + 3)";
    let want = format!("if | R8.type_mismatch | expected u8, found int | {hint}");
    assert_eq!(got, [want]);
    assert_eq!(declared("u8", hint), NONE);
}
