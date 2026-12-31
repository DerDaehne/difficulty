//! Names and types (spec R1, R2, R4, R8, R9, R11, R13, R14, R28, R29).

use dif::check_source;

/// The source wrapped in `void main() { … }`, each line indented by 4.
fn in_main(body: &str) -> String {
    let lines: Vec<String> = body.lines().map(|l| format!("    {l}")).collect();
    format!("void main() {{\n{}\n}}\n", lines.join("\n"))
}

/// Exactly one diagnostic: (code, message, hint).
fn one(src: &str) -> (&'static str, String, String) {
    let ds = check_source(src);
    assert_eq!(
        ds.len(),
        1,
        "expected one diagnostic for {src:?}, got {ds:#?}"
    );
    let d = &ds[0];
    (d.code, d.msg.clone(), d.hint.clone().unwrap_or_default())
}

fn clean(src: &str) {
    assert_eq!(check_source(src), vec![], "{src}");
}

#[test]
fn valid_programs() {
    clean("const int LIMIT = 2 * HALF\nconst int HALF = 50\n\nint twice(int n) {\n    return n * 2\n}\n\nvoid main() {\n    int total = 0\n    for int i in range(1, LIMIT) {\n        if i % 2 == 0 && i != 4 {\n            continue\n        } else if i > 90 {\n            break\n        }\n        total += twice(i)\n    }\n    str s = \"total {total}\" + \"!\"\n    bool fine = s != \"\" || !(total > 0)\n    _ = twice(1)\n    print(fine)\n}\n");
    clean("int sign(int n) {\n    if n < 0 {\n        return -1\n    } else if n == 0 {\n        return 0\n    } else {\n        return 1\n    }\n}\n\nvoid main() {\n    print(sign(-3))\n}\n");
    clean("int forever() {\n    while true {\n        print(1)\n    }\n}\n");
    // sibling blocks may reuse a name; parameters are local copies
    clean(&in_main(
        "if true {\n    int x = 1\n    print(x)\n}\nif true {\n    int x = 2\n    print(x)\n}",
    ));
    clean("void f(int n) {\n    n += 1\n    print(n)\n}\n");
    // constants are exact; only the result must fit (R8, R29)
    clean(&in_main("int a = -9223372036854775808\nint b = 18446744073709551615 - 9223372036854775808\nint c = 1 << 63\nint d = -7 / 2 + -7 % 3\nprint(a + b + c + d)"));
}

#[test]
fn names_r4() {
    let (code, msg, hint) = one(&in_main(
        "int n = 1\nif n > 0 {\n    int n = 2\n    print(n)\n}",
    ));
    assert_eq!(
        (code, msg.as_str()),
        ("R4", "`n` is already declared at main.dif:2:9")
    );
    assert_eq!(
        hint,
        "names are not redeclared inside their block; choose another name"
    );
    let (code, msg, hint) = one(&in_main("int total = 0\nprint(totl)"));
    assert_eq!(
        (code, msg.as_str(), hint.as_str()),
        ("R4", "unknown name `totl`", "did you mean total?")
    );
    // an unknown name is reported once
    assert_eq!(one(&in_main("print(x)\nprint(x)")).0, "R4");
    assert_eq!(
        one("const int A = 1\n\nvoid main() {\n    A = 2\n}\n").0,
        "R4"
    );
    assert_eq!(one(&in_main("const int k = 1\nk += 1")).0, "R4");
    assert_eq!(
        one(&in_main("int print = 1")).1,
        "`print` is a predefined name"
    );
    assert_eq!(one("void f() {\n}\n\nvoid f() {\n}\n").0, "R4");
    assert_eq!(one("void f(int f) {\n}\n").0, "R4");
    assert_eq!(
        one(&in_main("for int i in range(3) {\n    int i = 0\n}")).0,
        "R4"
    );
    assert_eq!(
        one("const int A = B\nconst int B = A\n").1,
        "`A` depends on itself"
    );
    assert_eq!(
        one("int f() {\n    return 1\n}\nconst int A = f()\n").1,
        "the value of the global const `A` is known only when the program runs"
    );
    assert_eq!(one(&in_main("Int x = 1")).2, "did you mean int?");
}

#[test]
fn declarations_r2() {
    let (code, msg, hint) = one(&in_main("count = 1"));
    assert_eq!(
        (code, msg.as_str(), hint.as_str()),
        (
            "R2",
            "`count` is not declared",
            "declare it with a type: int count = 1"
        )
    );
}

#[test]
fn types_r8() {
    let (code, msg, hint) = one(&in_main("print(\"41\" + 1)"));
    assert_eq!(
        (code, msg.as_str()),
        ("R8", "cannot apply `+` to str and int")
    );
    assert_eq!(hint, "build text with interpolation: \"{a}{b}\"");
    for body in [
        "bool b = 1",
        "int x = \"a\"",
        "int x = 9223372036854775808",
        "int x = 1\nx += \"a\"",
        "str s = \"a\" - \"b\"",
        "bool b = true < false",
        "int x = 1\nx()",
        "print(1, 2)",
        "float x = 1",
    ] {
        let (code, ..) = one(&in_main(body));
        assert!(code == "R8" || code == "R4", "{body}: {code}");
    }
    assert_eq!(
        one("int f(int a) {\n    return a\n}\n\nvoid main() {\n    print(f(true))\n}\n").1,
        "expected int, found bool"
    );
    assert_eq!(
        one("int f(int a) {\n    return a\n}\n\nvoid main() {\n    print(f())\n}\n").1,
        "`f` takes 1 argument, found 0"
    );
    assert_eq!(
        one("int f(int n) {\n    if n > 0 {\n        return 1\n    }\n}\n").1,
        "`f` does not return a value on every path"
    );
    assert_eq!(one("int f() {\n    return\n}\n").0, "R8");
    assert_eq!(one("void f() {\n    return 1\n}\n").0, "R8");
    // range(…) is a list of int: two variables are index and value (R11)
    clean(&in_main(
        "for int i, int x in range(3) {\n    print(i + x)\n}",
    ));
    assert_eq!(one(&in_main("for str s in range(3) {\n}")).0, "R8");
}

#[test]
fn conditions_r9() {
    let (code, msg, hint) = one(&in_main("int n = 3\nwhile n {\n    n -= 1\n}"));
    assert_eq!(
        (code, msg.as_str(), hint.as_str()),
        (
            "R9",
            "condition is int, not bool",
            "compare explicitly: while n != 0"
        )
    );
    assert_eq!(
        one(&in_main("str s = \"\"\nif s {\n}")).2,
        "compare explicitly: if s != \"\""
    );
    assert_eq!(
        one(&in_main("int n = 1\nbool b = n && true")).1,
        "operand of `&&` is int, not bool"
    );
    assert_eq!(one(&in_main("bool b = !1")).0, "R9");
}

#[test]
fn loops_r11_and_results_r13() {
    assert_eq!(one(&in_main("break")).1, "`break` outside a loop");
    // range(…) is an ordinary value of type []int
    assert_eq!(
        one(&in_main("int r = range(3)")).1,
        "expected int, found []int"
    );
    let (code, msg, hint) =
        one("int square(int n) {\n    return n * n\n}\n\nvoid main() {\n    square(3)\n}\n");
    assert_eq!(
        (code, msg.as_str()),
        ("R13", "result of `square(3)` is never used")
    );
    assert_eq!(
        hint,
        "use it, or discard it explicitly with `_ = square(3)`"
    );
    assert_eq!(
        one("void f() {\n}\n\nvoid main() {\n    _ = f()\n}\n").0,
        "R8"
    );
    assert_eq!(
        one("void f() {\n}\n\nvoid main() {\n    print(f())\n}\n").0,
        "R28"
    );
}

#[test]
fn certain_aborts_r14() {
    assert_eq!(
        one(&in_main("print(1 / 0)")).1,
        "`1 / 0` is a division by zero"
    );
    assert_eq!(
        one(&in_main("const int Z = 0\nprint(5 % Z)")).1,
        "`5 % 0` is a division by zero"
    );
    assert_eq!(
        one(&in_main("print(1 << 64)")).1,
        "shift by 64 out of range 0..63"
    );
    // with a variable the abort is not certain at compile time: a runtime check (R14)
    clean(&in_main("int z = 0\nprint(1 / z)"));
}

#[test]
fn main_r1() {
    let m = |src: &str| {
        let (toks, _) = dif::lexer::lex(src);
        let (module, _) = dif::parser::parse(src, &toks, &[]);
        dif::checker::main_diag(&module).map(|d| d.msg)
    };
    assert_eq!(m("void f() {\n}\n").as_deref(), Some("no `main` function"));
    assert_eq!(
        m("int main() {\n    return 0\n}\n").as_deref(),
        Some("`main` returns int, but must return void or void!E")
    );
    assert_eq!(m("void main() {\n}\n"), None);
    assert_eq!(m("enum E { A }\nvoid!E main() {\n}\n"), None);
    assert_eq!(
        m("void main(int n) {\n}\n").as_deref(),
        Some("`main` takes no parameters")
    );
}

#[test]
fn ten_thousand_lines_are_fast() {
    let mut src = String::new();
    for k in 0..1000 {
        src += &format!("int g{k}(int n) {{\n    int a = n * 2\n    if a > 10 {{\n        a -= 1\n    }}\n    for int i in range(a) {{\n        a += i\n    }}\n    return a\n}}\n\n");
    }
    src += "void main() {\n    print(g0(1))\n}\n";
    assert!(src.lines().count() >= 10_000);
    let t = std::time::Instant::now();
    clean(&src);
    // generous bound for debug builds; the release build is much faster
    assert!(t.elapsed().as_millis() < 1000, "{:?}", t.elapsed());
}

/// Each level is checked once: with two looks at every body this would take days.
#[test]
fn short_literals_inside_each_other_are_fast() {
    let calls = format!("{}leaf(){}", "run((): ".repeat(40), ")".repeat(40));
    let src = format!(
        "enum E {{ A }}\n\nvoid!E run(void!E() f): f()\n\nvoid!E leaf(): err A\n\nvoid!E go(): {calls}\n\nvoid main() {{\n    print(go())\n    _ = {calls}\n}}\n"
    );
    let t = std::time::Instant::now();
    clean(&src);
    assert!(t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
}

#[test]
fn long_chains_are_bounded() {
    // a long chain is a deep tree: one diagnostic instead of a stack overflow
    let sum = vec!["1"; 50_000].join(" + ");
    let ds = check_source(&in_main(&format!("print({sum})")));
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert!(ds[0].msg.contains("more than 1024 operators"));
    clean(&in_main(&format!("print({})", vec!["1"; 1000].join(" + "))));
    let mut consts: String = (0..20_000)
        .map(|k| format!("const int A{k} = A{} + 1\n", k + 1))
        .collect();
    consts += "const int A20000 = 0\n";
    let ds = check_source(&consts);
    assert_eq!(ds.len(), 1, "{:?}", &ds[..ds.len().min(3)]);
    assert_eq!(ds[0].code, "R4");
    // a call with the wrong number of arguments is one mistake, not also R13
    assert_eq!(
        one("int f(int a) {\n    return a\n}\n\nvoid main() {\n    f(1, 2)\n}\n").0,
        "R8"
    );
}

/// A typedef name is a module name like a struct's (R4): a variable or a type parameter of the
/// same name is already declared.
#[test]
fn typedef_names_are_module_names() {
    for (src, at) in [
        ("typedef int Op\n\nvoid main() {\n\tint Op = 3\n\tprint(Op)\n}\n", (4, 6)),
        ("typedef int T\n\nT first[T](T a) {\n\treturn a\n}\n\nvoid main() {\n\tprint(first(1))\n}\n", (3, 9)),
    ] {
        let ds = check_source(src);
        let d = ds.first().unwrap_or_else(|| panic!("{src}"));
        assert_eq!((d.id, d.pos.line, d.pos.col), ("R4.already_declared", at.0, at.1), "{src}");
    }
}

/// Only the call from outside the cycle is reported, also where the cycle has three functions.
#[test]
fn a_cycle_of_three_functions_is_reported_from_outside_only() {
    let src = "struct S {\n\tint n\n}\n\nvoid a(S s, int k) {\n\tif k > 0 {\n\t\tb(s, k - 1)\n\t}\n}\n\nvoid b(S s, int k) {\n\tc(s, k)\n}\n\nvoid c(S s, int k) {\n\ts.n += 1\n\ta(s, k)\n}\n\nvoid main() {\n\tS s = S{n: 1}\n\ta(s, 3)\n\tprint(s.n)\n}\n";
    let found: Vec<_> = check_source(src)
        .into_iter()
        .map(|d| {
            (
                d.id,
                d.pos.line,
                d.pos.col,
                d.msg,
                d.hint.unwrap_or_default(),
            )
        })
        .collect();
    let want = (
        "R13.no_effect",
        22,
        2,
        "call of `a(s, 3)` has no effect".to_string(),
        "remove the call, or return a result and use it".to_string(),
    );
    assert_eq!(found, [want]);
}

#[test]
fn a_replaced_change_of_a_mut_parameter_is_not_called_a_copy() {
    let body = "\tp.x = 1\n\tp = P{x: 2}\n";
    let function = format!("void f(mut P p) {{\n{body}}}\n");
    let literal = format!("void(mut P) f() {{\n\treturn mut P p {{\n{body}\t}}\n}}\n");
    for f in [function, literal] {
        let found = one(&format!("struct P {{\n\tint x\n}}\n\n{f}"));
        let want = "`p.x` is changed but never read afterwards";
        let hint = "use the value, or remove the change";
        assert_eq!(found, ("R6", want.to_string(), hint.to_string()));
    }
}

/// The value of a call, or another place it changed, uses its changes: of a variable, not of a
/// copy, and not if nothing takes them.
#[test]
fn a_change_by_a_call_is_lost_only_if_nothing_uses_the_call() {
    let head = "struct P {\n\tint x = 0\n}\n\nint P.next(mut self) {\n\tself.x += 1\n\treturn self.x\n}\n\nvoid!str P.step(mut self): self.x += 1\n\nint take(mut P p): p.next()\n\nvoid both(mut P p, mut P q) {\n\tp.x += 1\n\tq.x += 1\n}\n\n";
    let two = "P p = P{}\n\tP q = P{}\n\tboth(mut p, mut q)";
    for used in [
        "P p = P{}\n\tprint(p.next())".to_string(),
        "P p = P{}\n\tprint(take(mut p))".into(),
        "P p = P{}\n\tint(mut P) f = take\n\tprint(f(mut p))".into(),
        format!("{two}\n\tprint(q)"),
        format!("{two}\n\tprint(p)"),
    ] {
        clean(&format!("{head}void main() {{\n\t{used}\n}}\n"));
    }
    for lost in [
        "P p = P{}\n\t_ = p.next()",
        "P p = P{}\n\t_ = take(mut p)",
        "P p = P{}\n\t_ = p.step()",
        "P p = P{}\n\tprint(p.step())",
        "P p = P{}\n\tp.x = p.next()",
        "for P p in [P{}]: print(p.next())",
        "P q = P{}\n\tfor P p in [P{}]: both(mut p, mut q)\n\tprint(q)",
        "switch some_p() {\n\tcase some p: print(p.next())\n\tcase none: print(0)\n\t}",
    ] {
        let src = format!("{head}?P some_p(): P{{}}\n\nvoid main() {{\n\t{lost}\n}}\n");
        assert_eq!(one(&src).0, "R6", "{lost}");
    }
    let copied = one(&format!("{head}int f(P p): p.next()\n"));
    assert_eq!(copied.1, "the change to `p` is lost: `p` is a copy");
}

/// `xs[f(mut xs)]` looks up the element after `f` (R29), so that lookup reads the change.
#[test]
fn an_element_reads_what_its_index_changed() {
    let renew = "int renew(mut []int xs) {\n\txs = [7, 8]\n\treturn 1\n}\n\n";
    clean(&format!(
        "{renew}void main() {{\n\tfor []int xs in [[1]]: print(xs[renew(mut xs)])\n}}\n"
    ));
    let (code, ..) = one(&format!(
        "{renew}void main() {{\n\tfor []int xs in [[1]]: print(xs.slice(renew(mut xs), 1))\n}}\n"
    ));
    assert_eq!(code, "R6");
}
