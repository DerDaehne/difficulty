//! Part 2b: every diagnostic of results, optionals, `try`, `??`, `switch` over them
//! and tests (spec R10, R12, R13, R18, R28), one message per cause.

use dif::check_source;

/// Exactly one diagnostic: (code, line:col, message, hint).
fn one(src: &str) -> (&'static str, String, String, String) {
    let ds = check_source(src);
    assert_eq!(ds.len(), 1, "expected one diagnostic for {src:?}: {ds:#?}");
    let d = &ds[0];
    let at = format!("{}:{}", d.pos.line, d.pos.col);
    (
        d.code,
        at,
        d.msg.clone(),
        d.hint.clone().unwrap_or_default(),
    )
}

/// Checks the diagnostic of `src`: code, position, message, hint (empty = none).
#[track_caller]
fn bad(src: &str, code: &str, at: &str, msg: &str, hint: &str) {
    let got = one(src);
    assert_eq!(
        (got.0, got.1.as_str(), got.2.as_str(), got.3.as_str()),
        (code, at, msg, hint),
        "{src}"
    );
}

const PRE: &str = "enum E { Bad }\nenum F { Worse }\nint!E get() {\n    return 1\n}\n?int opt() {\n    return none\n}\nvoid!E act() {\n}\n\n";

/// `body` inside `void main()`, after some declarations (lines 1-11 are `PRE`).
fn in_main(body: &str) -> String {
    let lines: Vec<String> = body.lines().map(|l| format!("    {l}")).collect();
    format!("{PRE}void main() {{\n{}\n}}\n", lines.join("\n"))
}

#[test]
fn valid_program_with_every_form() {
    let src = include_str!("check/part2b.dif");
    assert_eq!(check_source(src), vec![], "{src}");
}

#[test]
fn types() {
    bad(
        "?void f() {\n}\n",
        "R12",
        "1:1",
        "?void has no value that could be missing",
        "use void!E",
    );
    bad(
        "??int f() {\n    return 1\n}\n",
        "S1",
        "1:1",
        "`??int` has a `?` or `!E` too many",
        "a type has at most one ? and one !E",
    );
    bad(
        "enum E { Bad }\nint!E!E f() {\n    return 1\n}\n",
        "S1",
        "2:1",
        "`int!E!E` has a `?` or `!E` too many",
        "a type has at most one ? and one !E",
    );
    bad(
        "void main() {\n    void!int x = 1\n}\n",
        "R8",
        "2:5",
        "`void` is not the type of a value: it says that a function returns nothing",
        "",
    );
    bad(
        "int!Nope f() {\n    return 1\n}\n",
        "R4",
        "1:1",
        "unknown type `Nope`",
        "",
    );
}

#[test]
fn places() {
    bad(
        &in_main("int n = none"),
        "R8",
        "13:13",
        "expected int, found none",
        "declare it as ?int n",
    );
    bad(
        &in_main("int n = err(E.Bad)"),
        "R8",
        "13:13",
        "expected int, found err(…)",
        "declare it as int!E n",
    );
    bad(
        &in_main("int n = some(3)"),
        "R8",
        "13:13",
        "expected int, found ?int",
        "declare it as ?int n",
    );
    bad(
        &in_main("print(none)"),
        "R12",
        "13:11",
        "`none` has no type here: it needs a place of type ?T",
        "give it a variable with a type first, for example ?int x = none",
    );
    bad(
        &in_main("print(err(E.Bad))"),
        "R12",
        "13:11",
        "`err(E.Bad)` has no type here: it needs a place of type T!E",
        "return it from a function that returns T!E, with E the type of this error",
    );
    bad(
        &in_main("bool b = none == none"),
        "R12",
        "13:14",
        "`none` has no type here: it needs a place of type ?T",
        "give it a variable with a type first, for example ?int x = none",
    );
    bad(
        &in_main("?int x = some(opt())"),
        "R12",
        "13:14",
        "`some` needs a plain value, found ?int",
        "use opt() directly",
    );
    bad(
        &in_main("int!E r = err(F.Worse)"),
        "R8",
        "13:19",
        "expected E, found F",
        "",
    );
    bad(
        &in_main("int!E r = ok(1)"),
        "R12",
        "13:15",
        "`ok(1)` is used as a value, but `ok` works only in a case of a switch",
        "write the value itself: int!E r = 1",
    );
    bad(
        &in_main("?str s = 3"),
        "R8",
        "13:14",
        "expected ?str, found int",
        "",
    );
    // a plain value fits where ?T and T!E are expected
    assert_eq!(
        check_source(&in_main(
            "?int a = 3\nint!E b = 4\n?int c = some(5)\nprint(a)\nprint(b)\nprint(c)"
        )),
        vec![]
    );
}

#[test]
fn equality_r28() {
    bad(
        &in_main("?int x = 4\nprint(x == 3)"),
        "R8",
        "14:13",
        "cannot apply `==` to ?int and int",
        "x == some(3)",
    );
    bad(
        &in_main("?int x = 4\nprint(3 != x)"),
        "R8",
        "14:13",
        "cannot apply `!=` to int and ?int",
        "some(3) != x",
    );
    bad(
        &in_main("int!E r = 4\nprint(r == 3)"),
        "R8",
        "14:13",
        "cannot apply `==` to int!E and int",
        "use switch to look at the value",
    );
    bad(
        &in_main("?int x = 4\nprint(x < x)"),
        "R8",
        "14:13",
        "cannot apply `<` to ?int and ?int",
        "a value may be missing: (x ?? …) < (x ?? …), or switch",
    );
    bad(
        &in_main("?int x = 4\n?str y = \"a\"\nprint(x == y)"),
        "R8",
        "15:13",
        "cannot apply `==` to ?int and ?str",
        "",
    );
    bad(
        &in_main("int n = 3\nprint(n == none)"),
        "R8",
        "14:16",
        "expected int, found none",
        "",
    );
    // `none` and `err(e)` take the type of the other operand
    assert_eq!(
        check_source(&in_main(
            "?int x = 4\nint!E r = 4\nprint(x == none)\nprint(none != x)\nprint(r == err(E.Bad))\nprint(x == some(4))"
        )),
        vec![]
    );
}

#[test]
fn try_r12() {
    let get = "int!E get() {\n    return 1\n}\n";
    bad(
        &format!("enum E {{ Bad }}\n{get}int f() {{\n    return try get()\n}}\n"),
        "R12",
        "6:12",
        "`try` hands a failure to the caller, but this function returns int",
        "change the return type to int!E, or use ?? or switch",
    );
    bad(
        &format!("{PRE}void f() {{\n    try opt()\n}}\n"),
        "R12",
        "13:5",
        "`try` hands a failure to the caller, but this function returns nothing",
        "use ?? or switch",
    );
    bad(
        &format!("{PRE}const int X = try get()\n"),
        "R12",
        "12:15",
        "`try` hands a failure to the caller of a function, but this one is outside a function",
        "",
    );
    bad(
        &format!("{PRE}int!F f() {{\n    return try get()\n}}\n"),
        "R12",
        "13:12",
        "`try` gives E, but the function returns int!F",
        "translate it with try … or F.V(…)",
    );
    bad(
        &format!("{PRE}int!F f() {{\n    return try opt()\n}}\n"),
        "R12",
        "13:12",
        "`try` gives none, but the function returns int!F",
        "translate it with try … or F.V(…)",
    );
    bad(
        &format!("{PRE}?int f() {{\n    return try get()\n}}\n"),
        "R12",
        "13:12",
        "`try` gives E, but the function returns ?int",
        "handle the error with ?? or switch",
    );
    bad(
        &format!("{PRE}int f(int n) {{\n    return try n\n}}\n"),
        "R12",
        "13:12",
        "`try` needs a result of type T!E or ?T, found int",
        "remove try",
    );
    bad(
        &format!("{PRE}?int f() {{\n    return try opt() or none\n}}\n"),
        "R12",
        "13:22",
        "`or` changes the error for the caller, but this function returns ?int, without an error",
        "remove the or part, or return int!F",
    );
    bad(
        &format!("{PRE}int!F f() {{\n    return try get() or E.Bad\n}}\n"),
        "R8",
        "13:25",
        "expected F, found E",
        "",
    );
    // R12 the removed `or err(E e): …` and the short form `or F.V`
    let g = "enum G {\n    Wrap(E e)\n    Pair(E e, int n)\n    Text(str s)\n}\n";
    let switch = "handle the error with switch: case ok(…): … case err(…): …";
    bad(
        &format!("{PRE}{g}int!G f() {{\n    return try get() or err(F x): G.Wrap(E.Bad)\n}}\n"),
        "R12",
        "18:25",
        "`or err(…): …` does not exist",
        switch,
    );
    // a variant constructor `F.V(e)` is the short form, even where it does not fit
    bad(
        &format!("{PRE}{g}int!G f() {{\n    return try opt() or err(E x): G.Wrap(x)\n}}\n"),
        "R12",
        "18:25",
        "`or err(…): …` does not exist",
        "or G.Wrap",
    );
    // a method, a function or an unknown variant is no constructor: no short form, no fix
    let calls = "struct W {\n    int n\n}\nG W.make(E e) {\n    return G.Wrap(e)\n}\nG wrap(E e) {\n    return G.Wrap(e)\n}\n";
    for alt in ["w.make(x)", "wrap(x)", "G.Nope(x)"] {
        let src = format!(
            "{PRE}{g}int!G f(W w) {{\n    return try get() or err(E x): {alt}\n}}\n{calls}"
        );
        bad(
            &src,
            "R12",
            "18:25",
            "`or err(…): …` does not exist",
            switch,
        );
        let d = dif::check_source(&src).remove(0);
        assert!(d.fix.is_none(), "{alt}");
    }
    bad(
        &format!("{PRE}{g}int!G f() {{\n    return try get() or err(E x): G.Pair(x, 1)\n}}\n"),
        "R12",
        "18:25",
        "`or err(…): …` does not exist",
        switch,
    );
    bad(
        &format!("{PRE}{g}int!G f(E y) {{\n    return try get() or err(E x): G.Wrap(y)\n}}\n"),
        "R12",
        "18:25",
        "`or err(…): …` does not exist",
        switch,
    );
    bad(
        &format!("{PRE}{g}int!G f() {{\n    return try get() or G.Text\n}}\n"),
        "R8",
        "18:25",
        "`G.Text` holds str, but the cause is E",
        switch,
    );
    bad(
        &format!("{PRE}{g}int!G f() {{\n    return try get() or G.Pair\n}}\n"),
        "R8",
        "18:25",
        "`G.Pair` has 2 values, but the cause is one",
        switch,
    );
    bad(
        "void main() {\n    int x = 1 or 2\n}\n",
        "S1",
        "2:15",
        "unexpected `or` after number `1`",
        "or belongs to try: try f() or E.V(…)",
    );
    // `try` of a call as a statement is the call (R3); its result still counts (R13)
    bad(
        &format!("{PRE}int!E f() {{\n    try get()\n    return 1\n}}\n"),
        "R13",
        "13:5",
        "result of `try get()` is never used",
        "use it, or discard it explicitly with `_ = try get()`",
    );
    let ok = format!(
        "{PRE}int!F f() {{\n    int a = try get() or F.Worse\n    int b = try opt() or F.Worse\n    return a + b\n}}\n"
    );
    assert_eq!(check_source(&ok), vec![]);
}

#[test]
fn coalesce_r12() {
    bad(
        &in_main("int n = 3\nprint(n ?? 0)"),
        "R12",
        "14:13",
        "`??` needs a ?T or T!E on the left, found int",
        "remove the ?? and its default",
    );
    bad(
        &in_main("print(opt() ?? \"no\")"),
        "R8",
        "13:20",
        "expected int, found str",
        "",
    );
    let ok = in_main("print(get() ?? 1)\nprint(opt() ?? get() ?? 2)");
    assert_eq!(check_source(&ok), vec![]);
}

#[test]
fn use_r13() {
    bad(
        &in_main("act()"),
        "R13",
        "13:5",
        "result of `act()` is never used",
        "use it with try, ?? or switch, or discard it explicitly with `_ = act()`",
    );
    bad(
        &in_main("opt()"),
        "R13",
        "13:5",
        "result of `opt()` is never used",
        "use it with try, ?? or switch, or discard it explicitly with `_ = opt()`",
    );
    // even a function with an effect must have its result used
    let src = "enum E { Bad }\nint!E loud() {\n    print(1)\n    return 1\n}\nvoid main() {\n    loud()\n}\n";
    bad(
        src,
        "R13",
        "7:5",
        "result of `loud()` is never used",
        "use it with try, ?? or switch, or discard it explicitly with `_ = loud()`",
    );
    assert_eq!(
        check_source(&in_main(
            "_ = act()\n_ = opt()\nint a = get() ?? 0\nprint(a)"
        )),
        vec![]
    );
}

#[test]
fn switch_r10() {
    // a binding without a type has the type of the value, and its misuse names it
    bad(
        &in_main("switch opt() {\ncase some(h):\n    str s = h\ncase none:\n    print(0)\n}"),
        "R8",
        "15:17",
        "expected str, found int",
        "",
    );
    bad(
        &in_main("switch opt() {\ncase some(h):\n    print(h)\n}"),
        "R10",
        "13:5",
        "switch does not handle none",
        "add case none: …, or default:",
    );
    bad(
        &in_main("switch get() {\ncase ok(h):\n    print(h)\n}"),
        "R10",
        "13:5",
        "switch does not handle err",
        "add case err: …, or default:",
    );
    bad(
        &in_main("switch get() {\ncase 1:\n    print(1)\ndefault:\n    print(2)\n}"),
        "R8",
        "14:10",
        "case 1 is int, the switch is over int!E",
        "",
    );
    bad(
        &in_main("switch opt() {\ncase some:\n    print(1)\ncase none:\n    print(2)\ndefault:\n    print(3)\n}"),
        "R10",
        "18:5",
        "default is never reached: every variant is handled",
        "remove default",
    );
    bad(
        &in_main("switch opt() {\ncase none:\n    print(1)\ncase none:\n    print(2)\ndefault:\n    print(3)\n}"),
        "R10",
        "16:10",
        "case none is already handled at main.dif:14:10",
        "",
    );
    bad(
        &in_main("switch get() {\ncase some:\n    print(1)\ndefault:\n    print(2)\n}"),
        "R8",
        "14:10",
        "`some` needs a switch over ?T, found int!E",
        "an int!E has the cases ok(n) and err(e)",
    );
    bad(
        &in_main("int n = 1\nswitch n {\ncase ok:\n    print(1)\ndefault:\n    print(2)\n}"),
        "R8",
        "15:10",
        "`ok` needs a switch over T!E, found int",
        "",
    );
    bad(
        &in_main("switch get() {\ncase ok(str s):\n    print(s)\ncase err:\n    print(0)\n}"),
        "R10",
        "14:13",
        "this pattern gives `s` a type, but `ok` already tells it",
        "case ok(s):",
    );
    bad(
        &in_main("switch get() {\ncase ok:\n    print(1)\ncase err(int e):\n    print(0)\n}"),
        "R10",
        "16:14",
        "this pattern gives `e` a type, but `err` already tells it",
        "case err(e):",
    );
    bad(
        &in_main("switch act() {\ncase ok(n):\n    print(n)\ncase err:\n    print(0)\n}"),
        "R10",
        "14:10",
        "`ok` has no value in void!E",
        "case ok:",
    );
    bad(
        &in_main("switch opt() {\ncase some:\n    print(1)\ncase none(n):\n    print(n)\n}"),
        "R10",
        "16:10",
        "`none` has no value",
        "case none:",
    );
    bad(
        &in_main("switch opt() {\ncase some(a), none:\n    print(1)\n}"),
        "R10",
        "14:10",
        "this case has several values, so it cannot name what `some` holds",
        "write a case of its own for some",
    );
    // a binding is used in its block; `_` skips; no parentheses matches anything
    let ok = in_main(
        "switch get() {\ncase ok(n):\n    print(n)\ncase err(_):\n    print(0)\n}\nswitch act() {\ncase ok:\n    print(1)\ncase err(e):\n    print(e)\n}\nswitch opt() {\ncase some:\n    print(1)\ndefault:\n    print(2)\n}",
    );
    assert_eq!(check_source(&ok), vec![]);
}

#[test]
fn return_paths() {
    // a function returning T!E needs a value on every path; void!E does not
    bad(
        "enum E { Bad }\nint!E f(int n) {\n    if n > 0 {\n        return n\n    }\n}\n",
        "R8",
        "2:7",
        "`f` does not return a value on every path",
        "end it with return, e.g. return 0",
    );
    assert_eq!(
        check_source(
            "enum E { Bad }\nvoid!E f(int n) {\n    if n > 0 {\n        return err(E.Bad)\n    }\n}\n"
        ),
        vec![]
    );
}

#[test]
fn tests_r18() {
    bad(
        "void check(int n) {\n    expect(n > 0)\n}\n",
        "R18",
        "2:5",
        "`expect` is used in `check`, but works only inside a test",
        "use assert(n > 0) in functions",
    );
    bad(
        "test \"sum\" {\n}\n\ntest \"sum\" {\n}\n",
        "R18",
        "4:6",
        "test \"sum\" is declared twice",
        "first declared at main.dif:1:6",
    );
    bad(
        "void f() {\n    test \"inner\" {\n    }\n}\n",
        "R18",
        "2:5",
        "this test is inside a function, but tests belong at the top level",
        "move it out of the function",
    );
    bad(
        "test \"\" {\n}\n",
        "R18",
        "1:6",
        "the name of this test is empty",
        "write what the test checks between the quotes",
    );
    bad(
        "test \"a {1} b\" {\n}\n",
        "R18",
        "1:6",
        "this test name contains `{…}`, but a test name is plain text",
        "remove the { }",
    );
    bad(
        "test \"x\" {\n    expect(1)\n}\n",
        "R9",
        "2:12",
        "condition is int, not bool",
        "compare explicitly: expect(1 != 0)",
    );
    bad(
        "test \"x\" {\n    return 1\n}\n",
        "R8",
        "2:12",
        "a test returns nothing; remove the value",
        "",
    );
    bad(
        "test \"x\" {\n    expect(1, 2)\n}\n",
        "R8",
        "2:5",
        "`expect` takes 1 argument, found 2",
        "",
    );
    // a test sees every declaration; `try` needs no error type there; `return` ends it
    let ok = "enum E { Bad }\nint!E get() {\n    return 1\n}\n\ntest \"a\" {\n    int n = try get()\n    if n == 1 {\n        return\n    }\n    expect(n == 2)\n}\n\ntest \"b\" {\n    expect_panic(\"overflow\", void() {\n        print(1)\n    })\n}\n";
    assert_eq!(check_source(ok), vec![]);
    // inside a test a lost change is reported like in a function (R6)
    bad(
        "test \"x\" {\n    int n = 1\n    n = 2\n}\n",
        "R6",
        "3:5",
        "`n` is changed but never read afterwards",
        "use the value, or remove the change",
    );
}

#[test]
fn main_forms_r1() {
    let m = |src: &str| {
        let (toks, _) = dif::lexer::lex(src);
        let (module, _) = dif::parser::parse(src, &toks, &[]);
        dif::checker::main_diag(&module).map(|d| d.msg)
    };
    assert_eq!(m("enum E { A }\nvoid!E main() {\n}\n"), None);
    assert_eq!(
        m("int!E main() {\n    return 1\n}\n").as_deref(),
        Some("`main` returns int!E, but must return void or void!E")
    );
    assert_eq!(
        m("?int main() {\n    return 1\n}\n").as_deref(),
        Some("`main` returns ?int, but must return void or void!E")
    );
}

#[test]
fn lost_changes_with_try_r6() {
    // `try` may end the function: a changed `mut` parameter is read there
    let ok = "enum E { Bad }\nint!E get() {\n    return 1\n}\n\nvoid!E fill(mut int n) {\n    n = 5\n    int a = try get()\n    n = a\n}\n\nvoid main() {\n    int k = 0\n    _ = fill(mut k)\n    print(k)\n}\n";
    assert_eq!(check_source(ok), vec![]);
    // the value after a `try` still overwrites: a change before it is lost only when
    // no path reads it
    let lost = "enum E { Bad }\nint!E get() {\n    return 1\n}\n\nint!E f() {\n    int n = 1\n    n = 2\n    n = try get()\n    return n\n}\n";
    bad(
        lost,
        "R6",
        "8:5",
        "`n` is changed but never read afterwards",
        "use the value, or remove the change",
    );
}

#[test]
fn lost_changes_per_field_r6() {
    let pre = "struct In {\n    int z\n}\n\nstruct P {\n    int x\n    int y\n    In inner\n    []int xs\n}\n\n";
    let ok = |body: &str| {
        let src = format!("{pre}void f(P p, int i) {{\n{body}}}\n");
        assert_eq!(check_source(&src), vec![], "{body}");
    };
    let lost = |body: &str, msg: &str| {
        let src = format!("{pre}void f(P p, int i) {{\n    P q = p\n{body}    print(q.y)\n}}\n");
        let d = check_source(&src);
        assert!(d.iter().any(|m| m.msg.contains(msg)), "{body}: {d:?}");
    };
    // field after field: reading `p.y` does not read `p.x`
    lost(
        "    q.x = 1\n",
        "`q.x` is changed but never read afterwards",
    );
    lost(
        "    q.inner.z = 1\n    print(q.inner.z)\n    q.inner.z = 2\n",
        "`q.inner.z`",
    );
    lost("    q.x = 1\n    q.x = 2\n    print(q.x)\n", "`q.x`");
    // the part, a part of it, or the whole containing it reads the change
    ok("    P q = p\n    q.x = 1\n    print(q.x)\n");
    ok("    P q = p\n    q.inner.z = 1\n    print(q.inner)\n");
    ok("    P q = p\n    q.inner.z = 1\n    print(q)\n");
    ok("    P q = p\n    q.x = 1\n    P r = q\n    print(r)\n");
    ok("    P q = p\n    q.xs[i] = 1\n    print(q.xs)\n");
    ok("    P q = p\n    q.xs[i] = 1\n    print(q.xs[0])\n");
    // over a loop
    ok("    P q = p\n    for int j in range(3) {\n        print(q.x)\n        q.x += 1\n    }\n");
    lost(
        "    for int j in range(3) {\n        q.x = j\n        print(q.y)\n    }\n",
        "`q.x`",
    );
    // over try
    let t =
        "enum E { Bad }\nint!E get() {\n    return 1\n}\n\nstruct P {\n    int x\n    int y\n}\n\n";
    let src =
        format!("{t}void!E f(mut P p) {{\n    p.x = 1\n    int a = try get()\n    p.y = a\n}}\n");
    assert_eq!(check_source(&src), vec![]);
}

#[test]
fn void_call_without_effect_r13() {
    let hint = "remove the call, or return a result and use it";
    bad(
        "void f(int n) {\n    int y = n + 1\n    print(y)\n}\nvoid g(int n) {\n    int y = n + 1\n}\nvoid main() {\n    f(1)\n    g(1)\n}\n",
        "R13",
        "10:5",
        "call of `g(1)` has no effect",
        hint,
    );
    // method without mut self: only its copy of self changes
    bad(
        "struct P {\n    int x\n}\nvoid P.touch() {\n    self.x += 1\n    int y = self.x\n}\nvoid main() {\n    P p = P{x: 1}\n    p.touch()\n    print(p)\n}\n",
        "R13",
        "10:5",
        "call of `p.touch()` has no effect",
        "take it as mut: void P.touch(mut self)",
    );
    // no effect through calls, also recursion
    let src = "void a(int n) {\n    int y = n\n}\nvoid r(int n) {\n    if n > 0 {\n        r(n - 1)\n    }\n}\nvoid main() {\n    a(1)\n    r(2)\n}\n";
    let got: Vec<String> = check_source(src)
        .iter()
        .map(|d| format!("{} {}", d.pos.line, d.msg))
        .collect();
    assert_eq!(
        got,
        [
            "10 call of `a(1)` has no effect",
            "11 call of `r(2)` has no effect"
        ]
    );
}

#[test]
fn void_call_with_effect_is_fine() {
    let src = "use std.io\nstruct P {\n    int x\n}\nvoid P.inc(mut self) {\n    self.x += 1\n}\nvoid bump(mut int n) {\n    n += 1\n}\nvoid say(int n) {\n    print(n)\n}\nvoid via(int n) {\n    say(n)\n}\nvoid fail() {\n    assert(false)\n}\nvoid main() {\n    P p = P{x: 1}\n    int n = 1\n    p.inc()\n    bump(mut n)\n    via(n)\n    []int xs = []\n    xs.push(n)\n    print(xs)\n    io.eprint(\"x\")\n    print(p)\n}\n\ntest \"t\" {\n    expect(1 == 1)\n}\n";
    assert_eq!(check_source(src), vec![], "{src}");
}

#[test]
fn mutual_recursion_without_effect_reports_once_r13() {
    let src = "void a(int n) {\n    if n > 0 {\n        b(n - 1)\n    }\n}\nvoid b(int n) {\n    a(n)\n}\nvoid main() {\n    a(2)\n}\n";
    let got: Vec<String> = check_source(src)
        .iter()
        .map(|d| format!("{} {}", d.pos.line, d.msg))
        .collect();
    assert_eq!(got, ["10 call of `a(2)` has no effect"]);
}

#[test]
fn call_of_function_parameter_is_an_effect_r13() {
    let src = "void times(int n, void() body) {\n    for int i in range(n) {\n        body()\n    }\n}\n\nint apply(int(int) f, int x) {\n    return f(x)\n}\n\nvoid main() {\n    times(2, void() {\n        print(1)\n    })\n    int r = apply(int(int v) { return v * 2 }, 21)\n    print(r)\n}\n";
    assert_eq!(check_source(src), vec![], "{src}");
}

#[test]
fn method_called_as_function_gets_the_method_form() {
    let r4 = |src: &str| (one(src).3, check_source(src)[0].fix.clone());
    let main = |b: &str| format!("void main() {{\n    int a = 3\n    {b}\n}}\n");
    let (hint, fix) = r4(&main("print(min(a, 2))"));
    assert_eq!(hint, "`min` is a method: a.min(2)");
    assert_eq!(fix.unwrap().text, "a.min(2)");
    let (hint, fix) = r4(&main("print(len([1, 2]))"));
    assert_eq!(hint, "`len` is a method: [1, 2].len()");
    assert_eq!(fix.unwrap().text, "[1, 2].len()");
    let (hint, _) = r4(&main("print(abs(a - 5))"));
    assert_eq!(hint, "`abs` is a method: (a - 5).abs()");
    assert_eq!(r4(&main("pritn(\"x\")")).0, "did you mean print?");
    assert_eq!(r4(&main("min(\"a\", \"b\")")).0, "");
}

fn ids(src: &str) -> Vec<&'static str> {
    check_source(src).iter().map(|d| d.id).collect()
}

/// `body` (lines at one level) as the block of `test "x"`.
fn in_test(body: &str) -> String {
    let lines: Vec<String> = body.lines().map(|l| format!("    {l}")).collect();
    format!("{PRE}test \"x\" {{\n{}\n}}\n", lines.join("\n"))
}

#[test]
fn expect_panic_r18() {
    // valid: several calls, a plain literal, a named function, and `panics` is a name again
    let ok = in_test("expect_panic(\"a\", void() {\n    print(1)\n})\nexpect(true)\nexpect_panic(\"b\", noop)\nint panics = 1\nexpect(panics == 1)");
    let ok = format!("{ok}\nvoid noop() {{\n    print(2)\n}}\n");
    assert_eq!(check_source(&ok), vec![], "{ok}");
    // outside a test: in a function and in a literal inside one
    let src = in_main("expect_panic(\"x\", void() {\n    print(1)\n})");
    bad(
        &src,
        "R18",
        "13:5",
        "`expect_panic` is used in `main`, but works only inside a test",
        "in a program assert(cond) aborts",
    );
    assert_eq!(ids(&src), ["R18.expect_panic_outside_test"]);
    // empty text, not a plain literal (a name, an interpolation, a concatenation)
    let src = in_test("expect_panic(\"\", void() {\n    print(1)\n})");
    bad(
        &src,
        "R18",
        "13:18",
        "the text for expect_panic is empty",
        "give the part of the panic message to look for",
    );
    assert_eq!(ids(&src), ["R18.panics_needs_text"]);
    for text in ["m", "\"a{1}\"", "\"a\" + \"b\""] {
        let src = in_test(&format!(
            "str m = \"a\"\nexpect_panic({text}, void() {{\n    print(m)\n}})"
        ));
        bad(
            &src,
            "R18",
            "14:18",
            &format!("`{text}` is not a fixed string, but expect_panic needs its text written out"),
            "write the text in quotes, without {…}",
        );
        assert_eq!(ids(&src), ["R18.expect_panic_text"], "{text}");
    }
    // the block: no parameters, no result; `try` needs a result type, a failing `expect` is no panic
    for lit in ["void(int n) {\n    print(n)\n}", "int() {\n    return 1\n}"] {
        let src = in_test(&format!("expect_panic(\"m\", {lit})"));
        assert_eq!(check_source(&src).len(), 1, "{src}");
        assert_eq!(check_source(&src)[0].code, "R8", "{src}");
    }
    let src = in_test("expect_panic(\"m\", void() {\n    int n = try get()\n    print(n)\n})");
    assert_eq!(ids(&src), ["R12.try_needs_result_fn"], "{src}");
    assert_eq!(
        check_source(&in_test(
            "expect_panic(\"m\", void() {\n    expect(1 == 1)\n})"
        )),
        vec![]
    );
    // count, predefined name, not a value
    bad(
        &in_test("expect_panic(\"m\")"),
        "R8",
        "13:5",
        "`expect_panic` takes 2 arguments, found 1",
        "",
    );
    bad(
        &in_test("int expect_panic = 1\nprint(expect_panic)"),
        "R4",
        "13:9",
        "`expect_panic` is a predefined name",
        "choose another name",
    );
    bad(
        &in_test("print(expect_panic)"),
        "R8",
        "13:11",
        "`expect_panic` is a function; call it: expect_panic(…)",
        "",
    );
}

#[test]
fn old_panics_head_r18() {
    let src = "test \"overflow\" panics \"integer overflow\" {\n\tint big = 9223372036854775807\n\tprint(big + 1)\n}\n";
    let ds = check_source(src);
    assert_eq!(ds.len(), 1, "{ds:#?}");
    let d = &ds[0];
    assert_eq!(
        (d.id, (d.pos.line, d.pos.col)),
        ("R18.panics_head", (1, 17))
    );
    assert_eq!(d.msg, "`panics` in the test head does not exist");
    assert_eq!(
        d.hint.as_deref(),
        Some("expect_panic(\"integer overflow\", void() { … })")
    );
    let fix = d.fix.as_ref().expect("a fix");
    assert_eq!((fix.offset as usize, fix.end as usize), (16, src.len() - 1));
    let want = "test \"overflow\" {\n\texpect_panic(\"integer overflow\", void() {\n\t\tint big = 9223372036854775807\n\t\tprint(big + 1)\n\t})\n}\n";
    let (out, diags, n) = dif::fix_source("main.dif", src, false);
    assert_eq!((out.as_str(), n, diags.len()), (want, 1, 0));
    // a second run changes nothing
    assert_eq!(
        dif::fix_source("main.dif", &out, false),
        (out.clone(), vec![], 0)
    );
    // the result is a passing test: it checks without a message
    assert_eq!(check_source(&out), vec![]);
}

#[test]
fn old_panics_head_variants_r18() {
    // blank lines stay blank, a comment moves with its line; two old tests in one file
    let src = "test \"a\" panics \"x\" {\n\t// why\n\n\tprint(1)\n}\n\ntest \"b\" panics \"y\" {\n\tprint(2)\n}\n";
    let want = "test \"a\" {\n\texpect_panic(\"x\", void() {\n\t\t// why\n\n\t\tprint(1)\n\t})\n}\n\ntest \"b\" {\n\texpect_panic(\"y\", void() {\n\t\tprint(2)\n\t})\n}\n";
    let (out, diags, n) = dif::fix_source("main.dif", src, false);
    assert_eq!((out.as_str(), n, diags.len()), (want, 2, 0));
    // escapes in the text are copied as written
    let src = "test \"a\" panics \"q\\\"\\n\" {\n\tprint(1)\n}\n";
    let (out, _, _) = dif::fix_source("main.dif", src, false);
    assert!(out.contains("expect_panic(\"q\\\"\\n\", void() {"), "{out}");
    // `try` in the body, a text that is not plain, an empty text: a note, no fix
    let bodies = [
        ("panics \"x\"", "\tint n = try get()\n\tprint(n)\n"),
        ("panics \"a{1}\"", "\tprint(1)\n"),
        ("panics \"\"", "\tprint(1)\n"),
    ];
    for (head, body) in bodies {
        let src = format!(
            "enum E {{ Bad }}\nint!E get() {{\n\treturn 1\n}}\n\ntest \"a\" {head} {{\n{body}}}\n"
        );
        let ds = check_source(&src);
        assert_eq!(ds.len(), 1, "{src}\n{ds:#?}");
        assert_eq!(
            (ds[0].id, ds[0].pos.line, ds[0].pos.col),
            ("R18.panics_head", 6, 10),
            "{src}"
        );
        assert!(ds[0].fix.is_none(), "{src}");
        let (out, _, n) = dif::fix_source("main.dif", &src, false);
        assert_eq!((out.as_str(), n), (src.as_str(), 0));
    }
    // without a text after `panics` there is one message as well
    let ds = check_source("test \"a\" panics {\n\tprint(1)\n}\n");
    assert_eq!(
        ds.iter().map(|d| d.id).collect::<Vec<_>>(),
        ["R18.panics_head"]
    );
}

#[test]
fn old_panics_head_keeps_a_raw_string_r18() {
    // every line moves one level, the closing backtick too: the value stays the same
    let src = "test \"a\" panics \"x\" {\n\tprint(`\n\t\ta\n\t`)\n}\n";
    let want =
        "test \"a\" {\n\texpect_panic(\"x\", void() {\n\t\tprint(`\n\t\t\ta\n\t\t`)\n\t})\n}\n";
    let (out, diags, n) = dif::fix_source("main.dif", src, false);
    assert_eq!((out.as_str(), n, diags.len()), (want, 1, 0));
}
