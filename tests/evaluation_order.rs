//! What runs first (R29), where C leaves the order of operands and arguments to its compiler. The
//! programs are tests/ok/evaluation_order.dif and all the others in tests/ok.

use std::path::{Path, PathBuf};
use std::process::Command;

fn ok_programs() -> Vec<PathBuf> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ok");
    let paths = std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().path());
    let mut programs: Vec<_> = paths
        .filter(|p| p.extension().is_some_and(|e| e == "dif"))
        .collect();
    programs.sort();
    programs
}

fn c_of(src: &str) -> String {
    dif::compile("main.dif", src.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}"))
}

/// Runs the program under AddressSanitizer and UBSan: stdout, stderr and success; `None` if
/// there is no such compiler.
fn sanitized(test: &str, compiler: &str, c: &str) -> Option<(String, String, bool)> {
    if Command::new(compiler).arg("--version").output().is_err() {
        eprintln!("{compiler} not found, skipped");
        return None;
    }
    let name = format!("order-{}-{test}-{compiler}", std::process::id());
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.c"), c).unwrap();
    let built = Command::new(compiler)
        .args(["-std=c11", "-O1", "-g", "-fno-wrapv", "-ffp-contract=off"])
        .args([
            "-fsanitize=address,undefined",
            "-o",
            "main",
            "main.c",
            "-lm",
        ])
        .current_dir(&dir)
        .output()
        .unwrap();
    let run = Command::new(dir.join("main")).output();
    let _ = std::fs::remove_dir_all(&dir);
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    assert!(built.status.success(), "{}", text(&built.stderr));
    let run = run.unwrap();
    Some((text(&run.stdout), text(&run.stderr), run.status.success()))
}

#[test]
fn gcc_and_clang_run_the_operands_in_the_same_order() {
    let src = include_str!("ok/evaluation_order.dif");
    let want = include_str!("ok/evaluation_order.out").to_string();
    for compiler in ["gcc", "clang"] {
        if let Some(got) = sanitized("golden", compiler, &c_of(src)) {
            assert_eq!(got, (want.clone(), String::new(), true), "{compiler}");
        }
    }
}

/// `show` borrows its first parameter: the lookup still comes before the call in the second.
#[test]
fn the_lookup_of_a_borrowed_argument_aborts_before_the_next_argument_runs() {
    let src = "int say(int x) {
	print(\"say {x}\")
	return x
}

void show(str text, int x): print(\"{text} {x}\")

void main() {
	[]str names = [\"a\"]
	show(names[say(0)], say(1))
	show(names[9], say(2))
}
";
    for compiler in ["gcc", "clang"] {
        if let Some((out, err, _)) = sanitized("borrowed", compiler, &c_of(src)) {
            assert_eq!(out, "say 0\nsay 1\na 1\n", "{compiler}");
            let want = "panic: index 9 out of bounds for length 1 (main.dif:11:12)";
            assert!(err.starts_with(want), "{compiler}: {err}");
        }
    }
}

#[test]
fn every_index_runs_before_the_first_lookup_aborts() {
    let src = "int say(int x) {
	print(\"say {x}\")
	return x
}

void main() {
	[][]int rows = [[1, 2]]
	print(rows[9][say(1)])
}
";
    for compiler in ["gcc", "clang"] {
        if let Some((out, err, _)) = sanitized("abort", compiler, &c_of(src)) {
            assert_eq!(out, "say 1\n", "{compiler}");
            let want = "panic: index 9 out of bounds for length 1 (main.dif:8:12)";
            assert!(err.starts_with(want), "{compiler}: {err}");
        }
    }
}

#[test]
fn no_c_operand_reads_what_another_one_changes() {
    for path in ok_programs() {
        let c = c_of(&std::fs::read_to_string(&path).unwrap());
        assert_eq!(open_orders(&c), Vec::<String>::new(), "{}", path.display());
    }
}

#[test]
fn an_operand_that_reads_what_another_one_changes_is_found() {
    let open = [
        "dif_list_at(&t, d_xs, d_f((&(d_xs))), p, 1)",
        "dif_list_at(&t, dif_list_at(&t, (*d_g), 0), d_f((&((*d_g)))), p, 1)",
        "d_fn.fn(d_fn.env, d_f((&(d_fn))))",
        "(d_p.f_x + d_f((&(d_p))))",
        "d_f((&((*(int64_t *)dif_list_wat(&t, &(d_xs), 0)))), dif_list_inc(d_xs))",
    ];
    for c in open {
        assert_eq!(open_orders(c).len(), 1, "{c}");
    }
    let closed = [
        "(t0 = d_f((&(d_xs))), dif_list_at(&t, d_xs, t0, p, 1))",
        "d_f((&(d_xs)), d_ys)",
        "dif_put(\"d_xs, (\", d_f((&(d_xs))))",
        "g(1, // it's d_xs\n d_f((&(d_xs))))",
        "({ k_ = d_f((&(d_m))); dif_map_get(&t, d_m, &k_); })",
    ];
    for c in closed {
        assert_eq!(open_orders(c), Vec::<String>::new(), "{c}");
    }
}

/// The groups of C operands without a fixed order of which one changes a variable and another
/// one reads it, or makes a list unshared that another one copies.
fn open_orders(c: &str) -> Vec<String> {
    let c = without_strings(c);
    let mut open = Vec::new();
    for (at, _) in c.match_indices('(') {
        let is_call = c[..at].ends_with(is_name_char);
        let parts = parts_at_top(&c[at + 1..], &[", "]);
        if parts[0].starts_with('{') {
            continue; // `({ … })`: statements
        }
        let operands = parts.iter().map(|p| parts_at_top(p, OPERATORS));
        let groups: Vec<Vec<&str>> = match is_call {
            true => vec![operands.flatten().collect()],
            false => operands.collect(),
        };
        let clashes = groups.iter().filter(|g| clash(g));
        open.extend(clashes.map(|g| g.join(" | ")));
    }
    open
}

const OPERATORS: &[&str] = &[
    " + ", " - ", " * ", " / ", " == ", " != ", " < ", " > ", " <= ", " >= ", " & ", " | ", " ^ ",
];

fn clash(operands: &[&str]) -> bool {
    operands.iter().enumerate().any(|(k, a)| {
        let mut others = operands.iter().enumerate().filter(|(j, _)| *j != k);
        others.any(|(_, b)| {
            changed(a).iter().any(|n| names(b, n))
                || b.contains("_inc(") && looked_up(a).iter().any(|n| names(b, n))
        })
    })
}

/// The variables whose address a call inside `c` takes; `c` as a whole can be such an address.
fn changed(c: &str) -> Vec<&str> {
    let inner = c.match_indices("(&(").filter(|(at, _)| *at > 0);
    inner.filter_map(|(at, _)| variable(&c[at..])).collect()
}

/// The variables with a list that `c` makes unshared to write an element.
fn looked_up(c: &str) -> Vec<&str> {
    let lookups = c.match_indices("dif_list_wat(");
    lookups.filter_map(|(at, _)| variable(&c[at..])).collect()
}

/// The first variable of the program in `c`; `d_f(` is a function and `d_P *` a type.
fn variable(c: &str) -> Option<&str> {
    let words = c.split(|ch| !is_name_char(ch));
    words.into_iter().find(|w| {
        let end = w.as_ptr() as usize - c.as_ptr() as usize + w.len();
        w.starts_with("d_") && c[end..].starts_with([')', '.', ','])
    })
}

fn names(c: &str, variable: &str) -> bool {
    c.split(|ch| !is_name_char(ch)).any(|w| w == variable)
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `c` up to the bracket that closes it, cut at the separators outside of inner brackets.
fn parts_at_top<'c>(c: &'c str, separators: &[&str]) -> Vec<&'c str> {
    let (mut parts, mut start, mut depth) = (Vec::new(), 0, 0);
    for (at, ch) in c.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => {
                parts.push(&c[start..at]);
                return parts;
            }
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
        let separator = separators.iter().find(|s| c[at..].starts_with(**s));
        if let (0, Some(s)) = (depth, separator) {
            parts.push(&c[start..at]);
            start = at + s.len();
        }
    }
    parts.push(&c[start..]);
    parts
}

/// `c` without comments, with every string and character constant empty.
fn without_strings(c: &str) -> String {
    let (mut out, mut quote, mut escaped) = (String::new(), None, false);
    for ch in c.chars() {
        match quote {
            Some('\n') if ch != '\n' => {}
            Some(_) if escaped => escaped = false,
            Some(_) if ch == '\\' => escaped = true,
            Some(q) if ch == q => quote = None,
            Some(_) => {}
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch == '/' && out.ends_with('/') => quote = Some('\n'),
            None => out.push(ch),
        }
    }
    out
}
