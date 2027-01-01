//! Type from the place (R27): every form that names a generic value (call, variant, function,
//! constructor, struct literal) at every place a type can come from, in the new form without
//! type arguments and in the old form with them. The new form runs; the old form is one message
//! per written `[…]` whose `dif fix` gives the new program exactly, and a second run changes
//! nothing. Where the place tells nothing, both forms keep their message and the fix changes
//! nothing, so no fixed program means something else.

use std::process::Command;

const DECLS: &str = "enum Tree[T] {
	Empty
	Leaf(T value)
}

struct Pair[A, B] {
	A first
	B second
}

[]T empty[T]() {
	return []
}

T max[ordered T](T a, T b) {
	if a > b {
		return a
	}
	return b
}

T id[T](T x) {
	return x
}

";

/// A form: its name, the type of its value, that type as a list element, the new and the old
/// expression, the id of the old form, a statement that shows a value `v`, what it prints, and
/// the id when no place tells the type.
struct Form {
    name: &'static str,
    ty: &'static str,
    elem: &'static str,
    new: &'static str,
    old: Option<&'static str>,
    old_id: &'static str,
    show: &'static str,
    out: &'static str,
    missing: &'static str,
}

const FORMS: &[Form] = &[
    Form {
        name: "call, type only in the return type",
        ty: "[]int",
        elem: "[]int",
        new: "empty()",
        old: Some("empty[int]()"),
        old_id: "R27.type_arg_inferred",
        show: "v.len()",
        out: "0",
        missing: "R27.type_arg_missing",
    },
    // the place gives the literals their type: `f64`, as the old form wrote it
    Form {
        name: "call, literal arguments",
        ty: "f64",
        elem: "f64",
        new: "max(3, 5)",
        old: Some("max[f64](3, 5)"),
        old_id: "R27.type_arg_inferred",
        show: "v / 2",
        out: "2.5",
        missing: "",
    },
    Form {
        name: "variant without values",
        ty: "Tree[int]",
        elem: "Tree[int]",
        new: "Tree.Empty",
        old: Some("Tree[int].Empty"),
        old_id: "R27.type_arg_inferred_variant",
        show: "v",
        out: "Tree.Empty",
        missing: "R27.type_arg_missing",
    },
    Form {
        name: "function value",
        ty: "int(int, int)",
        elem: "(int(int, int))",
        new: "max",
        old: Some("max[int]"),
        old_id: "R27.type_arg_inferred",
        show: "v(3, 5)",
        out: "5",
        missing: "R27.type_arg_missing",
    },
    Form {
        name: "constructor value",
        ty: "Tree[int](int)",
        elem: "(Tree[int](int))",
        new: "Tree.Leaf",
        old: Some("Tree[int].Leaf"),
        old_id: "R27.type_arg_inferred_variant",
        show: "v(2)",
        out: "Tree.Leaf(2)",
        missing: "R27.type_arg_missing",
    },
    // never had type arguments: the place has always told them
    Form {
        name: "struct literal",
        ty: "Pair[int, str]",
        elem: "Pair[int, str]",
        new: "Pair{first: 1, second: \"a\"}",
        old: None,
        old_id: "",
        show: "v",
        out: "Pair{first: 1, second: \"a\"}",
        missing: "R27.struct_needs_type",
    },
];

/// A place that tells the type: declarations before `main`, statements in `main` that end with
/// a variable `v`, and whether it prints `true` first. `{T}` is the type, `{L}` the list
/// element, `{E}` the expression, `{N}` the expression in the new form.
const PLACES: &[(&str, &str, &str, bool)] = &[
    ("declaration", "", "\t{T} v = {E}\n", false),
    ("assignment", "", "\t{T} v = {N}\n\tv = {E}\n", false),
    (
        "argument",
        "{T} pass({T} x) {\n\treturn x\n}\n\n",
        "\t{T} v = pass({E})\n",
        false,
    ),
    (
        "return",
        "{T} give() {\n\treturn {E}\n}\n\n",
        "\t{T} v = give()\n",
        false,
    ),
    (
        "field",
        "struct Hold {\n\t{T} x\n}\n\n",
        "\tHold h = Hold{x: {E}}\n\t{T} v = h.x\n",
        false,
    ),
    (
        "list element",
        "",
        "\t[]{L} l = [{E}]\n\t{T} v = l[0]\n",
        false,
    ),
    (
        "argument of a generic call",
        "",
        "\t{T} v = id({E})\n",
        false,
    ),
    (
        "operand of ==",
        "",
        "\t{T} v = {N}\n\tprint(v == {E})\n",
        true,
    ),
];

/// The program with `top` before `main` and `body` in it; `{E}` is `e`. With `show`, `main`
/// ends by printing what the form shows of `v`.
fn program(f: &Form, top: &str, body: &str, e: &str, show: bool) -> String {
    let fill = |s: &str| {
        s.replace("{T}", f.ty)
            .replace("{L}", f.elem)
            .replace("{N}", f.new)
            .replace("{E}", e)
    };
    let tail = if show {
        format!("\tprint({})\n", f.show)
    } else {
        String::new()
    };
    format!(
        "{DECLS}{}void main() {{\n{}{tail}}}\n",
        fill(top),
        fill(body)
    )
}

/// Output of the program, built warning-free as the backend promises.
fn run(src: &str) -> Result<String, String> {
    let c = dif::compile("main.dif", src.as_bytes()).map_err(|d| format!("{d:#?}"))?;
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let k = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dif-place-{}-{k}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (c_file, exe) = (dir.join("main.c"), dir.join("main"));
    std::fs::write(&c_file, c).unwrap();
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let built = Command::new(cc)
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-o"])
        .arg(&exe)
        .arg(&c_file)
        .arg("-lm")
        .output()
        .unwrap();
    let out = if built.status.success() {
        let r = Command::new(&exe).output().unwrap();
        Ok(String::from_utf8_lossy(&r.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&built.stderr).into_owned())
    };
    let _ = std::fs::remove_dir_all(&dir);
    out
}

/// What is wrong with the old form `old` in `src` at a place that tells the type: one message
/// at each `[` after the name, the new expression as hint, and a fix to `new_src`.
fn old_at_place(f: &Form, old: &str, src: &str, new_src: &str) -> Option<String> {
    let ds = dif::check_source(src);
    let name_len = old.find('[').unwrap();
    let written = src.matches(old).count();
    let mut wrong = Vec::new();
    if ds.len() != written {
        wrong.push(format!("{} messages for {written} old forms", ds.len()));
    }
    for d in &ds {
        let at = d.pos.offset as usize;
        let after_name = at >= name_len && src[at - name_len..].starts_with(old);
        if d.id != f.old_id || !after_name {
            wrong.push(format!("{} at {}:{}", d.id, d.pos.line, d.pos.col));
        }
        if d.hint.as_deref() != Some(f.new) || d.fix.is_none() {
            wrong.push(format!("hint {:?}, fix {:?}", d.hint, d.fix));
        }
    }
    let (out, left, _) = dif::fix_source("main.dif", src, false);
    if out != new_src || !left.is_empty() {
        wrong.push(format!("dif fix gives\n{out}\nleft {left:?}"));
    }
    let (again, _, n) = dif::fix_source("main.dif", &out, false);
    if n != 0 || again != out {
        wrong.push("a second dif fix changes the file".into());
    }
    (!wrong.is_empty()).then(|| wrong.join("; "))
}

#[test]
fn every_form_at_every_place() {
    let mut cells = 0;
    let mut failed = Vec::new();
    for f in FORMS {
        for (place, top, body, eq) in PLACES {
            cells += 1;
            let new_src = program(f, top, body, f.new, true);
            let want = format!("{}{}\n", if *eq { "true\n" } else { "" }, f.out);
            match run(&new_src) {
                Ok(out) if out == want => {}
                got => failed.push(format!("{}, {place}, new: {got:?}\n{new_src}", f.name)),
            }
            let Some(old) = f.old else { continue };
            cells += 1;
            let src = program(f, top, body, old, true);
            if let Some(why) = old_at_place(f, old, &src, &new_src) {
                failed.push(format!("{}, {place}, old: {why}\n{src}", f.name));
            }
        }
    }
    assert_eq!(cells, 8 * 6 + 8 * 5);
    assert!(
        failed.is_empty(),
        "{} of {cells} cells:\n{}",
        failed.len(),
        failed.join("\n\n")
    );
}

/// Without a place, the new form is one message: the type is missing (for the struct literal
/// its own message). The old form keeps its message without a fix, with a hint that names a
/// place, and `dif fix` changes nothing: `print(max[f64](3, 5) / 2)` must not become
/// `print(max(3, 5) / 2)`, which prints `2`, not `2.5`.
#[test]
fn every_form_without_a_place() {
    let mut failed = Vec::new();
    for f in FORMS {
        for (place, body) in [
            ("no place", "\tprint({E})\n"),
            ("argument of a generic call", "\tprint(id({E}))\n"),
        ] {
            let ds = dif::check_source(&program(f, "", body, f.new, false));
            let ids: Vec<_> = ds.iter().map(|d| d.id).collect();
            let want: &[&str] = if f.missing.is_empty() {
                &[]
            } else {
                &[f.missing]
            };
            if ids != want {
                failed.push(format!("{}, {place}, new: {ds:#?}", f.name));
            }
            let Some(old) = f.old else { continue };
            let src = program(f, "", body, old, false);
            let ds = dif::check_source(&src);
            // a constructor where no function is wanted lacks its values: inside a generic call
            // that is the call's missing type, the old form waits for it
            let old_d = ds.iter().find(|d| d.id == f.old_id);
            let ctor_in_call = f.name == "constructor value" && place != "no place";
            let without_fix = old_d.is_some_and(|d| {
                d.fix.is_none()
                    && d.hint
                        .as_deref()
                        .is_some_and(|h| h.starts_with("declare a variable with the type first: "))
            });
            let (out, _, n) = dif::fix_source("main.dif", &src, false);
            if ds.is_empty()
                || !(without_fix || ctor_in_call && old_d.is_none())
                || (n, out.as_str()) != (0, src.as_str())
            {
                failed.push(format!("{}, {place}, old: {ds:#?}", f.name));
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
}

/// Message and hint where nothing tells a type: the hint names a place, through the return
/// type, or through the argument that has no type of its own; what is known stands in it.
#[test]
fn hints_name_a_place() {
    let more = "int count[T]([]T xs) {\n\treturn xs.len()\n}\n\nPair[A, []B] half[A, B](A a) {\n\treturn Pair{first: a, second: []}\n}\n\n";
    let cases = [
        (
            "print(empty())",
            "cannot infer `T` for `empty`: no place names the type",
            "[]int xs = empty()",
        ),
        (
            "print(count([]))",
            "cannot infer `T` for `count`: no place names the type",
            "[]int xs = []",
        ),
        (
            "print(count(empty()))",
            "cannot infer `T` for `count`: no place names the type",
            "[]int xs = empty()",
        ),
        (
            "print(max)",
            "cannot infer `T` for `max`: no place names the type",
            "int(int, int) f = max",
        ),
        (
            "print(Tree.Empty)",
            "cannot infer `T` for `Tree.Empty`: no place names the type",
            "Tree[int] x = Tree.Empty",
        ),
        (
            "print(half(1))",
            "cannot infer `B` for `half`: no place names the type",
            "Pair[int, []int] x = half(1)",
        ),
        (
            "print(max[f64](3, 5))",
            "`[f64]` does not belong here: the compiler finds the type itself",
            "f64 x = max(3, 5)",
        ),
        (
            "print(Tree[int].Empty)",
            "`[int]` does not belong here: the compiler finds the type itself",
            "Tree[int] x = Tree.Empty",
        ),
        (
            "print(count[int]([]))",
            "`[int]` does not belong here: the compiler finds the type itself",
            "[]int xs = []",
        ),
    ];
    for (stmt, msg, hint) in cases {
        let src = format!("{DECLS}{more}void main() {{\n\t{stmt}\n}}\n");
        let ds = dif::check_source(&src);
        let got: Vec<_> = ds
            .iter()
            .map(|d| (d.msg.as_str(), d.hint.as_deref()))
            .collect();
        let lead = match msg.starts_with("cannot infer") {
            true => ", for example",
            false => ":",
        };
        let hint = format!("declare a variable with the type first{lead} {hint}");
        assert_eq!(got, [(msg, Some(hint.as_str()))], "{stmt}");
    }
}

/// An old form that tells `f64`: the expression, its type with `T` for `f64`, and that type as
/// a list element. Without its type arguments an `int` literal beside it would tell `T`.
const TELLS_F64: &[(&str, &str, &str)] = &[
    ("empty[f64]()", "[]T", "[]T"),
    ("max[f64](3, 5)", "T", "T"),
    ("Tree[f64].Empty", "Tree[T]", "Tree[T]"),
    ("Tree[f64].Leaf(3)", "Tree[T]", "Tree[T]"),
    ("id[f64]", "T(T)", "(T(T))"),
    ("conv[f64](3)", "Pair[[]T, int]", "Pair[[]T, int]"),
];

/// Where the old form `{E}` stands: the parameters of `see` before its last `T d`, and the
/// arguments for them. `{P}` is the type of the form, `{L}` the same as a list element.
const WRAPPED: &[(&str, &str, &str)] = &[
    ("alone", "{P} a", "{E}"),
    ("two", "{P} a, {P} b", "{E}, {E}"),
    ("in a list", "[]{L} a", "[{E}]"),
    ("two in a list", "[]{L} a", "[{E}, {E}]"),
    ("in a map", "map[str]{L} a", "{\"k\": {E}}"),
    ("in a variant", "Tree[{P}] a", "Tree.Leaf({E})"),
    ("in a function literal", "{L}() f", "{F}() { return {E} }"),
    ("in a call", "{P} a", "id({E})"),
    ("in a call, twice", "{P} a, {P} b", "id({E}), id(id({E}))"),
];

/// `print(see(…, 5) / 2)`: `2.5` where `T` is `f64`, `2` where it is `int`.
fn seen(form: &(&str, &str, &str), params: &str, args: &str, main: &str) -> String {
    let (e, ty, elem) = form;
    let fill = |s: &str| {
        s.replace("{A}", args)
            .replace("{E}", e)
            .replace("{P}", ty)
            .replace("{L}", elem)
            .replace("{F}", &elem.replace('T', "f64"))
    };
    format!(
        "{DECLS}Pair[[]R, U] conv[R, U](U x) {{\n\treturn Pair{{first: [], second: x}}\n}}\n\nT see[T]({}, T d) {{\n\treturn d\n}}\n\nvoid main() {{\n{}}}\n",
        fill(params),
        fill(main)
    )
}

/// The program after a user did what the first hint without a fix says: the declaration stands
/// above `main`'s last line, its variable where the old form stood.
fn follow_hint(src: &str, old: &str, k: usize) -> String {
    let ds = dif::check_source(src);
    let hint = ds[0].hint.as_deref().unwrap_or_default();
    let decl = hint
        .strip_prefix("declare a variable with the type first: ")
        .unwrap_or_else(|| panic!("no declaration in {ds:#?}\n{src}"));
    let (left, value) = decl.split_once(" = ").unwrap();
    let ty = left.rsplit_once(' ').unwrap().0;
    let line = src[..ds[0].pos.offset as usize].rfind('\n').unwrap() + 1;
    let (above, rest) = src.split_at(line);
    let rest = rest.replacen(old, &format!("v{k}"), 1);
    format!("{above}\t{ty} v{k} = {value}\n{rest}")
}

/// Fixed as far as `dif fix` goes, then by its hints, until nothing is left to say.
fn fixed_by_hand(src: &str, old: &str) -> String {
    let mut cur = src.to_string();
    for k in 0..5 {
        let (out, left, _) = dif::fix_source("main.dif", &cur, false);
        if left.is_empty() {
            return out;
        }
        cur = follow_hint(&out, old, k);
    }
    panic!("the hints lead nowhere:\n{cur}");
}

/// The type arguments of old forms are removed only where every type stays: the program prints
/// `2.5` after `dif fix`, and, where no fix is offered, after the user followed the hints.
#[test]
fn a_fix_keeps_every_type() {
    let mains = [
        // only the old forms tell `f64`: no fix
        ("\tprint(see({A}, 5) / 2)\n", false),
        // something else tells it, too
        ("\tf64 d = 5\n\tprint(see({A}, d) / 2)\n", true),
        ("\tf64 v = see({A}, 5)\n\tprint(v / 2)\n", true),
        // in the head of a statement with statements of its own
        (
            "\tif see({A}, 5) / 2 > 2 {\n\t\tprint(2.5)\n\t} else {\n\t\tprint(2)\n\t}\n",
            false,
        ),
    ];
    let mut fixes = 0;
    let mut failed = Vec::new();
    for form in TELLS_F64 {
        for (place, params, args) in WRAPPED {
            // a literal's result type is no generic type and no function type in this position
            if *place == "in a function literal" && form.2.contains(['[', '(']) && form.1 != "[]T" {
                continue;
            }
            for (main, told) in mains {
                let src = seen(form, params, args, main);
                let (out, left, n) = dif::fix_source("main.dif", &src, false);
                // a function literal names its result type itself
                let told = told || *place == "in a function literal";
                // the literal in it says `int` where the wrapper has no place of its own
                let literal = form.0.contains('3');
                let done = match (n, told) {
                    (0, true) => literal,
                    (0, false) => out == src && !left.is_empty(),
                    (_, told) => told && left.is_empty(),
                };
                fixes += usize::from(n > 0);
                let printed = run(&fixed_by_hand(&src, form.0));
                if !done || printed.as_deref() != Ok("2.5\n") {
                    failed.push(format!(
                        "{} {place}: {n} fixed, {printed:?}\n{main}{left:#?}",
                        form.0
                    ));
                }
            }
        }
    }
    assert!(fixes >= 60, "only {fixes} programs get a fix");
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
}

/// The messages of a program: id, text and hint.
fn messages(more: &str, main: &str) -> Vec<(&'static str, String, Option<String>)> {
    let src = format!("{DECLS}{more}void main() {{\n{main}}}\n");
    dif::check_source(&src)
        .into_iter()
        .map(|d| (d.id, d.msg, d.hint))
        .collect()
}

/// An argument is looked at before it is checked; what the look found is still reported.
#[test]
fn an_error_in_an_argument_is_reported_once() {
    let more = "Pair[A, B] mk[A, B](A a, B b) {\n\treturn Pair{first: a, second: b}\n}\n\nvoid run[T](T a, T(T) f) {\n\tprint(f(a))\n}\n\n";
    for stmt in [
        "int x = id(foo)",
        "int x = id(id(foo))",
        "int x = id(foo + 1)",
        "[]int x = id([foo])",
        "int x = id(foo(1))",
        "int x = max(foo, 3)",
        "Pair[int, str] x = mk(foo, \"a\")",
        "Tree[int] x = Tree.Leaf(foo)",
        "bool x = Tree.Leaf(1) == Tree.Leaf(foo)",
        "bool x = Tree.Leaf(foo) == Tree.Leaf(1)",
        "run(1, int a { return foo })",
        // no place: the unknown name is the reason, not the missing type
        "print(id(foo))",
        "print(Tree.Leaf(foo))",
    ] {
        let got = messages(more, &format!("\t{stmt}\n"));
        let want = ("R4.unknown_name", "unknown name `foo`".to_string(), None);
        assert_eq!(got, [want], "{stmt}");
    }
}

/// A const is checked once, on first use; that use may be one that is only looked at.
#[test]
fn an_error_in_a_const_is_reported_from_a_look() {
    let more = "struct Hold {\n\tTree[int] t = Tree.Leaf(C)\n}\n\nconst int C = foo\n\n";
    let ids: Vec<_> = messages(more, "\tprint(Hold{})\n")
        .into_iter()
        .map(|m| m.0)
        .collect();
    assert_eq!(ids, ["R4.unknown_name"]);
}

/// Instances without end are reported also where the call is only looked at.
#[test]
fn endless_instances_in_an_argument_are_reported() {
    let more = "int deep[T](T x, int n) {\n\treturn id(deep([x], n))\n}\n\n";
    let ids: Vec<_> = messages(more, "\tprint(deep(1, 2))\n")
        .into_iter()
        .map(|m| m.0)
        .collect();
    assert_eq!(ids, ["R27.instance_depth"]);
}

/// Each operand of `==` and `!=` is the place of the other, whichever side it is on.
#[test]
fn equality_does_not_depend_on_the_order() {
    let vars = "\t[]int e = []\n\t[]f64 fs = [1.5]\n";
    let pairs = [
        ("Tree.Leaf(3)", "Tree.Empty", "false"),
        ("id(e)", "empty()", "true"),
        ("e", "empty()", "true"),
        ("max(3.0, 5.0)", "max(3, 5)", "true"),
        ("Tree.Leaf(3)", "Tree.Leaf(3.5)", "false"),
        ("Tree.Leaf(3)", "Tree.Leaf(fs[0])", "false"),
    ];
    for (a, b, equal) in pairs {
        for (l, r) in [(a, b), (b, a)] {
            let src =
                format!("{DECLS}void main() {{\n{vars}\tprint(fs)\n\tprint({l} == {r})\n\tprint({l} != {r})\n}}\n");
            let unequal = if equal == "true" { "false" } else { "true" };
            let want = format!("[1.5]\n{equal}\n{unequal}\n");
            assert_eq!(run(&src), Ok(want), "{l} == {r}");
        }
    }
    // a literal is no place, on neither side
    for stmt in ["print(max(3, 5) == 5.0)", "print(5.0 == max(3, 5))"] {
        let ids: Vec<_> = messages("", &format!("\t{stmt}\n"))
            .into_iter()
            .map(|m| m.0)
            .collect();
        assert_eq!(ids, ["R8.binary_types"], "{stmt}");
    }
    // both sides told only by their own type arguments: removing them would compare `int`
    let src = format!("{DECLS}void main() {{\n\tprint(max[f64](3, 5) == max[f64](5, 5))\n}}\n");
    let (out, left, n) = dif::fix_source("main.dif", &src, false);
    assert_eq!((out.as_str(), left.len(), n), (src.as_str(), 2, 0));
}

/// A place that does not fit the value: a literal of another kind, a type of another shape.
#[test]
fn a_place_of_another_kind_tells_nothing() {
    let more = "Pair[T, T] twin[T]() {\n\treturn twin()\n}\n\n";
    let cases = [
        (
            "int k = id(2.5)",
            "R27.infer_conflict",
            "`T` is int from the place, found f64",
            None,
        ),
        (
            "Pair[int, str] p = twin()",
            "R27.type_arg_missing",
            "cannot infer `T` for `twin`: no place names the type",
            Some(
                "declare a variable with the type first, for example Pair[int, int] x = twin()"
                    .to_string(),
            ),
        ),
        (
            "str(int) f = max",
            "R8.type_mismatch",
            "expected str(int), found T(T, T)",
            None,
        ),
    ];
    for (stmt, id, msg, hint) in cases {
        let got = messages(more, &format!("\t{stmt}\n"));
        assert_eq!(got, [(id, msg.to_string(), hint)], "{stmt}");
    }
}

/// `conv[f64](3)` writes only the types no argument can tell; they count as if all stood there.
#[test]
fn type_arguments_for_the_result_only() {
    let conv = "Pair[[]R, U] conv[R, U](U x) {\n\treturn Pair{first: [], second: x}\n}\n\nR pull[R, U](Pair[[]R, U] p, R d) {\n\treturn p.first.first() ?? d\n}\n\n";
    let first = "declare a variable with the type first: ";
    let cases = [
        ("Pair[[]str, int] p = conv[str](3)", None),
        (
            "Pair[[]int, int] p = conv[str](3)",
            Some("Pair[[]str, int] x = conv(3)"),
        ),
        ("print(conv[str](3))", Some("Pair[[]str, int] x = conv(3)")),
        (
            "print(pull(conv[f64](3), 5) / 2)",
            Some("Pair[[]f64, int] x = conv(3)"),
        ),
    ];
    for (stmt, hint) in cases {
        let src = format!("{DECLS}{conv}void main() {{\n\t{stmt}\n}}\n");
        let ds = dif::check_source(&src);
        assert_eq!(ds.len(), 1, "{stmt}: {ds:#?}");
        assert_eq!(ds[0].id, "R27.type_arg_inferred", "{stmt}");
        assert_eq!(ds[0].fix.is_some(), hint.is_none(), "{stmt}");
        let want = hint.map_or("conv(3)".to_string(), |h| format!("{first}{h}"));
        assert_eq!(ds[0].hint.as_deref(), Some(want.as_str()), "{stmt}");
    }
}

/// One mistake, one message: type arguments that do not fit the place, or none that could.
#[test]
fn type_arguments_that_do_not_fit_are_one_message() {
    let first = "declare a variable with the type first: ";
    let cases = [
        ("[]int xs = empty[str]()", "[]str xs = empty()"),
        ("Tree[int] t = Tree[str].Empty", "Tree[str] x = Tree.Empty"),
        ("int(int, int) f = max[str]", "str(str, str) f = max"),
        (
            "Tree[int](int) f = Tree[str].Leaf",
            "Tree[str](str) f = Tree.Leaf",
        ),
        ("print(id(Tree[int].Leaf))", "Tree[int](int) f = Tree.Leaf"),
        // the literal would say `int`: its own variable gives it the written type
        ("print(Tree[?int].Leaf(3))", "?int value = 3"),
    ];
    for (stmt, hint) in cases {
        let src = format!("{DECLS}void main() {{\n\t{stmt}\n}}\n");
        let ds = dif::check_source(&src);
        let got: Vec<_> = ds
            .iter()
            .map(|d| (d.hint.clone().unwrap_or_default(), d.fix.is_some()))
            .collect();
        assert_eq!(got, [(format!("{first}{hint}"), false)], "{stmt}: {ds:#?}");
    }
}

/// A statement with another error means nothing yet: its type arguments stay until it is right.
#[test]
fn no_fix_beside_another_error() {
    let src = format!("{DECLS}void main() {{\n\tprint(max[int](foo, 3))\n\t[]int xs = empty[int]()\n\tprint(xs)\n}}\n");
    let (out, left, n) = dif::fix_source("main.dif", &src, false);
    assert_eq!(n, 1);
    assert_eq!(out, src.replace("empty[int]", "empty"));
    let ids: Vec<_> = left.iter().map(|d| d.id).collect();
    assert_eq!(ids, ["R27.type_arg_inferred", "R4.unknown_name"]);
}

/// The statements before and after it do not count.
#[test]
fn a_fix_between_two_wrong_statements() {
    let wrong = "\tprint(foo)\n";
    let old = "\t[]int xs = empty[int]()\n";
    let src = format!("{DECLS}void main() {{\n{wrong}{old}\tprint(bar)\n\tprint(xs)\n}}\n");
    let (out, left, n) = dif::fix_source("main.dif", &src, false);
    assert_eq!((out, n), (src.replace("empty[int]", "empty"), 1));
    let ids: Vec<_> = left.iter().map(|d| d.id).collect();
    assert_eq!(ids, ["R4.unknown_name", "R4.unknown_name"]);
}

/// The error need not be in the argument: the whole statement is still wrong.
#[test]
fn no_fix_where_the_statement_does_not_fit() {
    let src = format!(
        "{DECLS}void main() {{\n\tint n = 1\n\tstr s = max(max[int](n, 3), n)\n\tprint(s)\n}}\n"
    );
    let (out, left, n) = dif::fix_source("main.dif", &src, false);
    assert_eq!((out.as_str(), n), (src.as_str(), 0));
    let ids: Vec<_> = left.iter().map(|d| d.id).collect();
    assert_eq!(ids, ["R8.type_mismatch", "R27.type_arg_inferred"]);
}

/// Two statements that would ask for the same new instance: neither gets a fix.
#[test]
fn no_fix_in_a_second_statement_of_the_same_kind() {
    let stmt = "\tprint(see([max[f64](3, 5)], d) / 2)\n";
    let src = format!("{DECLS}T see[T]([]T a, T d) {{\n\treturn d\n}}\n\nvoid main() {{\n\tf64 d = 5\n{stmt}{stmt}}}\n");
    let (out, left, n) = dif::fix_source("main.dif", &src, false);
    assert_eq!((out.as_str(), left.len(), n), (src.as_str(), 2, 0));
}

/// The heads of a statement around `{E}`; `{B}` is the body of the block.
const HEADS: &[&str] = &[
    "if see({E}) {\n{B}\t}\n",
    "if see({N}) {\n\t} else if see({E}) {\n{B}\t}\n",
    "if see({N}) {\n{B}\t} else if see({E}) {\n\t}\n",
    "while see({E}) {\n{B}\t\tbreak\n\t}\n",
    "for {L} w in one({E}) {\n\t\tprint(see(w))\n{B}\t}\n",
    "switch count({E}) {\n\tcase 1:\n{B}\tdefault:\n\t\tprint(0)\n\t}\n",
    "for int k in 0..count({E}) {\n\t\tprint(k)\n{B}\t}\n",
    "if count({E}) > 1 {\n\t\tprint(2)\n\t} else {\n{B}\t}\n",
];

/// Lines a block body cannot have.
const BODY_ERRORS: &[&str] = &[
    "\t\tprint(nope)\n",
    "\t\tMissing m = 1\n",
    "\t\tint q = \"a\"\n",
    "\t\tprint(see(nope))\n",
    "\t\tif true {\n\t\t\tprint(nope)\n\t\t}\n",
    "\t\tprint(max[int](nope, 3))\n",
    "\t\treturn 1\n",
    "\t\tif see(nope) {\n\t\t}\n",
    "\t\tprint(1 + \"a\")\n",
    "\t\tnope = 1\n",
];

/// The body of a block is not part of its head: an error there does not stop the fix in the
/// head, and the program means the same as if the body had been right.
#[test]
fn an_error_in_a_body_does_not_stop_the_fix_in_the_head() {
    let (mut programs, mut fixes) = (0, 0);
    for f in FORMS {
        let Some(old) = f.old else { continue };
        let top = "bool see({T} v) {\n\treturn true\n}\n\nint count({T} v) {\n\treturn 1\n}\n\n[]{L} one({T} v) {\n\treturn [v]\n}\n\n";
        for head in HEADS {
            let body = |line: &str| format!("\t{}", head.replace("{B}", line));
            let right = program(f, top, &body("\t\tprint(1)\n"), old, false);
            let (fixed, _, n) = dif::fix_source("main.dif", &right, false);
            for error in BODY_ERRORS {
                let wrong = program(f, top, &body(&format!("\t\tprint(1)\n{error}")), old, false);
                let (out, left, _) = dif::fix_source("main.dif", &wrong, false);
                let at = format!("{}: {head:?} {error:?}\n{out}\n{left:#?}", f.name);
                // the error line is not the only line that may read `see(…)`
                assert_eq!(out.replacen(error, "", 1), fixed, "{at}");
                assert!(!left.is_empty(), "{at}");
                programs += 1;
                fixes += usize::from(n > 0);
            }
            if n == 0 {
                continue;
            }
            let new = program(f, top, &body("\t\tprint(1)\n"), f.new, false);
            assert_eq!(run(&fixed), run(&new), "{}: {head:?}", f.name);
        }
    }
    assert!(programs >= 400, "only {programs} programs");
    assert!(fixes >= 320, "only {fixes} programs with a fix in the head");
}

#[test]
fn a_fix_in_the_head_keeps_the_error_in_the_body() {
    // a loop alone names no type for `empty()`: there an argument beside it does
    let two = "[]T two[T]([]T a, []T b) {\n\treturn a\n}\n\n";
    for head in [
        "if z == empty[int]()",
        "while z != empty[int]()",
        "for int x in two(z, empty[int]())",
    ] {
        let src = format!(
            "{DECLS}{two}void main() {{\n\t[]int z = []\n\tprint(z)\n\t{head} {{\n\t\tprint(nope)\n\t}}\n}}\n"
        );
        let (out, left, n) = dif::fix_source("main.dif", &src, false);
        assert_eq!((out, n), (src.replace("empty[int]", "empty"), 1), "{head}");
        let ids: Vec<_> = left.iter().map(|d| d.id).collect();
        assert_eq!(ids, ["R4.unknown_name"], "{head}");
    }
}

/// A function literal written in a head is part of it.
#[test]
fn an_error_in_a_literal_in_the_head_stops_the_fix() {
    let more = "bool both([]int xs, int() f) {\n\treturn xs.len() == f()\n}\n\n";
    let src = format!(
        "{DECLS}{more}void main() {{\n\tif both(empty[int](), () {{\n\t\tprint(nope)\n\t\treturn 0\n\t}}) {{\n\t\tprint(1)\n\t}}\n}}\n"
    );
    let (out, _, n) = dif::fix_source("main.dif", &src, false);
    assert_eq!((out, n), (src, 0));
}

#[test]
fn a_const_with_another_error_gets_no_fix() {
    let src =
        format!("{DECLS}const []int Z = empty[int]() + nope\n\nvoid main() {{\n\tprint(Z)\n}}\n");
    let (out, left, n) = dif::fix_source("main.dif", &src, false);
    assert_eq!((out.as_str(), n), (src.as_str(), 0));
    let ids: Vec<_> = left.iter().map(|d| d.id).collect();
    assert_eq!(ids, ["R27.type_arg_inferred", "R4.unknown_name"]);
}

/// A declaration with an unknown type does not hide what a later line gets wrong.
#[test]
fn an_unknown_type_does_not_hide_a_later_use_of_the_name() {
    let got = messages("", "\tFoo a = bar\n\tint c = bar\n");
    let got: Vec<_> = got.into_iter().map(|m| (m.0, m.1)).collect();
    let want = [
        ("R4.unknown_type", "unknown type `Foo`".to_string()),
        ("R4.unknown_name", "unknown name `bar`".to_string()),
    ];
    assert_eq!(got, want);
}

/// Generic functions that may fail or give nothing, and values to call them with.
const FALLIBLE: &str = "T!str keep[T](T x) {
	return x
}

?T maybe[T](T x) {
	return x
}

[]T!str decode[T](str text) {
	return []
}

?[]T nothing[T]() {
	return none
}

?T!str found[T]() {
	return none
}

T!E fail[T, E](T x) {
	return x
}

";

/// `body` in a function whose result takes the failures of a `T!str` (`void!str`) or a `?T`.
fn fallible(body: &str) -> Vec<(&'static str, String, Option<String>)> {
    let nothing = body.contains("maybe(") || body.contains("nothing(");
    let (ret, end) = match nothing {
        true => ("?int", "\treturn none\n"),
        false => ("void!str", ""),
    };
    let src = format!(
        "{DECLS}{FALLIBLE}{ret} go(int n, f64 f, ?int may) {{\n\t{body}\n\tprint(x)\n{end}}}\n\nvoid main() {{\n\tprint(go(1, 2.5, 3))\n}}\n"
    );
    dif::check_source(&src)
        .into_iter()
        .map(|d| (d.id, d.msg, d.hint))
        .collect()
}

/// `U x = try f(a)` and `U x = f(a) ?? u` take what `U!E x = f(a)` and `?U x = f(a)` take, and
/// nothing else: a place never turns an `int` variable into a float.
#[test]
fn a_place_behind_try_tells_what_it_tells_the_call_alone() {
    let types = [
        ("int", "0"),
        ("f64", "0"),
        ("u8", "0"),
        ("str", "\"\""),
        ("[]int", "[]"),
        ("Tree[int]", "Tree.Empty"),
    ];
    let args = [
        "3",
        "300",
        "2.5",
        "1 + 2",
        "n",
        "f",
        "may",
        "\"a\"",
        "[]",
        "[n]",
        "Tree.Empty",
    ];
    let mut accepted = 0;
    for (ty, default) in types {
        for arg in args {
            let alone = [
                fallible(&format!("{ty}!str x = keep({arg})")).is_empty(),
                fallible(&format!("?{ty} x = maybe({arg})")).is_empty(),
            ];
            let opened = [
                fallible(&format!("{ty} x = try keep({arg})")).is_empty(),
                fallible(&format!("{ty} x = try maybe({arg})")).is_empty(),
            ];
            let with_default = fallible(&format!("{ty} x = keep({arg}) ?? {default}")).is_empty();
            assert_eq!(opened[0], alone[0], "{ty} x = try keep({arg})");
            assert_eq!(with_default, alone[0], "{ty} x = keep({arg}) ?? {default}");
            // `?T` with an optional `T` has no written type
            if arg != "may" {
                assert_eq!(opened[1], alone[1], "{ty} x = try maybe({arg})");
            }
            accepted += usize::from(alone[0]);
        }
    }
    assert!(
        (10..types.len() * args.len() / 2).contains(&accepted),
        "{accepted}"
    );
}

/// Where nothing names the type, the hint is a line that compiles as it stands.
#[test]
fn a_call_behind_try_without_a_place_gets_a_line_that_compiles() {
    let cases = [
        ("print(try decode(\"x\"))", "[]int xs = try decode(\"x\")"),
        (
            "print((try (decode(\"x\"))).len())",
            "[]int xs = try (decode(\"x\"))",
        ),
        (
            "print(decode(\"x\") ?? [1])",
            "[]int!str xs = decode(\"x\")",
        ),
        ("print(nothing() ?? [1])", "?[]int x = nothing()"),
        ("print(try nothing())", "[]int xs = try nothing()"),
        ("print(try found())", "?int x = try found()"),
        (
            "print(id(try decode(\"x\")))",
            "[]int xs = try decode(\"x\")",
        ),
        ("print(id(decode(\"x\")))", "[]int!str xs = decode(\"x\")"),
        ("print(try keep([]))", "[]int x = []"),
        ("print(try keep({}))", "map[str]int x = {}"),
        ("print(try keep(none))", "?int x = none"),
        (
            "for int i in try decode(\"x\"): print(i)",
            "[]int xs = try decode(\"x\")",
        ),
        ("print(try keep([[]]))", "[]int xs = []"),
    ];
    for (stmt, line) in cases {
        let got = fallible(&format!("int x = 1\n\t{stmt}"));
        let missing = got.iter().find(|m| m.0 == "R27.type_arg_missing");
        let hint = missing.and_then(|m| m.2.as_deref()).unwrap_or_default();
        let shown = hint.split_once("type first, for example ").map(|h| h.1);
        assert_eq!(shown, Some(line), "{stmt}: {got:#?}");
        let var = line
            .split(" = ")
            .next()
            .unwrap()
            .rsplit(' ')
            .next()
            .unwrap();
        let rest = if var == "x" {
            String::new()
        } else {
            format!("\n\tint x = {var}.len()")
        };
        let as_written = match line.contains("!str xs") {
            true => format!("{line}\n\tprint(xs)\n\tint x = 1"),
            false => format!("{line}{rest}"),
        };
        assert_eq!(fallible(&as_written), [], "{line}");
    }
}

/// The error of the call is checked as before, and a place tells nothing about it.
#[test]
fn try_keeps_its_own_messages_at_a_place() {
    let no_error_type = "only an argument can tell `E`: a place tells no error type";
    let cases = [
        (
            "int!str x = fail(3)",
            "R27.type_arg_missing",
            "cannot infer `E` for `fail`: no place names the type",
            Some(no_error_type.to_string()),
        ),
        (
            "str x = try keep(3)",
            "R27.infer_conflict",
            "`T` is str from the place, found int",
            None,
        ),
        (
            "f64 x = try keep(n)",
            "R8.type_mismatch",
            "expected f64, found int",
            Some("f64(try keep(n))".to_string()),
        ),
        (
            "int x = try fail(3)",
            "R27.type_arg_missing",
            "cannot infer `E` for `fail`: no place names the type",
            Some(no_error_type.to_string()),
        ),
        (
            "[]int x = try decode(\"x\") or 3",
            "R8.type_mismatch",
            "expected str, found int",
            None,
        ),
        (
            "[]int x = try []",
            "R12.try_operand",
            "`try` needs a result of type T!E or ?T, found []int",
            Some("remove try".to_string()),
        ),
    ];
    for (stmt, id, msg, hint) in cases {
        assert_eq!(fallible(stmt), [(id, msg.to_string(), hint)], "{stmt}");
    }
}

/// An argument that waits for its own instance is not answered by the place: `T` is `?int` here,
/// and no `keep` with `int` is written that nobody calls.
#[test]
fn a_waiting_argument_asks_for_no_other_instance() {
    let main = "T!str keep[T](T x) {\n\treturn x\n}\n\nT id[T](T x) {\n\treturn x\n}\n\nvoid!str main() {\n\t?int may = 3\n\tint x = try keep(id(may)) ?? 1\n\tprint(x)\n}\n";
    let c = dif::compile("main.dif", main.as_bytes()).unwrap();
    assert!(c.contains("_keep_"), "{c}");
    assert!(!c.contains("_keep_int_"), "{c}");
}

/// Behind the `:` of a `void!E` function stands a statement: no place, and none of type `void`.
#[test]
fn try_behind_the_colon_of_a_function_without_a_value_has_no_place() {
    let more = format!("{FALLIBLE}void!str side(): try found()\n\n");
    let hint = "declare a variable with the type first, for example ?int x = try found()";
    assert_eq!(
        messages(&more, "\tprint(side())\n"),
        [(
            "R27.type_arg_missing",
            "cannot infer `T` for `found`: no place names the type".to_string(),
            Some(hint.to_string())
        )]
    );
}
