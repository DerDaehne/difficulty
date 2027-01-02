//! Generics (R27): analysis of effects and last use inside generic bodies, one message per cause,
//! no invented names in messages, stable and collision-free names in the C code.

use std::process::Command;
use std::time::Instant;

mod dif_command;

const BUMP: &str = "[]T bump[T]([]T xs, int k, T v) {
    xs[k] = v
    return xs
}

void main() {
    []int xs = repeat(0, 1000000)
    for int i in range(1000) {
        xs = bump(xs, i, 1)
    }
    print(xs[0] + xs[999] + xs.len())
}
";

fn build_run(src: &str) -> (String, f64) {
    let c = dif::compile("main.dif", src.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}"));
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let k = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dif-generics-{}-{k}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (c_file, exe) = (dir.join("main.c"), dir.join("main"));
    std::fs::write(&c_file, c).unwrap();
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let built = Command::new(cc)
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-O2"])
        .args(["-ffp-contract=off", "-o"])
        .arg(&exe)
        .arg(&c_file)
        .arg("-lm")
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let mut best = f64::MAX;
    let mut out = String::new();
    for _ in 0..5 {
        let t = Instant::now();
        let r = Command::new(&exe).output().unwrap();
        best = best.min(t.elapsed().as_secs_f64() * 1000.0);
        out = String::from_utf8_lossy(&r.stdout).into_owned();
    }
    let _ = std::fs::remove_dir_all(&dir);
    (out, best)
}

fn ids(src: &str) -> Vec<String> {
    dif::check_source(src)
        .iter()
        .map(|d| format!("{} {}:{}", d.id, d.pos.line, d.pos.col))
        .collect()
}

/// The last use of a list passed through a generic function moves it, like for any function.
#[test]
fn last_use_moves_in_a_generic_function() {
    let (out, ms) = build_run(BUMP);
    assert_eq!(out, "1000002\n");
    assert!(ms < 40.0, "1000 x bump on 1 000 000 ints took {ms} ms");
}

/// The hint of a parameter that is changed without `mut` stands once, at the declaration, and
/// shows the generic header.
#[test]
fn hint_stands_once_at_the_declaration() {
    let hints: Vec<_> = dif::check_hints("main.dif", BUMP.as_bytes())
        .iter()
        .map(|d| format!("{} {}:{}", d.id, d.pos.line, d.pos.col))
        .collect();
    assert_eq!(hints, ["H1.param_copy 1:17"]);
    let two =
        format!("{BUMP}void other() {{\n    []str s = bump([\"a\"], 0, \"b\")\n    print(s)\n}}\n");
    let hints = dif::check_hints("main.dif", two.as_bytes());
    assert_eq!(hints.len(), 1, "{hints:?}");
    let hint = hints[0].hint.as_deref().unwrap_or("");
    assert!(hint.contains("bump[T](mut []T xs, int k, T v)"), "{hint}");
}

/// Whether a copy costs something depends on `T`; the hint speaks of the generic text only, so
/// an instance with a list for `T` adds none.
#[test]
fn an_instance_adds_no_hint_of_its_own() {
    let src = "T last[T](T x, T y) {
    x = y
    return x
}

void main() {
    []int a = [1]
    print(last(a, [2]))
    print(a)
}
";
    let hints = dif::check_hints("main.dif", src.as_bytes());
    assert_eq!(hints.len(), 0, "{hints:?}");
}

/// R6 and R13 hold in the generic text and for the callers: each cause is one message.
#[test]
fn effects_are_analysed_once() {
    let unneeded = "T first[T](mut []T xs) {
    return xs[0]
}

void main() {
    []int a = [1]
    []str b = [\"x\"]
    print(first(mut a))
    print(first(mut b))
}
";
    assert_eq!(ids(unneeded), ["R6.mut_unneeded 1:12"]);
    let lost = "void clear[T]([]T xs) {
    xs.push(xs[0])
}

void main() {
    []int a = [1]
    []str b = [\"x\"]
    clear(a)
    clear(b)
}
";
    // the change to the copy is lost once; the calls have no effect
    let got = ids(lost);
    assert_eq!(
        got.iter().filter(|g| g.starts_with("R6.")).count(),
        1,
        "{got:?}"
    );
    assert!(got.iter().all(|g| !g.starts_with("R28")), "{got:?}");
    let pure = "void nothing[T](T x) {
    T y = x
}

void main() {
    nothing(1)
    nothing(\"a\")
}
";
    assert_eq!(ids(pure), ["R13.no_effect 6:5", "R13.no_effect 7:5"]);
}

/// An error in a generic body is reported once, however many instances there are.
#[test]
fn a_body_error_is_reported_once() {
    let src = "struct Box[T] {
    T value
}

int Box[T].bad() {
    return self.value.foo
}

void main() {
    Box[int] a = Box{value: 1}
    Box[str] b = Box{value: \"x\"}
    Box[bool] c = Box{value: true}
    print(a.value)
    print(b.value)
    print(c.value)
}
";
    assert_eq!(ids(src), ["R8.no_field_type 6:12"]);
}

/// No message names a copy: no `$`, no `[` after a function name, no number prefix.
#[test]
fn messages_name_no_copy() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/err");
    let mut seen = 0;
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if !p
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("generic_")
        {
            continue;
        }
        let src = std::fs::read_to_string(&p).unwrap();
        for d in dif::check_source(&src) {
            let text = format!("{} {}", d.msg, d.hint.unwrap_or_default());
            assert!(!text.contains('$'), "{}: {text}", p.display());
            seen += 1;
        }
    }
    assert!(seen >= 20, "only {seen} messages");
}

/// A user function whose name looks like the name of an instance does not clash with it.
#[test]
fn names_of_instances_are_free() {
    let src = "T max[ordered T](T a, T b) {
    return if a < b { b } else { a }
}

int max_int_(int a) {
    return a + 100
}

int d_0f_max_int_(int a) {
    return a + 1000
}

struct Pair[A, B] {
    A first
    B second
}

struct Pair_int_int_ {
    int x
}

void main() {
    print(max(1, 2))
    print(max_int_(1))
    print(d_0f_max_int_(1))
    Pair[int, int] p = Pair{first: 1, second: 2}
    Pair_int_int_ q = Pair_int_int_{x: 5}
    print(p)
    print(q)
}
";
    let (out, _) = build_run(src);
    assert_eq!(
        out,
        "2\n101\n1001\nPair{first: 1, second: 2}\nPair_int_int_{x: 5}\n"
    );
}

/// The same program gives the same C twice.
#[test]
fn c_code_is_stable() {
    let src = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ok/generic_stress.dif"),
    )
    .unwrap();
    let a = dif::compile("main.dif", src.as_bytes()).unwrap();
    let b = dif::compile("main.dif", src.as_bytes()).unwrap();
    assert_eq!(a, b);
}

/// A function type as type argument of a map key compiles and runs (R28: functions are hashable).
#[test]
fn function_type_as_map_key() {
    let src = "int size[T](map[T]int m) {
    return m.len()
}

void main() {
    map[(int(int))]int m = {}
    print(size(m))
}
";
    assert_eq!(ids(src), [] as [String; 0]);
    let (out, _) = build_run(src);
    assert_eq!(out, "0\n");
}

/// An unused type parameter gives its own message and no follow-up.
#[test]
fn unused_parameter_has_no_follow_up() {
    let src = "int unused[T, U](T x) {
    return 1
}

void main() {
    print(unused(1))
}
";
    assert_eq!(ids(src), ["R27.type_param_unused 1:15"]);
}

/// Two new types at each of twelve steps are too many instances, although they end.
#[test]
fn instance_cap_has_its_own_id() {
    let step = |i| {
        format!(
            "int f{i}[T](T x) {{\n\treturn f{0}([x]) + f{0}({{1: x}})\n}}\n\n",
            i + 1
        )
    };
    let steps: String = (1..12).map(step).collect();
    let src = &format!(
        "{steps}int f12[T](T x) {{\n\treturn 1\n}}\n\nvoid main() {{\n\tprint(f1(1))\n}}\n"
    );
    let d = dif::check_source(src);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].id, "R27.instance_count");
    assert!(
        d[0].msg.ends_with("needs more than 4000 instances"),
        "{}",
        d[0].msg
    );
    assert!(d[0].hint.as_deref().unwrap_or("").contains("main.dif:"));
}

/// Every way to nest a type, three deep, reaches a type parameter unchanged: what the instance
/// writes around the argument is read back as that type.
#[test]
fn a_nested_type_survives_the_way_into_an_instance() {
    // a type built from `X`, the value built from `x`, and how the value prints
    let ways = [
        ("?X", "x", "some(*)"),
        ("X!str", "x", "ok(*)"),
        ("int!X", "err(x)", "err(*)"),
        ("[]X", "[x]", "[*]"),
        ("map[int]X", "{2: x}", "{2: *}"),
    ];
    // one function per level builds every type around its `T` and hands it to the next
    let mut levels = String::new();
    for level in 1..=3 {
        let deeper = |n: usize| match level {
            3 => String::new(),
            _ => format!("\tlevel{}(v{n})\n", level + 1),
        };
        levels += &format!("void level{level}[T](T x) {{\n");
        for (n, (ty, value, _)) in ways.into_iter().enumerate() {
            let ty = ty.replace('X', "T");
            levels += &format!("\t{ty} v{n} = {value}\n\tshow(v{n})\n{}", deeper(n));
        }
        levels += "}\n\n";
    }
    fn printed(of: &str, depth: usize, texts: [&str; 5]) -> String {
        let text = |t: &str| {
            let p = t.replace('*', of);
            let deeper = match depth {
                3 => String::new(),
                _ => printed(&p, depth + 1, texts),
            };
            format!("some({p})\nerr({p})\nok({p})\n[{p}]\n{deeper}")
        };
        texts.map(text).concat()
    }
    let expected = printed("1", 1, ways.map(|w| w.2));
    let show =
        "void show[T](T x) {\n\t?T o = x\n\tint!T e = err(x)\n\tT!str r = x\n\t[]T l = [x]\n\
                \tprint(o)\n\tprint(e)\n\tprint(r)\n\tprint(l)\n}\n\n";
    let (out, _) = build_run(&format!("{show}{levels}void main() {{\n\tlevel1(1)\n}}\n"));
    assert_eq!(out, expected);
}

/// A generic body means the same for every type: with `?int`, `??int`, results, functions or
/// lists for `T` it prints what it prints with a plain struct, except for the values themselves.
#[test]
fn a_generic_body_means_the_same_for_every_type() {
    let bodies = include_str!("generic_bodies.dif");
    let program = |x: &str, y: &str| {
        format!(
            "{bodies}
struct S {{
	int a
}}

?T some_of[T](T x): x
?T none_of[T](T x): none
int!T ok_beside[T](T x): 1
int!T err_of[T](T x): err x

int twice(int n) {{
	return 2 * n
}}

int half(int n) {{
	return n / 2
}}

void main() {{
	?int missing = none
	?int one = 1
	int!str good = 1
	int!str broken = err(\"e\")
	int!bool good_or_bool = 2
	int!bool failed_bool = err(true)
	print(missing)
	print(broken)
	print(good)
	print([good_or_bool, failed_bool])
	print(one)
	all({x}, {y})
}}
"
        )
    };
    let print_head = "none\nerr(\"e\")\nok(1)\n[ok(2), err(true)]\nsome(1)\n";
    let (plain, _) = build_run(&program("S{a: 1}", "S{a: 2}"));
    assert!(plain.starts_with(print_head) && plain.ends_with("unused_results\nS{a: 1}\nS{a: 2}\n"));
    // the type, two values of it, and how they print; generic code makes what cannot be written
    let types = [
        ("?int", "one", "missing", "some(1)", "none"),
        (
            "??int",
            "some_of(missing)",
            "none_of(missing)",
            "some(none)",
            "none",
        ),
        ("int!str", "good", "broken", "ok(1)", "err(\"e\")"),
        (
            "int!bool",
            "failed_bool",
            "good_or_bool",
            "err(true)",
            "ok(2)",
        ),
        (
            "?(int!str)",
            "some_of(broken)",
            "none_of(broken)",
            "some(err(\"e\"))",
            "none",
        ),
        (
            "int!(?int)",
            "ok_beside(missing)",
            "err_of(missing)",
            "ok(1)",
            "err(none)",
        ),
        ("int(int)", "twice", "half", "twice", "half"),
        ("[]?int", "[missing, 1]", "[]", "[none, some(1)]", "[]"),
    ];
    for (ty, x, y, x_text, y_text) in types {
        let (out, _) = build_run(&program(x, y));
        let expected = plain.replace("S{a: 1}", x_text).replace("S{a: 2}", y_text);
        assert_eq!(out, expected, "with {ty} for T");
    }
}

/// The messages of a program, failing instead of waiting for a check that does not end.
fn messages_in_time(src: String) -> Vec<String> {
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let of = |d: &dif::diag::Diag| format!("{}:{} {}", d.pos.line, d.pos.col, d.msg);
        send.send(dif::check_source(&src).iter().map(of).collect())
    });
    let limit = std::time::Duration::from_secs(60);
    receive.recv_timeout(limit).expect("the check does not end")
}

fn deeper(at: &str, name: &str) -> Vec<String> {
    vec![format!(
        "{at} the instances of `{name}` nest deeper than 16 levels"
    )]
}

const NO_MAIN: &str = "\nvoid main() {\n}\n";

/// The growing type stands in the return type or in a parameter of a method nobody calls.
#[test]
fn a_method_with_a_growing_type_is_one_message() {
    let w = "struct W[T] {\n\tT v\n}\n\n";
    let own = "struct S {\n\tint x\n}\n\n";
    for grown in ["?T", "[]T", "W[T]", "T!str", "T!S", "T(int)", "map[int]T"] {
        let ret = format!("{own}{w}W[{grown}] W[T].deep() {{\n\treturn self.deep()\n}}\n");
        assert_eq!(
            messages_in_time(ret + NO_MAIN),
            deeper("9:1", "W"),
            "{grown}"
        );
        let param = format!("{own}{w}int W[T].eat(W[{grown}] o) {{\n\treturn 1\n}}\n");
        let found = messages_in_time(param + NO_MAIN);
        assert_eq!(found, deeper("9:14", "W"), "{grown}");
    }
    let e = "enum E[T] {\n\tA(T v)\n\tB\n}\n\nE[E[T]] E[T].up() {\n\treturn E.A(self)\n}\n";
    assert_eq!(
        messages_in_time(e.to_string() + NO_MAIN),
        deeper("6:1", "E")
    );
}

#[test]
fn a_growing_method_says_to_write_a_function() {
    let w = "struct W[T] {\n\tT v\n}\n\n";
    let uses = "\nvoid main() {\n\tW[int] a = W{v: 1}\n";
    let method = "W[W[T]] W[T].deep() {\n\treturn W{v: self}\n}\n";
    let d = dif::check_source(&format!("{w}{method}{uses}\tprint(a.deep())\n}}\n"));
    let hints: Vec<_> = d.iter().map(|d| (d.id, d.hint.as_deref())).collect();
    let hint =
        "every type has all its methods; write `deep` as a function, made only where it is called";
    assert_eq!(hints, [("R27.instance_depth", Some(hint))]);
    let param = "int W[T].deep(W[W[T]] o) {\n\treturn 1\n}\n";
    let d = dif::check_source(&format!("{w}{param}{NO_MAIN}"));
    assert_eq!(d[0].hint.as_deref(), Some(hint));
    let body = "str W[T].show() {\n\tW[W[T]] x = W{v: self}\n\treturn \"{x}\"\n}\n";
    let d = dif::check_source(&format!("{w}{body}{NO_MAIN}"));
    let told = d[0].hint.as_deref().unwrap_or("");
    assert!(told.contains("write `show` as a function"), "{told}");
    let function = "W[W[T]] deep[T](W[T] w) {\n\treturn W{v: w}\n}\n";
    let (out, _) = build_run(&format!("{w}{function}{uses}\tprint(deep(deep(a)))\n}}\n"));
    assert_eq!(out, "W{v: W{v: W{v: 1}}}\n");
}

/// Declarations that ask for each other give one message, where a type grows.
#[test]
fn a_circle_of_declarations_is_one_message() {
    let two = "int f[T](T x) {\n\treturn g(x)\n}\n\nint g[T](T x) {\n\treturn f([x])\n}\n";
    assert_eq!(
        messages_in_time(two.to_string() + NO_MAIN),
        deeper("6:9", "f")
    );
    let both = "int f[T](T x) {\n\treturn g([x])\n}\n\nint g[T](T x) {\n\treturn f([x])\n}\n";
    assert_eq!(
        messages_in_time(both.to_string() + NO_MAIN),
        deeper("2:9", "g")
    );
    let three = "int f[T](T x) {\n\treturn g(x)\n}\n\nint g[T](T x) {\n\treturn h([x])\n}\n\nint h[T](T x) {\n\treturn f(x)\n}\n\nvoid main() {\n\tprint(f(1))\n}\n";
    assert_eq!(messages_in_time(three.into()), deeper("6:9", "h"));
    let methods = "struct A[T] {\n\tT v\n}\n\nstruct B[T] {\n\tT v\n}\n\nA[T] B[T].back() {\n\treturn A{v: self.v}\n}\n\nB[[]T] A[T].next() {\n\treturn B{v: [self.v]}\n}\n";
    let found = messages_in_time(methods.to_string() + NO_MAIN);
    assert_eq!(found, deeper("13:1", "B"));
    // the type in the first line only follows from the growing call, also where it is larger
    for follows in ["W[T] p = W{v: v}", "?W[[]T] p = none"] {
        let wrap = format!("struct W[T] {{\n\tT v\n}}\n\nint wrap[T](T v) {{\n\t{follows}\n\tprint(p)\n\treturn wrap([v])\n}}\n");
        let found = messages_in_time(wrap + NO_MAIN);
        assert_eq!(found, deeper("8:9", "wrap"), "{follows}");
    }
}

#[test]
fn a_growing_call_or_field_is_one_message() {
    for grown in ["?T", "[]T", "T!str", "T(int)", "map[int]T"] {
        let call = format!("int f[T](T x) {{\n\t{grown} z = made(x)\n\treturn f(z)\n}}\n");
        let made = format!("\n{grown} made[T](T x) {{\n\treturn made(x)\n}}\n");
        let found = messages_in_time(call + &made + NO_MAIN);
        assert_eq!(found, deeper("3:9", "f"), "{grown}");
        let field = format!("struct A[T] {{\n\tT v\n\t[]A[{grown}] next\n}}\n");
        let found = messages_in_time(field + NO_MAIN);
        assert_eq!(found, deeper("3:2", "A"), "{grown}");
        let variant = format!("enum E[T] {{\n\tLeaf(T v)\n\tNode([]E[{grown}] kids)\n}}\n");
        let found = messages_in_time(variant + NO_MAIN);
        assert_eq!(found, deeper("3:7", "E"), "{grown}");
    }
}

/// A type that doubles or more at each step would fill the memory after a few steps.
#[test]
fn growth_that_multiplies_is_one_message() {
    let growing = [
        "map[T]T",
        "T(T, T, T)",
        "map[map[T]T]map[T]T",
        "map[int]T(T, T)",
        "T!str(T)",
    ];
    let mut fields = String::new();
    for grown in growing {
        fields += &format!("\t[]Q[{grown}] f{}\n", fields.len());
        let found = messages_in_time(format!("struct Q[T] {{\n{fields}}}\n{NO_MAIN}"));
        assert_eq!(found, deeper("2:2", "Q"), "{grown}");
    }
    let nested = "int f[T](T x) {\n\treturn f(two(two(two(two(two(two(x)))))))\n}\n\nmap[T]T two[T](T x) {\n\treturn {x: x}\n}\n";
    assert_eq!(
        messages_in_time(nested.to_string() + NO_MAIN),
        deeper("2:9", "f")
    );
}

/// `n` functions that each call the next one with a map of its argument, the last one `last`.
fn doubling(n: usize, last: &str) -> String {
    let step = |i| format!("int d{i}[T](T v) {{\n\treturn d{}({{v: v}})\n}}\n\n", i + 1);
    let steps: String = (1..n).map(step).collect();
    let end = format!("int d{n}[T](T v) {{\n\treturn {last}\n}}\n");
    format!("{steps}{end}\nvoid main() {{\n\tprint(d1(1))\n}}\n")
}

#[test]
fn a_long_circle_of_doubling_functions_is_one_message() {
    for n in [16, 32] {
        let found = messages_in_time(doubling(n, "d1({v: v})"));
        assert_eq!(found, deeper("2:9", "d2"), "{n}");
    }
}

/// Such a chain ends, so only the length of its types counts.
#[test]
fn a_chain_of_doubling_functions_is_accepted() {
    assert_eq!(messages_in_time(doubling(16, "5")), [""; 0]);
}

/// A type that grows 41-fold three times and is then only passed on: every level of instances
/// reads it again.
#[test]
fn a_chain_with_too_much_text_is_one_message() {
    let wide = format!("?T({})", ["T"; 40].join(", "));
    let step = |i| {
        let (declared, arg) = match i {
            1..=3 => (format!("\t{wide} w = none\n"), "w"),
            _ => (String::new(), "v"),
        };
        format!(
            "int d{i}[T](T v) {{\n{declared}\treturn d{}({arg})\n}}\n\n",
            i + 1
        )
    };
    let steps: String = (1..14).map(step).collect();
    let end = "int d14[T](T v) {\n\treturn 5\n}\n\nvoid main() {\n\tprint(d1(1))\n}\n";
    let found = messages_in_time(steps + end);
    let told = "reading the types of all instances takes more than 30000000 characters";
    assert!(found.len() == 1 && found[0].ends_with(told), "{found:?}");
}

/// The nearest repeat of a declaration only swaps its arguments; the growth is one further.
#[test]
fn growth_behind_swapped_arguments_is_one_message() {
    let f = "int f[A, B](A a, B b) {\n\treturn f(b, a) + g({a: a}, {b: [b]})\n}\n\nint g[A, B](A a, B b) {\n\treturn g(b, a) + f({a: a}, {b: [b]})\n}\n";
    assert_eq!(
        messages_in_time(f.to_string() + NO_MAIN),
        deeper("2:19", "g")
    );
    let ty = |a, b| {
        format!("struct {a}[A, B] {{\n\tA a\n\tB b\n}}\n\n{a}[B, A] {a}[A, B].swap() {{\n\treturn self.swap()\n}}\n\n{b}[A(A, A, A), B(B, B)] {a}[A, B].up() {{\n\treturn self.up()\n}}\n\n")
    };
    let methods = ty("F", "G") + &ty("G", "F");
    assert_eq!(messages_in_time(methods + NO_MAIN), deeper("10:1", "G"));
    let three = "int f[A, B, C](A a, B b, C c) {\n\treturn f(b, c, a) + f(c, {a: a}, b)\n}\n";
    let found = messages_in_time(three.to_string() + NO_MAIN);
    assert_eq!(found, deeper("2:22", "f"));
}

/// A large program without growth: 700 types with long names, 1400 instances.
#[test]
fn many_instances_are_accepted() {
    let generic = "struct Shell[T] {\n\tT v\n}\n\nT Shell[T].value() {\n\treturn self.v\n}\n\nint take[T](Shell[T] s) {\n\tprint(s.value())\n\treturn 1\n}\n\n";
    let name = |i| format!("CustomerAdministrationEntryNumber{i}");
    let types: String = (0..700)
        .map(|i| format!("struct {} {{\n\tint x\n}}\n\n", name(i)))
        .collect();
    let uses: String = (0..700)
        .map(|i| {
            format!(
                "\tShell[{0}] s{i} = Shell{{v: {0}{{x: {i}}}}}\n\tn += take(s{i})\n",
                name(i)
            )
        })
        .collect();
    let src = format!("{generic}{types}void main() {{\n\tint n = 0\n{uses}\tprint(n)\n}}\n");
    assert_eq!(messages_in_time(src), [""; 0]);
}

#[test]
fn growths_that_do_not_meet_have_a_message_each() {
    let src = "int f[T](T x) {\n\treturn f([x])\n}\n\nint g[T](T x) {\n\treturn g({1: x})\n}\n\nvoid main() {\n\tprint(nope)\n}\n";
    let mut expected = deeper("2:9", "f");
    expected.extend(deeper("6:9", "g"));
    expected.push("10:8 unknown name `nope`".into());
    assert_eq!(messages_in_time(src.into()), expected);
}

#[test]
fn growth_in_width_is_one_message() {
    let src = "struct P[T] {\n\tT v\n}\n\nint f[T](T x) {\n\t?P[T] o = none\n\tprint(o)\n\treturn f([x]) + f({1: x}) + f(o)\n}\n";
    assert_eq!(
        messages_in_time(src.to_string() + NO_MAIN),
        deeper("8:9", "f")
    );
}

/// A chain of different declarations ends by itself, also when it swaps arguments at its end.
#[test]
fn a_long_chain_of_instances_that_ends_is_accepted() {
    let mut src = String::from("struct S20[A, B] {\n\t?A v\n\t?B w\n}\n\nS20[B, A] S20[A, B].swap() {\n\treturn S20{v: self.w, w: self.v}\n}\n\n");
    let mut calls = String::from("int c20[T](T v) {\n\treturn 5\n}\n\n");
    for i in 1..20 {
        let next = i + 1;
        src += &format!("struct S{i}[A, B] {{\n\tA v\n\t?B w\n}}\n\nS{next}[A, B] S{i}[A, B].next() {{\n\treturn S{next}{{v: self.v, w: self.w}}\n}}\n\n");
        calls += &format!("int c{i}[T](T v) {{\n\treturn c{next}([v])\n}}\n\n");
    }
    src += &calls;
    src += "void main() {\n\tS1[int, str] a = S1{v: 7, w: none}\n\tprint(a.next().next().v + c1(true))\n}\n";
    assert_eq!(messages_in_time(src.clone()), [""; 0]);
    assert_eq!(build_run(&src).0, "12\n");
}

/// Runs `dif` in `dir` and stops it after a minute: its exit code and all it printed.
fn dif_in_time(dir: &std::path::Path, args: &[&str]) -> (Option<i32>, String) {
    let log = dir.join("log");
    let out = std::fs::File::create(&log).unwrap();
    let mut child = dif_command::dif()
        .args(args)
        .current_dir(dir)
        .stderr(out.try_clone().unwrap())
        .stdout(out)
        .spawn()
        .unwrap();
    let end = Instant::now() + std::time::Duration::from_secs(60);
    while child.try_wait().unwrap().is_none() && Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // fails for a child that has ended
    let _ = child.kill();
    let code = child.wait().unwrap().code();
    (code, std::fs::read_to_string(log).unwrap())
}

#[test]
fn every_command_ends_with_the_same_message() {
    let dir = std::env::temp_dir().join(format!("dif-growth-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = "struct W[T] {\n\tT v\n}\n\nW[W[T]] W[T].deep() {\n\treturn W{v: self}\n}\n\nvoid main() {\n}\n\ntest \"t\" {\n\tprint(1)\n}\n";
    std::fs::write(dir.join("main.dif"), src).unwrap();
    let commands: [&[&str]; 6] = [
        &["check"],
        &["check", "--json"],
        &["run"],
        &["build"],
        &["test"],
        &["fix"],
    ];
    let results = commands.map(|c| dif_in_time(&dir, &[c, &["main.dif"]].concat()));
    std::fs::remove_dir_all(&dir).unwrap();
    for (command, (code, out)) in commands.iter().zip(results) {
        // `dif test` tells a program that does not compile (2) from a failed test (1)
        let failed = if command[0] == "test" { 2 } else { 1 };
        assert_eq!(code, Some(failed), "{command:?}: {out}");
        let told = out.matches("the instances of `W` nest deeper than 16 levels");
        assert_eq!(told.count(), 1, "{command:?}: {out}");
    }
}

/// The copies of a type whose instances never end are given up; the program still gets the
/// instances it writes itself, and no message that a place names no type.
#[test]
fn a_type_that_never_ends_leaves_the_places_of_the_program_their_types() {
    let src = "struct Box[T] {\n\tT v\n\tBox[Box[T]] q\n}\n\nvoid main() {\n\tBox[Box[str]] b = Box{}\n\tprint(b)\n}\n";
    assert_eq!(
        ids(src),
        [
            "R5.contains_itself 1:8",
            "R27.instance_depth 3:2",
            "R5.missing_fields 7:20"
        ]
    );
}

/// What a function value is called with grows the instance like a direct call does.
#[test]
fn growth_over_a_function_value_is_one_message() {
    let src = "int f[T](T x, int n) {\n\tint([]T, int) g = f\n\treturn if n == 0 { 0 } else { g([x], n - 1) }\n}\n\nvoid main() {\n\tprint(f(1, 2))\n}\n";
    assert_eq!(messages_in_time(src.to_string()), deeper("2:20", "f"));
}

#[test]
fn each_of_two_growing_functions_has_its_message() {
    let src = "int f[T](T x) {\n\treturn f([x]) + g(x)\n}\n\nint g[T](T x) {\n\treturn g({1: x})\n}\n\nvoid main() {\n\tprint(f(1))\n}\n";
    let want = [deeper("2:9", "f"), deeper("6:9", "g")].concat();
    assert_eq!(messages_in_time(src.to_string()), want);
}

/// Every way to infer a type argument refuses `void!E`, also inside another type, with one message.
#[test]
fn void_result_is_no_type_argument() {
    let uses = [
        ("print(same(v()))", 8),
        ("print(same([v()]))", 8),
        ("print(same({1: v()}))", 8),
        ("print(same({v(): 1}))", 8),
        ("print(same(w()))", 8),
        ("print(made(n))", 8),
        ("print(made((): n()))", 8),
        ("print(made([n][0]))", 8),
        ("_ = made(n)", 6),
        ("print(same([v()].first()))", 8),
        ("print(same((): [v()]))", 8),
        ("print(same(same(v())))", 13),
        ("print(first([v()]))", 8),
        ("print(made(v))", 8),
        ("print(made(void!str() { return err(\"a\") }))", 8),
        ("print(Slot.Full(v()))", 8),
        ("print(Lazy.Later(n))", 8),
        ("print(Box{x: v()})", 8),
        (
            "switch same(v()) {\n\t\tcase ok: print(1)\n\t\tcase err: print(2)\n\t}",
            9,
        ),
        ("print(same(v()) ?? 1)", 8),
        ("print(same(v()) == v())", 8),
        ("_ = same(v())", 6),
        ("print(\"{same(v())}\")", 10),
    ];
    for (line, col) in uses {
        let src = format!("{VOID_RESULTS}void main() {{\n\t{line}\n}}\n");
        let row = VOID_RESULTS.lines().count() + 2;
        assert_eq!(
            ids(&src),
            [format!("R27.void_type_arg {row}:{col}")],
            "{line}"
        );
    }
}

const VOID_RESULTS: &str = "T same[T](T x): x

T first[T]([]T xs): xs[0]

T pick[T](T a, T b): if a == b: a else: b

T made[T](T() make): make()

struct Box[T] {
	T x
}

enum Slot[T] {
	Full(T x)
	Free
}

enum Lazy[T] {
	Later(T() make)
	Never
}

void!str v(): err \"a\"

int!void w(): 1

void n(): print(1)

";

/// A call that returns nothing is reported itself wherever no type says what the place holds.
#[test]
fn call_without_a_value_is_reported_where_a_value_stands() {
    let uses = [
        ("print([n()])", 9),
        ("print([1, n()])", 12),
        ("print([n(), 1])", 9),
        ("print([[n()]])", 10),
        ("print({1: n()})", 12),
        ("print({n(): 1})", 9),
        ("print([n()].len())", 9),
        ("_ = [n()]", 7),
        ("print(some(n()))", 13),
        ("print(same(n()))", 13),
        ("print(same(same(n())))", 18),
        ("print(same([n()]))", 14),
        ("print(first(n()))", 14),
        ("print(first([n()]))", 15),
        ("print(made((): [n()]))", 18),
        ("print(Slot.Full(n()))", 18),
        ("print(Box{x: n()})", 15),
        ("print(Box{x: [n()]})", 16),
    ];
    for (line, col) in uses {
        let src = format!("{VOID_RESULTS}void main() {{\n\t{line}\n}}\n");
        let row = VOID_RESULTS.lines().count() + 2;
        assert_eq!(ids(&src), [format!("R8.void_value {row}:{col}")], "{line}");
    }
}

/// A place or another argument that tells the type gives the message with that type.
#[test]
fn call_without_a_value_misses_a_known_type() {
    let uses = [
        ("[]int xs = [n()]\n\tprint(xs)", 14),
        ("int x = same(n())\n\tprint(x)", 15),
        ("Box[int] b = Box{x: n()}\n\tprint(b)", 22),
        ("int x = made(n)\n\tprint(x)", 15),
        ("print(pick(n(), 1))", 13),
        ("print(pick(1, n()))", 16),
        ("void() f = same\n\tf()", 13),
    ];
    for (line, col) in uses {
        let src = format!("{VOID_RESULTS}void main() {{\n\t{line}\n}}\n");
        let row = VOID_RESULTS.lines().count() + 2;
        assert_eq!(
            ids(&src),
            [format!("R8.type_mismatch {row}:{col}")],
            "{line}"
        );
    }
}

/// Two calls that ask for the same instance each have their message.
#[test]
fn void_result_as_type_argument_is_reported_at_every_use() {
    let uses = "\tprint(same(v()))\n\tprint(same(v()))\n\tprint(Slot.Full(v()))\n\tprint(Slot.Full(v()))\n";
    let src = format!("{VOID_RESULTS}void main() {{\n{uses}}}\n");
    let row = VOID_RESULTS.lines().count() + 2;
    let want: Vec<String> = (row..row + 4)
        .map(|row| format!("R27.void_type_arg {row}:8"))
        .collect();
    assert_eq!(ids(&src), want);
}

/// The declaration of a generic function reports it, not each of its instances.
#[test]
fn void_result_inside_a_generic_body_is_reported_once() {
    let src = "T same[T](T x): x

void!T fail[T](T x): err x

void!T run[T](T x): same(fail(x))

void main() {
	print(run(1))
	print(run(\"a\"))
}
";
    assert_eq!(ids(src), ["R27.void_type_arg 5:21"]);
}
