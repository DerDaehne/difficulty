//! Every way a file can name `std.io`, against every place a standard type or function is
//! written (R16). `{s}` is the name the file gives `std.io`.

use std::path::Path;

mod dif_command;

use dif::diag::{Diag, Pos};
use dif::{Memory, Start};

struct Naming {
    name: &'static str,
    uses: &'static str,
    /// What the code calls `std.io`.
    s: &'static str,
}

const NAMINGS: [Naming; 4] = [
    Naming {
        name: "plain",
        uses: "use std.io\n",
        s: "io",
    },
    Naming {
        name: "alias",
        uses: "use std.io as sio\n",
        s: "sio",
    },
    Naming {
        name: "os_as_io",
        uses: "use std.io as sio\nuse std.os as io\n",
        s: "sio",
    },
    Naming {
        name: "own_io",
        uses: "use std.io as sio\nuse io\n",
        s: "sio",
    },
];

const OWN_IO: &str = "enum IoErr {\n\tMine\n}\n";

fn source(uses: &str, body: &str, s: &str) -> String {
    format!("{uses}\n{body}").replace("{s}", s)
}

fn check(src: &str) -> Vec<Diag> {
    let files = [("main.dif", src), ("io.dif", OWN_IO)];
    let owned = |(k, v): (&str, &str)| (k.to_string(), v.as_bytes().to_vec());
    let memory = Memory(files.into_iter().map(owned).collect());
    dif::check_program(&Start::single("main.dif", src.as_bytes()), &memory, false).diags
}

/// Runs a program next to the own `io.dif`; returns (stdout, stderr, exit code).
fn run(cell: &str, src: &str) -> (String, String, i32) {
    let dir = std::env::temp_dir().join(format!("dif-alias-{}-{cell}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.dif"), src).unwrap();
    std::fs::write(dir.join("io.dif"), OWN_IO).unwrap();
    let r = dif_command::dif()
        .current_dir::<&Path>(&dir)
        .args(["run", "main.dif"])
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (
        text(&r.stdout),
        text(&r.stderr),
        r.status.code().unwrap_or(-1),
    )
}

/// Type, call, `mut` parameter, generic call, failure type and switch pattern at once.
const VALID: &str = "T same[T](T v) {
\treturn v
}

void touch(mut {s}.IoErr e) {
\te = {s}.IoErr.NotFound(\"touched\")
}

int!{s}.IoErr fail() {
\treturn err({s}.IoErr.NotFound(\"gone\"))
}

void main() {
\t{s}.IoErr e = {s}.IoErr.NotFound(\"x\")
\t{s}.IoErr f = same(e)
\ttouch(mut f)
\tprint(e)
\tprint(f)
\tprint({s}.read_file(\"no-such-file\") ?? \"unread\")
\tswitch fail() {
\tcase ok(n):
\t\tprint(n)
\tcase err(why):
\t\tswitch why {
\t\tcase {s}.IoErr.NotFound(path):
\t\t\tprint(path)
\t\tdefault:
\t\t\tprint(\"other\")
\t\t}
\t}
}
";

#[test]
fn every_naming_compiles_and_runs() {
    let want = "IoErr.NotFound(\"x\")\nIoErr.NotFound(\"touched\")\nunread\ngone\n";
    for n in NAMINGS {
        let got = run(n.name, &source(n.uses, VALID, n.s));
        assert_eq!(got, (want.to_string(), String::new(), 0), "{}", n.name);
    }
}

/// The place of the `nth` (from 0) `needle` in `src`.
fn at(src: &str, needle: &str, nth: usize) -> Pos {
    let (offset, _) = src.match_indices(needle).nth(nth).unwrap();
    let before = &src[..offset];
    let line = before.matches('\n').count() as u32 + 1;
    let col = before.rsplit('\n').next().unwrap().chars().count() as u32 + 1;
    Pos {
        line,
        col,
        offset: offset as u32,
    }
}

fn diag(id: &'static str, pos: Pos, msg: &str, hint: Option<String>) -> Diag {
    let mut d = Diag::new(id, pos, msg);
    d.file = "main.dif".into();
    d.hint = hint;
    d
}

/// A broken program and the one diagnostic it gives, for one naming.
fn broken(n: &Naming, body: &str, needle: &str, id: &'static str, msg: &str, hint: Option<&str>) {
    let src = source(n.uses, body, n.s);
    let needle = needle.replace("{s}", n.s);
    let hint = hint.map(|h| h.replace("{s}", n.s));
    let want = diag(id, at(&src, &needle, 0), &msg.replace("{s}", n.s), hint);
    assert_eq!(check(&src), vec![want], "{}:\n{src}", n.name);
}

#[test]
fn hints_name_the_standard_type_the_way_the_file_does() {
    for n in &NAMINGS {
        broken(
            n,
            "void main() {\n\t{s}.IoEr e = 1\n\tprint(e)\n}\n",
            "{s}.IoEr",
            "R4.unknown_type",
            &format!("unknown type `{}.IoEr`", n.s),
            Some("did you mean {s}.IoErr?"),
        );
        broken(
            n,
            "void f({s}.IoErr e) {\n\tswitch e {\n\tcase {s}.IoErr.NotFound(path):\n\t\tprint(path)\n\t}\n}\n",
            "switch",
            "R10.switch_missing",
            "switch does not handle io.IoErr.NoPermission, io.IoErr.InvalidUtf8, io.IoErr.Other",
            Some("add case {s}.IoErr.NoPermission: …, or default:"),
        );
        broken(
            n,
            "void main() {\n\tstr t = try {s}.read_file(\"a\")\n\tprint(t)\n}\n",
            "try",
            "R12.try_needs_result_fn",
            "`try` hands a failure to the caller, but this function returns nothing",
            Some("change the return type to void!{s}.IoErr, or use ?? or switch"),
        );
        broken(
            n,
            "void main() {\n\tstr s = {s}.lines()\n\tprint(s)\n}\n",
            "{s}.lines",
            "R11.io_lines_outside_for",
            "`{s}.lines()` is used outside the head of a for loop, the only place where it works",
            Some("for str line in try {s}.lines() { … }"),
        );
    }
}

/// `inc(io.n)` with `io` a variable of the user: the hint quotes the user's code.
#[test]
fn a_hint_never_renames_the_code_of_the_user() {
    for n in NAMINGS.iter().filter(|n| n.name == "alias") {
        let src = source(
            n.uses,
            "struct P {\n\tint io\n\tint n\n}\n\nvoid inc(mut int a) {\n\ta += 1\n}\n\nvoid main() {\n\tP io = P{io: 0, n: 1}\n\tinc(io.n)\n\tprint(io.n)\n}\n",
            n.s,
        );
        let got = check(&src);
        let hints: Vec<_> = got
            .iter()
            .map(|d| (d.id, d.hint.clone().unwrap_or_default()))
            .collect();
        assert_eq!(hints, [("R6.mut_missing", "inc(mut io.n)".to_string())]);
    }
}

#[test]
fn a_name_that_is_not_std_io_never_means_it() {
    let [_, alias, os_as_io, own_io] = &NAMINGS;
    for (n, id, msg, hint) in [
        (
            alias,
            "R16.not_imported",
            "`io` is not imported",
            Some("`io` is imported as `sio`"),
        ),
        (
            os_as_io,
            "R4.unknown_type",
            "unknown type `io.IoErr`",
            Some("did you mean sio.IoErr?"),
        ),
        (
            own_io,
            "R4.unknown_type",
            "unknown type `io.IoErr`",
            Some("did you mean sio.IoErr?"),
        ),
    ] {
        for body in [
            "int f(io.IoErr e) {\n\treturn 1\n}\n",
            "int!io.IoErr f() {\n\treturn 1\n}\n",
        ] {
            let needle = if body.starts_with("int!") {
                "int!"
            } else {
                "io.IoErr"
            };
            broken(n, body, needle, id, msg, hint);
        }
    }
}

#[test]
fn a_type_parameter_cannot_take_a_module_name() {
    let hint = "names are not redeclared inside their block; choose another name";
    for (uses, name) in [("use std.io as sio\n", "sio"), ("use io\n", "io")] {
        let src = format!("{uses}\n{name} g[{name}]({name} a) {{\n\treturn a\n}}\n");
        let used = at(&src, name, 0);
        let msg = format!(
            "`{name}` is already declared at main.dif:{}:{}",
            used.line, used.col
        );
        let want = diag(
            "R4.already_declared",
            at(&src, "[", 0),
            &msg,
            Some(hint.into()),
        );
        let got = check(&src);
        let param = Pos {
            col: want.pos.col + 1,
            offset: want.pos.offset + 1,
            ..want.pos
        };
        assert_eq!(
            got.first(),
            Some(&Diag { pos: param, ..want }),
            "{src}: {got:?}"
        );
    }
}

#[test]
fn a_variable_and_a_field_may_be_called_io_beside_an_alias() {
    let src = "use std.io as sio\n\nstruct P {\n\tint io\n}\n\nvoid main() {\n\tP io = P{io: 2}\n\tsio.IoErr e = sio.IoErr.NotFound(\"x\")\n\tprint(io.io)\n\tprint(e)\n}\n";
    let want = "2\nIoErr.NotFound(\"x\")\n".to_string();
    assert_eq!(run("variable", src), (want, String::new(), 0));
}

/// Types written the way of other languages: the hint and the fix keep the name of the file.
#[test]
fn a_foreign_type_form_keeps_the_name_of_the_file() {
    for n in &NAMINGS[..3] {
        for (body, hint) in [
            ("void f({s}.IoErr[] e) {\n}\n", "[]{s}.IoErr"),
            ("void f({s}.IoErr e[]) {\n}\n", "[]{s}.IoErr e"),
            (
                "void f({s}.IoErr* e) {\n\tprint(e)\n}\n",
                "{s}.IoErr e, or mut {s}.IoErr e if the function changes the caller's variable (called with mut)",
            ),
            (
                "struct P {\n\t{s}.IoErr e\n}\n\n{s}.IoErr* make(P p) {\n\treturn p.e\n}\n",
                "return the value: {s}.IoErr make(…)",
            ),
            (
                "void main() {\n\t{s}.IoErr e\n\tprint(e)\n}\n",
                "give it a value: {s}.IoErr e = {s}.IoErr.…",
            ),
        ] {
            let src = source(n.uses, body, n.s);
            let hints: Vec<_> = check(&src).into_iter().filter_map(|d| d.hint).collect();
            assert_eq!(hints.first(), Some(&hint.replace("{s}", n.s)), "{src}");
        }
        let src = source(n.uses, "void f({s}.IoErr[] e) {\n}\n", n.s);
        let fixed = source(n.uses, "void f([]{s}.IoErr e) {\n}\n", n.s);
        assert_eq!(dif::fix_source("main.dif", &src, false).0, fixed);
    }
}

/// A name that only contains a module key is the program's own and stays as written.
#[test]
fn a_hint_replaces_only_whole_names() {
    for uses in ["", "use std.io as sio\n"] {
        for (ty, variant) in [("Foo_", "A"), ("radio", "IoErr")] {
            let src = format!(
                "{uses}\nenum {ty} {{\n\t{variant}\n\tB\n}}\n\nvoid f({ty} v) {{\n\tswitch v {{\n\tcase {ty}.B:\n\t\tprint(1)\n\t}}\n}}\n\nvoid main() {{\n\tf({ty}.B)\n}}\n"
            );
            let want = diag(
                "R10.switch_missing",
                at(&src, "switch", 0),
                &format!("switch does not handle {ty}.{variant}"),
                Some(format!("add case {ty}.{variant}: …, or default:")),
            );
            assert_eq!(check(&src), vec![want], "{src}");
        }
    }
}

#[test]
fn an_arrow_return_type_is_shown_under_the_alias() {
    for n in &NAMINGS {
        broken(
            n,
            "int h({s}.IoErr e) -> {s}.IoErr {\n\treturn e\n}\n\nvoid main() {\n}\n",
            "->",
            "R2.return_first",
            "the return type of `h` comes after the parameters, but belongs in front of the name",
            Some("{s}.IoErr h({s}.IoErr e) {"),
        );
    }
}

#[test]
fn a_try_between_failure_types_names_the_enum_under_the_alias() {
    for n in &NAMINGS {
        broken(
            n,
            "int!str g() {\n\treturn 1\n}\n\nint!{s}.IoErr f() {\n\tint x = try g()\n\treturn x\n}\n\nvoid main() {\n}\n",
            "try",
            "R12.try_error_mismatch",
            "`try` gives str, but the function returns int!io.IoErr",
            Some("translate it with a variant of {s}.IoErr that fits, for example try g() or {s}.IoErr.NotFound"),
        );
    }
}

#[test]
fn the_type_arguments_of_a_struct_literal_are_shown_under_the_alias() {
    for n in &NAMINGS {
        broken(
            n,
            "struct Box[T] {\n\tT v\n}\n\nvoid main() {\n\tprint(Box{v: {s}.IoErr.NotFound(\"a\")})\n}\n",
            "Box{",
            "R27.struct_needs_type",
            "nothing here says which `Box[…]` this is",
            Some("store it in a variable first: Box[{s}.IoErr] p = Box{v: {s}.IoErr.NotFound(\"a\")}"),
        );
    }
}
