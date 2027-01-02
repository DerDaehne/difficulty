//! `dif fix` (spec §0.3a): `dif::fix_source` and the command, with its exit codes.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

mod dif_command;
mod sources;
use sources::error_sources;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

const BEFORE: &str = "void main() {\n\tvar x = 5;\n\tprint(x)\n}\n";
const AFTER: &str = "void main() {\n\tint x = 5\n\tprint(x)\n}\n";

/// What `dif fix` prints for `BEFORE`.
fn fixed_before(file: &str) -> String {
    format!("{file}:2\n  - \tvar x = 5;\n  + \tint x = 5\nfixed 2 in {file}\n")
}

/// Only a hint remains in this program (`H1.param_copy`): it has no fix.
const HINT: &str = "[]int bump([]int xs) {\n\txs[0] = xs[0] + 1\n\treturn xs\n}\n\nvoid main() {\n\t[]int xs = [1]\n\txs = bump(xs)\n\tprint(xs[0])\n}\n";

/// `bump(x)` needs `mut`, but the error is only found once the options have their names.
const CHAIN: &str = "int bump(mut int n) {\n\tn += 1\n\treturn n\n}\n\nint f(int a, int b = 2, int d = 3) {\n\treturn a + b + d\n}\n\nvoid main() {\n\tint x = 0\n\tprint(f(1, 5, bump(x)))\n\tprint(x)\n}\n";

fn ids(diags: &[dif::diag::Diag]) -> Vec<&'static str> {
    diags.iter().map(|d| d.id).collect()
}

#[test]
fn fixes_the_example_in_two_fixes() {
    let (out, diags, n) = dif::fix_source("main.dif", BEFORE, false);
    assert_eq!((out.as_str(), n), (AFTER, 2));
    assert!(diags.is_empty());
}

#[test]
fn rounds_until_stable() {
    // round 1: the names of the options; round 2: the `mut` that round 1 had hidden
    let (out, diags, n) = dif::fix_source("main.dif", CHAIN, false);
    assert_eq!(n, 2);
    assert!(out.contains("print(f(1, b: 5, d: bump(mut x)))"), "{out}");
    assert!(diags.is_empty(), "{diags:?}");
    // a fixed file is a fixed point
    assert_eq!(dif::fix_source("main.dif", &out, false), (out, vec![], 0));
}

#[test]
fn a_fix_in_the_head_of_a_loop_over_a_result_keeps_the_loop() {
    let with = |or: &str| {
        format!("enum E {{ Bad }}\nenum F {{ Far(E cause) }}\n\n[]str|E names() {{ return [\"a\"] }}\n\nvoid|F main() {{\n\tfor str s in try names() or {or} {{ print(s) }}\n}}\n")
    };
    let (out, diags, n) = dif::fix_source("main.dif", &with("err(E e): F.Far(e)"), false);
    assert_eq!((out, n), (with("F.Far"), 1));
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn a_diagnostic_without_fix_stays() {
    let src = "void main() {\n\tprint(y)\n}\n";
    let (out, diags, n) = dif::fix_source("main.dif", src, false);
    assert_eq!((out.as_str(), n), (src, 0));
    assert_eq!(ids(&diags), ["R4.unknown_name"]);
    // fixable and not fixable: the fixable part is done, the rest reported
    let (out, diags, n) = dif::fix_source("main.dif", "void main() {\n\tprint(y);\n}\n", false);
    assert_eq!((out.as_str(), n), ("void main() {\n\tprint(y)\n}\n", 1));
    assert_eq!(ids(&diags), ["R4.unknown_name"]);
}

#[test]
fn assert_with_a_message_argument_gets_no_fix() {
    let src = "void main() {\n\tint n = 3\n\tassert n == 3, \"three\"\n}\n";
    let (out, diags, n) = dif::fix_source("main.dif", src, false);
    assert_eq!((out.as_str(), n), (src, 0));
    assert_eq!(ids(&diags), ["S1.assert_parens"]);
}

#[test]
fn notes_only_with_hints() {
    assert_eq!(
        dif::fix_source("main.dif", HINT, false),
        (HINT.to_string(), vec![], 0)
    );
    let (out, diags, n) = dif::fix_source("main.dif", HINT, true);
    assert_eq!((out.as_str(), n), (HINT, 0));
    assert_eq!(ids(&diags), ["H1.param_copy"]);
    // errors first: the notes come when the file has none
    let src = HINT.replace("print(xs[0])", "print(xs[0]);");
    let (out, diags, n) = dif::fix_source("main.dif", &src, true);
    assert_eq!((out.as_str(), n), (HINT, 1));
    assert_eq!(ids(&diags), ["H1.param_copy"]);
}

/// The removed `or err(E e): F.V(e)` (R12) becomes the golden test's `or F.V`, whose output
/// tests/ok holds; any other expression after `err(E e):` keeps its message and gets no fix.
#[test]
fn or_err_bind_becomes_the_short_form() {
    let short =
        std::fs::read_to_string(Path::new(ROOT).join("tests/ok/30_try_or_variant.dif")).unwrap();
    let long = short.replace(
        "or BadAmount\n",
        "or err(ParseErr e): OrderErr.BadAmount(e)\n",
    );
    assert_ne!(long, short);
    let (out, diags, n) = dif::fix_source("main.dif", &long, false);
    // the fix keeps the constructor as it is written
    let want = short.replace("or BadAmount\n", "or OrderErr.BadAmount\n");
    assert_eq!((out, n), (want, 1));
    assert!(diags.is_empty(), "{diags:?}");
    let other = short.replace(
        "or BadAmount\n",
        "or err(ParseErr e): OrderErr.Wrapped(ParseErr.Empty)\n",
    );
    let (out, diags, n) = dif::fix_source("main.dif", &other, false);
    assert_eq!((out, n), (other, 0));
    assert_eq!(ids(&diags), ["R12.or_err_bind"]);
    // a method or a function that takes the cause looks like `F.V(e)` but is no constructor
    let calls = "\nstruct W {\n\tint n\n}\n\nOrderErr W.make(ParseErr p) {\n\treturn OrderErr.BadAmount(p)\n}\n\nOrderErr wrap(ParseErr p) {\n\treturn OrderErr.BadAmount(p)\n}\n";
    for alt in ["W{n: 0}.make(e)", "wrap(e)"] {
        let src = short.replace("or BadAmount\n", &format!("or err(ParseErr e): {alt}\n")) + calls;
        let (out, diags, n) = dif::fix_source("main.dif", &src, false);
        assert_eq!((out, n), (src, 0), "{alt}");
        assert_eq!(ids(&diags), ["R12.or_err_bind"], "{alt}");
    }
}

#[test]
fn same_result_for_every_error_example() {
    // `fix_source` never makes a file worse: what it returns is a fixed point
    for (name, src) in error_sources() {
        let (out, diags, _) = dif::fix_source("main.dif", &src, false);
        let (again, _, n) = dif::fix_source("main.dif", &out, false);
        assert_eq!((n, again), (0, out.clone()), "{name}");
        assert_eq!(dif::check_source(&out), diags, "{name}");
    }
}

/// Every id the table of spec §0.5 marks with a fix: some source has it, `dif fix` applies the
/// fix, and checking again no longer reports the id.
#[test]
fn every_id_with_a_fix_is_fixed() {
    let spec = std::fs::read_to_string(Path::new(ROOT).join("docs/spec.md")).unwrap();
    let want: BTreeSet<String> = spec
        .lines()
        .filter_map(|l| l.strip_prefix("| `"))
        .filter(|l| l.contains("` | ja |"))
        .map(|l| l.split('`').next().unwrap().to_string())
        .collect();
    assert!(want.len() >= 20, "{want:?}");
    let mut done = BTreeSet::new();
    for (name, src) in error_sources() {
        let ds = dif::check_source(&src);
        let (out, left, n) = dif::fix_source("main.dif", &src, false);
        assert!(n > 0 || ds.iter().all(|d| d.fix.is_none()), "{name}");
        for d in ds.iter().filter(|d| d.fix.is_some()) {
            if !left.iter().any(|l| l.id == d.id) {
                done.insert(d.id.to_string());
            }
            assert_ne!(out, src, "{name}: {} has a fix", d.id);
        }
    }
    // another file may use a public second name, so only a run over a folder takes it away
    let public = "pub typedef int Id\n\nvoid main() {\n\tId a = 1\n\tprint(a)\n}\n";
    let without = "void main() {\n\tint a = 1\n\tprint(a)\n}\n";
    let start = dif::Start::single("main.dif", public.as_bytes());
    let fixed = dif::fix_file_of(&start, &dif::Memory::default(), false, true);
    assert_eq!(fixed, (without.to_string(), vec![], 2));
    done.extend(["R2.second_name_pub", "R2.second_name_use"].map(String::from));
    // notes with a fix (`H…`) come from the programs of tests/ok, checked with hints
    // no program there still writes the return type of a function literal
    let literal = "void main() {\n\tbool(int) f = bool(int x) { return x > 1 }\n\tprint(f(2))\n}\n";
    let mut hinted = vec![(PathBuf::from("literal"), literal.to_string())];
    for f in std::fs::read_dir(Path::new(ROOT).join("tests/ok")).unwrap() {
        let f = f.unwrap().path();
        if f.extension().is_some_and(|e| e == "dif") {
            let src = std::fs::read_to_string(&f).unwrap();
            hinted.push((f, src));
        }
    }
    for (f, src) in hinted {
        let ds = dif::check_hints("main.dif", src.as_bytes());
        let (out, left, _) = dif::fix_source("main.dif", &src, true);
        for d in ds.iter().filter(|d| d.fix.is_some()) {
            assert!(
                !left.iter().any(|l| l.id == d.id),
                "{}: {}",
                f.display(),
                d.id
            );
            assert!(dif::check_source(&out).is_empty(), "{}", f.display());
            done.insert(d.id.to_string());
        }
    }
    let missing: Vec<_> = want.difference(&done).collect();
    assert!(missing.is_empty(), "no fixed example for {missing:?}");
    let extra: Vec<_> = done.difference(&want).collect();
    assert!(
        extra.is_empty(),
        "the spec table lacks the fix of {extra:?}"
    );
}

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("dif-fix-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    fn file(&self, path: &str, bytes: &[u8]) {
        let p = self.0.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    fn read(&self, path: &str) -> Vec<u8> {
        std::fs::read(self.0.join(path)).unwrap()
    }

    /// Runs `dif <args>` in the directory: (stdout, stderr, exit code).
    fn dif(&self, args: &[&str]) -> (String, String, i32) {
        let r = dif_command::dif()
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        (
            text(&r.stdout),
            text(&r.stderr),
            r.status.code().unwrap_or(-1),
        )
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn command_fixes_a_file() {
    let d = Dir::new("file");
    d.file("main.dif", BEFORE.as_bytes());
    assert_eq!(
        d.dif(&["fix", "main.dif"]),
        (fixed_before("main.dif"), String::new(), 0)
    );
    assert_eq!(d.read("main.dif"), AFTER.as_bytes());
    // nothing to do: no output, file untouched, no temp file left
    assert_eq!(
        d.dif(&["fix", "main.dif"]),
        (String::new(), String::new(), 0)
    );
    assert_eq!(std::fs::read_dir(&d.0).unwrap().count(), 1);
}

#[test]
fn command_leaves_a_file_without_fix_alone() {
    let d = Dir::new("nofix");
    let src = "void main() {\n\tprint(y)\n}\n";
    d.file("main.dif", src.as_bytes());
    let (out, err, code) = d.dif(&["fix", "main.dif"]);
    assert_eq!((out.as_str(), code), ("", 1));
    assert!(
        err.starts_with("main.dif:2:8: error[R4]: unknown name `y`"),
        "{err}"
    );
    assert_eq!(d.read("main.dif"), src.as_bytes());
    // fixed part written, rest reported
    d.file("main.dif", b"void main() {\n\tprint(y);\n}\n");
    let (out, err, code) = d.dif(&["fix", "main.dif"]);
    let want = "main.dif:2\n  - \tprint(y);\n  + \tprint(y)\nfixed 1 in main.dif\n";
    assert_eq!((out.as_str(), code), (want, 1));
    assert!(err.contains("error[R4]"), "{err}");
    assert_eq!(d.read("main.dif"), src.as_bytes());
}

#[test]
fn command_shows_joined_lines_as_one_block_numbered_in_the_new_file() {
    let d = Dir::new("shown-join");
    let old = "void main()\n{\n\tvar x = 5;\n\tif x > 1 {\n\t\tprint(x);\n\t}\n\telse {\n\t\tprint(0)\n\t}\n}\n";
    d.file("brace.dif", old.as_bytes());
    let shown = "brace.dif:1
  - void main()
  - {
  - \tvar x = 5;
  + void main() {
  + \tint x = 5
brace.dif:4
  - \t\tprint(x);
  - \t}
  - \telse {
  + \t\tprint(x)
  + \t} else {
fixed 5 in brace.dif
";
    assert_eq!(
        d.dif(&["fix", "brace.dif"]),
        (shown.into(), String::new(), 0)
    );
}

#[test]
fn command_shows_only_the_first_and_the_last_state_of_several_rounds() {
    let d = Dir::new("shown-rounds");
    d.file("main.dif", CHAIN.as_bytes());
    let shown = "main.dif:12
  - \tprint(f(1, 5, bump(x)))
  + \tprint(f(1, b: 5, d: bump(mut x)))
fixed 2 in main.dif
";
    assert_eq!(
        d.dif(&["fix", "main.dif"]),
        (shown.into(), String::new(), 0)
    );
}

#[test]
fn command_hints_flag() {
    let d = Dir::new("hints");
    d.file("main.dif", HINT.as_bytes());
    assert_eq!(
        d.dif(&["fix", "main.dif"]),
        (String::new(), String::new(), 0)
    );
    // a note does not fail, as in `dif check`
    let (out, err, code) = d.dif(&["fix", "--hints", "main.dif"]);
    assert_eq!((out.as_str(), code), ("", 0));
    assert!(err.starts_with("main.dif:1:"), "{err}");
    assert!(err.contains("note[H1]"), "{err}");
    assert_eq!(d.read("main.dif"), HINT.as_bytes());
}

#[test]
fn command_directory_is_recursive_and_sorted() {
    let d = Dir::new("dir");
    // created in an order that is neither sorted nor reversed
    let mut names = [
        "sub2/b.dif",
        "m.dif",
        "sub/z.dif",
        "a.dif",
        "sub/a.dif",
        "sub2/a.dif",
        "z.dif",
        "sub/deep/c.dif",
        "b.dif",
        "sub/b.dif",
        "sub2/z.dif",
        "sub/deep/a.dif",
    ];
    for n in names {
        d.file(n, BEFORE.as_bytes());
    }
    d.file("sub/ok.dif", AFTER.as_bytes());
    d.file("sub/notes.txt", b"var x = 1;");
    names.sort();
    let want: String = names.iter().map(|n| fixed_before(n)).collect();
    assert_eq!(d.dif(&["fix", "."]), (want, String::new(), 0));
    assert_eq!(d.read("sub/a.dif"), AFTER.as_bytes());
    assert_eq!(d.read("sub/notes.txt"), b"var x = 1;");
    // a directory with one broken file: fixed files are written, exit 1
    d.file("sub/bad.dif", b"void main() {\n\tprint(y)\n}\n");
    d.file("c.dif", BEFORE.as_bytes());
    let (out, err, code) = d.dif(&["fix", "."]);
    assert_eq!((out, code), (fixed_before("c.dif"), 1));
    assert!(err.starts_with("sub/bad.dif:2:8: error[R4]"), "{err}");
}

#[test]
fn command_exit_2() {
    let d = Dir::new("usage");
    let (out, err, code) = d.dif(&["fix"]);
    assert_eq!((out.as_str(), code), ("", 2));
    assert!(err.contains("usage: dif check"), "{err}");
    assert_eq!(d.dif(&["fix", "a.dif", "b.dif"]).2, 2);
    assert_eq!(d.dif(&["fix", "--json", "a.dif"]).2, 2);
    let (out, err, code) = d.dif(&["fix", "missing.dif"]);
    assert_eq!((out.as_str(), code), ("", 2));
    assert!(err.starts_with("dif: cannot read missing.dif"), "{err}");
}

const INVISIBLE: [&str; 3] = ["\u{200B}", "\u{FEFF}", "\u{200B}\u{2060}"];

#[test]
fn test_an_invisible_character_that_holds_two_signs_apart_becomes_a_space() {
    let pairs = [
        "//", "/*", "*/", "==", "!=", "<<", "<=", ">=", "--", "+=", "+%", "&&", "??",
    ];
    for pair in pairs {
        let (a, b) = pair.split_at(1);
        for gap in INVISIBLE {
            let src = format!("void main() {{\n\tint a = 1 {a}{gap}{b} 1\n\tprint(a)\n}}\n");
            let found = &dif::lexer::lex(&src).1[0];
            assert_eq!(
                (
                    found.id,
                    found.pos.line,
                    found.pos.col,
                    found.hint.as_deref()
                ),
                (
                    "L1.invisible",
                    2,
                    13,
                    Some("replace it with a normal space")
                ),
                "{src}"
            );
            let want = src.replace(gap, &" ".repeat(gap.chars().count()));
            let (out, ..) = dif::fix_source("main.dif", &src, false);
            assert_eq!(out, want);
            assert_eq!(dif::fix_source("main.dif", &out, false).0, out);
        }
    }
    // the lexer of an interpolation starts in the middle of the file
    let src = "void main() {\n\tprint(\"{1 /\u{200B}/ 1}\")\n}\n";
    let (out, ..) = dif::fix_source("main.dif", src, false);
    assert_eq!(out, src.replace('\u{200B}', " "));
}

#[test]
fn test_an_invisible_character_elsewhere_is_removed_in_one_run() {
    let program = "void main() {\n\tint count = 1000\n\twhile count > 0 { count -= 1 }\n\tprint(\"a//b\") // c\n}\n";
    let places = [
        ("void", 0),
        ("count", 2),
        ("1000", 1),
        ("while", 3),
        ("print(", 6),
        ("> 0", 1),
    ];
    for (word, at) in places {
        for gap in INVISIBLE {
            let at = program.find(word).unwrap() + at;
            let src = format!("{}{gap}{}", &program[..at], &program[at..]);
            let found = &dif::lexer::lex(&src).1[0];
            assert_eq!(found.id, "L1.invisible", "{src}");
            let (out, diags, _) = dif::fix_source("main.dif", &src, false);
            assert_eq!((out.as_str(), diags), (program, vec![]), "{src}");
        }
    }
    // in a string and in a comment it is text
    let kept = program
        .replace("a//b", "a/\u{200B}/b")
        .replace("// c", "// /\u{200B}/ c /\u{FEFF}*");
    let (out, _, n) = dif::fix_source("main.dif", &kept, false);
    assert_eq!((out, n), (kept, 0));
}

#[test]
fn command_removes_a_byte_order_mark() {
    let d = Dir::new("bom");
    // at the start of the file, together with two errors behind it
    d.file("main.dif", format!("\u{FEFF}{BEFORE}").as_bytes());
    let (out, err, code) = d.dif(&["fix", "main.dif"]);
    assert_eq!((err.as_str(), code), ("", 0));
    assert!(out.ends_with("fixed 3 in main.dif\n"), "{out}");
    assert_eq!(d.read("main.dif"), AFTER.as_bytes());
    assert_eq!(
        d.dif(&["run", "main.dif"]),
        ("5\n".into(), String::new(), 0)
    );
    // between two tokens; the one in a string and the one in a comment stay
    let src = "void main() {\n\tprint(\u{FEFF}\"a\u{FEFF}b\") // \u{FEFF}\n}\n";
    d.file("main.dif", src.as_bytes());
    let (out, err, code) = d.dif(&["fix", "main.dif"]);
    assert_eq!((err.as_str(), code), ("", 0));
    assert!(out.ends_with("fixed 1 in main.dif\n"), "{out}");
    let fixed = "void main() {\n\tprint(\"a\u{FEFF}b\") // \u{FEFF}\n}\n";
    assert_eq!(d.read("main.dif"), fixed.as_bytes());
    assert_eq!(d.dif(&["run", "main.dif"]).2, 0);
}

#[test]
fn command_removes_the_byte_order_mark_of_a_module() {
    let d = Dir::new("bom-module");
    d.file("main.dif", b"use m\n\nvoid main() {\n\tprint(m.one())\n}\n");
    d.file(
        "m.dif",
        "\u{FEFF}pub int one() {\n\treturn 1\n}\n".as_bytes(),
    );
    let (out, err, code) = d.dif(&["fix", "."]);
    assert_eq!((err.as_str(), code), ("", 0));
    assert!(out.ends_with("fixed 1 in m.dif\n"), "{out}");
    assert_eq!(d.read("m.dif"), b"pub int one() {\n\treturn 1\n}\n");
    assert_eq!(
        d.dif(&["run", "main.dif"]),
        ("1\n".into(), String::new(), 0)
    );
}

#[test]
fn command_invalid_utf8_stays() {
    let d = Dir::new("utf8");
    let bytes = b"void main() {\n\tprint(\"\xff\");\n}\n";
    d.file("main.dif", bytes);
    let (out, err, code) = d.dif(&["fix", "main.dif"]);
    assert_eq!((out.as_str(), code), ("", 1));
    assert!(err.contains("error[L1]"), "{err}");
    assert_eq!(d.read("main.dif"), bytes);
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn mode(d: &Dir, path: &str) -> u32 {
        let meta = std::fs::metadata(d.0.join(path)).unwrap();
        meta.permissions().mode() & 0o7777
    }

    fn chmod(d: &Dir, path: &str, bits: u32) {
        let perms = PermissionsExt::from_mode(bits);
        std::fs::set_permissions(d.0.join(path), perms).unwrap();
    }

    #[test]
    fn command_read_only_file_is_not_written() {
        let d = Dir::new("readonly");
        d.file("ro.dif", BEFORE.as_bytes());
        chmod(&d, "ro.dif", 0o444);
        let (out, err, code) = d.dif(&["fix", "ro.dif"]);
        assert_eq!((out.as_str(), code), ("", 2));
        assert_eq!(err, "dif: cannot write ro.dif: file is read-only\n");
        assert_eq!(d.read("ro.dif"), BEFORE.as_bytes());
        assert_eq!(mode(&d, "ro.dif"), 0o444);
        // no temp file is left
        assert_eq!(std::fs::read_dir(&d.0).unwrap().count(), 1);
        // a file the owner may not write although another write bit is set
        d.file("g.dif", BEFORE.as_bytes());
        chmod(&d, "g.dif", 0o464);
        let (out, err, code) = d.dif(&["fix", "g.dif"]);
        assert_eq!((out.as_str(), code), ("", 2));
        assert_eq!(err, "dif: cannot write g.dif: file is read-only\n");
        assert_eq!(d.read("g.dif"), BEFORE.as_bytes());
        assert_eq!(mode(&d, "g.dif"), 0o464);
        assert_eq!(std::fs::read_dir(&d.0).unwrap().count(), 2);
        // in a folder run the other files are still fixed
        d.file("ok.dif", BEFORE.as_bytes());
        let (out, _, code) = d.dif(&["fix", "."]);
        assert_eq!((out, code), (fixed_before("ok.dif"), 2));
    }

    #[test]
    fn command_symlink_is_followed() {
        let d = Dir::new("symlink");
        d.file("real/t.dif", BEFORE.as_bytes());
        symlink("real/t.dif", d.0.join("link.dif")).unwrap();
        assert_eq!(
            d.dif(&["fix", "link.dif"]),
            (fixed_before("link.dif"), String::new(), 0)
        );
        // the link stays a link; the file it points to has the fixes
        let link = std::fs::symlink_metadata(d.0.join("link.dif")).unwrap();
        assert!(link.file_type().is_symlink());
        assert_eq!(d.read("real/t.dif"), AFTER.as_bytes());
        assert_eq!(d.read("link.dif"), AFTER.as_bytes());
        // no temp file next to the target
        assert_eq!(std::fs::read_dir(d.0.join("real")).unwrap().count(), 1);
        // a link to a read-only file: nothing is written
        d.file("real/ro.dif", BEFORE.as_bytes());
        chmod(&d, "real/ro.dif", 0o444);
        symlink("real/ro.dif", d.0.join("ro-link.dif")).unwrap();
        assert_eq!(d.dif(&["fix", "ro-link.dif"]).2, 2);
        assert_eq!(d.read("real/ro.dif"), BEFORE.as_bytes());
        // a link to nowhere cannot be read
        symlink("nowhere.dif", d.0.join("dead.dif")).unwrap();
        assert_eq!(d.dif(&["fix", "dead.dif"]).2, 2);
    }

    #[test]
    fn command_never_touches_an_existing_temp_name() {
        let d = Dir::new("tmpname");
        d.file("main.dif", BEFORE.as_bytes());
        let others = [
            "main.dif.fix-tmp",
            "main.dif.fix-tmp.1",
            "main.dif.fix-tmp.2",
        ];
        for o in others {
            d.file(o, format!("keep {o}").as_bytes());
        }
        assert_eq!(d.dif(&["fix", "main.dif"]).2, 0);
        assert_eq!(d.read("main.dif"), AFTER.as_bytes());
        for o in others {
            assert_eq!(d.read(o), format!("keep {o}").as_bytes(), "{o}");
        }
        assert_eq!(std::fs::read_dir(&d.0).unwrap().count(), 4);
    }

    #[test]
    fn command_keeps_the_mode_of_the_file() {
        let d = Dir::new("mode");
        for bits in [0o600, 0o755, 0o640] {
            d.file("main.dif", BEFORE.as_bytes());
            chmod(&d, "main.dif", bits);
            assert_eq!(d.dif(&["fix", "main.dif"]).2, 0);
            assert_eq!(d.read("main.dif"), AFTER.as_bytes());
            assert_eq!(mode(&d, "main.dif"), bits);
        }
    }
}

#[test]
fn command_rewrites_the_old_test_head_and_a_second_run_changes_nothing() {
    let d = Dir::new("panics-head");
    let old = "test \"overflow\" panics \"integer overflow\" {\n\tint big = 9223372036854775807\n\tprint(big + 1)\n}\n";
    let new = "test \"overflow\" {\n\tassert_panic(\"integer overflow\", () {\n\t\tint big = 9223372036854775807\n\t\tprint(big + 1)\n\t})\n}\n";
    d.file("main.dif", old.as_bytes());
    let shown = "main.dif:1
  - test \"overflow\" panics \"integer overflow\" {
  - \tint big = 9223372036854775807
  - \tprint(big + 1)
  + test \"overflow\" {
  + \tassert_panic(\"integer overflow\", () {
  + \t\tint big = 9223372036854775807
  + \t\tprint(big + 1)
  + \t})
fixed 1 in main.dif
";
    assert_eq!(
        d.dif(&["fix", "main.dif"]),
        (shown.into(), String::new(), 0)
    );
    assert_eq!(d.read("main.dif"), new.as_bytes());
    assert_eq!(
        d.dif(&["fix", "main.dif"]),
        (String::new(), String::new(), 0)
    );
    assert_eq!(d.read("main.dif"), new.as_bytes());
    // the rewritten test passes
    assert_eq!(d.dif(&["test", "main.dif"]).2, 0);
}

#[test]
fn command_rewrites_expect_panic_with_a_block_and_a_second_run_changes_nothing() {
    let d = Dir::new("assert-panic-block");
    let old = "test \"overflow\" {\n\texpect_panic(\"integer overflow\") {\n\t\tint big = 9223372036854775807\n\t\tprint(big + 1)\n\t}\n}\n";
    let new = "test \"overflow\" {\n\tassert_panic(\"integer overflow\", () {\n\t\tint big = 9223372036854775807\n\t\tprint(big + 1)\n\t})\n}\n";
    // the call lacks just the function: nothing else is said about it
    assert_eq!(
        ids(&dif::check_source(old)),
        ["R18.renamed_check", "R26.block_argument"]
    );
    d.file("main.dif", old.as_bytes());
    let shown = "main.dif:2
  - \texpect_panic(\"integer overflow\") {
  + \tassert_panic(\"integer overflow\", () {
main.dif:5
  - \t}
  + \t})
fixed 2 in main.dif
";
    assert_eq!(
        d.dif(&["fix", "main.dif"]),
        (shown.into(), String::new(), 0)
    );
    assert_eq!(d.read("main.dif"), new.as_bytes());
    assert_eq!(
        d.dif(&["fix", "main.dif"]),
        (String::new(), String::new(), 0)
    );
    assert_eq!(d.read("main.dif"), new.as_bytes());
    assert_eq!(d.dif(&["test", "main.dif"]).2, 0);
}

const OLD_CHECKS: &str = "\
int half(int n): n / 2

test \"checks\" {
	expect(half(4) == 2) // first
	expect( // why
		half(6) == 3 // three
			&& half(8) == 4
	)
	expect (half(5) == 2)
	defer expect(true)
	expect_panic(
		\"division\", // the word
		(): print(1 / half(0))
	)
	// expect(half(1) == 0)
	print(\"expect(1)\")
}
";

#[test]
fn old_names_of_the_checks_change_and_nothing_around_them() {
    let new = "\
int half(int n): n / 2

test \"checks\" {
	assert(half(4) == 2) // first
	assert( // why
		half(6) == 3 // three
			&& half(8) == 4
	)
	assert (half(5) == 2)
	defer assert(true)
	assert_panic(
		\"division\", // the word
		(): print(1 / half(0))
	)
	// expect(half(1) == 0)
	print(\"expect(1)\")
}
";
    assert_eq!(
        ids(&dif::check_source(OLD_CHECKS)),
        ["R18.renamed_check"; 5]
    );
    let (out, diags, n) = dif::fix_source("main.dif", OLD_CHECKS, false);
    assert_eq!((out.as_str(), n), (new, 5));
    assert_eq!(diags, []);
}

#[test]
fn a_program_may_declare_the_old_names_of_the_checks() {
    let src = "bool expect(int n): n > 0\n\nvoid expect_panic[T](T x): print(x)\n\nvoid main() {\n\tprint(expect(1))\n\texpect_panic(2)\n}\n";
    assert_eq!(dif::check_source(src), []);
}

#[test]
fn one_run_changes_every_old_form_of_a_test() {
    let d = Dir::new("old-checks");
    let old = "\
typedef int(int) Step

int twice(int n, int by = 2) {
	return n * by
}

int!str half(int n) { // int!str
	if n % 2 == 1: return err \"odd\"
	return n / 2
}

void positive(int n): assert(n > 0)

test \"old\" {
	var x = 5
	const int top = 10 // top
	[]Step steps = [int(int y) { return y + 1 }]
	expect(steps[0](1) == 2)
	[]int ys = [1, 2].map(int(int y) { return y * x })
	expect(ys == [5, top]) // both
	expect(twice(2, 3) == 6)
	[](int!str) halves = [half(4), err \"odd\"]
	expect(halves == [2, half(1)]) // int!str
	?int found = some(x)
	expect(found == some 5) // found
	expect_panic(\"assertion failed\") {
		positive(0) // zero
	}
}

test \"head\" panics \"division\" {
	expect(twice(1) == 2)
	print(1 / twice(0))
}
";
    let new = "\
int twice(int n, int by = 2) {
	return n * by
}

int|str half(int n) { // int!str
	if n % 2 == 1: return err \"odd\"
	return n / 2
}

void positive(int n): assert(n > 0)

test \"old\" {
	int x = 5
	int top = 10 // top
	[](int(int)) steps = [int y { return y + 1 }]
	assert(steps[0](1) == 2)
	[]int ys = [1, 2].map(int y { return y * x })
	assert(ys == [5, top]) // both
	assert(twice(2, by: 3) == 6)
	[](int|str) halves = [half(4), err \"odd\"]
	assert(halves == [2, half(1)]) // int!str
	?int found = x
	assert(found == 5) // found
	assert_panic(\"assertion failed\", () {
		positive(0) // zero
	})
}

test \"head\" {
	assert_panic(\"division\", () {
		assert(twice(1) == 2)
		print(1 / twice(0))
	})
}
";
    d.file("main.dif", old.as_bytes());
    let (_, err, code) = d.dif(&["fix", "main.dif"]);
    assert_eq!((err.as_str(), code), ("", 0));
    assert_eq!(String::from_utf8_lossy(&d.read("main.dif")), new);
    let (out, _, code) = d.dif(&["test", "main.dif"]);
    assert_eq!(
        (out.as_str(), code),
        ("test result: 2 passed, 0 failed\n", 0)
    );
}

#[test]
fn a_run_over_a_folder_changes_the_error_sign_in_every_file() {
    let d = Dir::new("error-sign");
    let lib = "pub int!str half(int n) { // int!str\n\tif n == 1: return err \"odd!\"\n\treturn n / 2\n}\n";
    let main = "use lib\n\nvoid main() {\n\tint!str r = lib.half(1)\n\tprint(r)\n}\n";
    d.file("lib.dif", lib.as_bytes());
    d.file("main.dif", main.as_bytes());
    let (_, err, code) = d.dif(&["fix", "."]);
    assert_eq!((err.as_str(), code), ("", 0));
    for (name, old) in [("lib.dif", lib), ("main.dif", main)] {
        let new = old.replacen("int!str", "int|str", 1);
        assert_eq!(String::from_utf8_lossy(&d.read(name)), new);
    }
}

#[test]
fn a_run_over_a_folder_renames_the_error_type_of_io_in_every_file() {
    let d = Dir::new("io-err");
    let lib = "use std.io as files\n\npub enum IoErr {\n\tMine\n}\n\npub str|files.IoErr text(): try files.read_file(\"x\")\n";
    let main = "use lib\nuse std.io\n\nvoid|io.IoErr main() {\n\tprint(try lib.text())\n\tprint(lib.IoErr.Mine)\n}\n";
    d.file("lib.dif", lib.as_bytes());
    d.file("main.dif", main.as_bytes());
    let (_, err, code) = d.dif(&["fix", "."]);
    assert_eq!((err.as_str(), code), ("", 0));
    for (name, old) in [("lib.dif", lib), ("main.dif", main)] {
        let new = old
            .replace("files.IoErr", "files.Err")
            .replace("|io.IoErr", "|io.Err");
        assert_eq!(String::from_utf8_lossy(&d.read(name)), new);
    }
}

/// `dif fix` turns the wrapping operators into methods, the result runs like the old program
/// (the new form of the example is `tests/ok/06_wrap.dif`).
#[test]
fn wrapping_operators_become_methods() {
    let old = "void main() {\n\tint big = 9223372036854775807\n\tprint(big +% 1)\n\tprint(big *% 2)\n\tprint(0 -% 1)\n}\n";
    let (out, diags, n) = dif::fix_source("main.dif", old, false);
    assert_eq!(out, include_str!("ok/06_wrap.dif"));
    assert_eq!((n, diags.len()), (3, 0));

    // nested operations: one message per statement and round, innermost first
    let cases = [
        ("a +% b *% c", "a.wrap_add(b.wrap_mul(c))", 2),
        ("a +% b +% c", "a.wrap_add(b).wrap_add(c)", 2),
        ("a * 2 -% b", "(a * 2).wrap_sub(b)", 1),
        ("250 *% a", "(250).wrap_mul(a)", 1),
        ("(a +% 1) *% 2", "(a.wrap_add(1)).wrap_mul(2)", 2),
        ("a +% (b -% c)", "a.wrap_add((b.wrap_sub(c)))", 2),
    ];
    for (expr, want, rounds) in cases {
        let wrap = |e: &str| {
            format!("void main() {{\n\tu8 a = 1\n\tu8 b = 2\n\tu8 c = 3\n\tprint({e})\n}}\n")
        };
        let (out, diags, n) = dif::fix_source("main.dif", &wrap(expr), false);
        assert_eq!((out, n, diags.len()), (wrap(want), rounds, 0), "{expr}");
    }
}

/// The removed `[N]T` (R5): `dif fix` makes it a list `[]T` where the values count the length.
#[test]
fn arrays_become_lists() {
    let old = "const [1]str NAMES = [\"a\"]\n\nvoid main() {\n\t[2][]int grid = [[1, 2], [4]]\n\t[3]int row = [\n\t\t0,\n\t\t7,\n\t\t0,\n\t]\n\tprint(\"{NAMES} {grid} {row}\")\n}\n";
    let new = old
        .replace("[1]str", "[]str")
        .replace("[2][]", "[][]")
        .replace("[3]", "[]");
    let (out, diags, n) = dif::fix_source("main.dif", old, false);
    assert_eq!((out.as_str(), diags, n), (new.as_str(), vec![], 3));
}

#[test]
fn an_array_of_another_length_keeps_its_line_next_to_other_fixes() {
    let old = "void main() {\n\t[10]int a = [1, 2]\n\tint b = 1;\n\tprint(\"{a}{b}\")\n}\n";
    let d = Dir::new("array");
    d.file("a.dif", old.as_bytes());
    let message =
        "a.dif:2:2: error[R5]: `[10]int` is an array of fixed size, which does not exist\n  hint: use a list: []int\n";
    let (json, _, code) = d.dif(&["check", "--json", "a.dif"]);
    assert_eq!(code, 1);
    assert!(json.contains("R5"), "{json}");
    let array = json.lines().find(|l| l.contains("R5")).unwrap();
    assert!(!array.contains("\"fix\""), "{json}");
    for (command, exit) in [("check", 1), ("run", 1), ("build", 1), ("test", 2)] {
        let (out, err, code) = d.dif(&[command, "a.dif"]);
        assert_eq!(code, exit, "{command}: {err}");
        assert!(
            format!("{out}{err}").contains(message),
            "{command}: {out}{err}"
        );
    }
    let (out, err, code) = d.dif(&["fix", "a.dif"]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(format!("{out}{err}").contains(message), "{out}{err}");
    assert_eq!(d.read("a.dif"), old.replace(';', "").into_bytes());
}

/// A name at a builtin or at a function value: the hint shows the value by position (R25).
#[test]
fn names_at_builtins_and_function_values() {
    let src =
        "int apply(int(int, int) f) {\n\treturn f(1, b: 2)\n}\n\nvoid main() {\n\tprint(x: 1)\n}\n";
    let ds = dif::check_source(src);
    let hints: Vec<_> = ds.iter().map(|d| (d.id, d.hint.as_deref())).collect();
    assert_eq!(
        hints,
        [
            ("R25.named_argument", Some("f(1, 2)")),
            ("R25.named_argument", Some("pass it by position: 1"))
        ]
    );
}

/// The diagnostics of `src` as `line:column id | message | hint`.
fn said(src: &str) -> Vec<String> {
    let line = |d: &dif::diag::Diag| {
        let hint = d.hint.as_deref().unwrap_or("-");
        format!("{}:{} {} | {} | {hint}", d.pos.line, d.pos.col, d.id, d.msg)
    };
    dif::check_source(src).iter().map(line).collect()
}

/// Every kind of pattern with types: variants of a plain and a generic `enum`, `some`, `ok` and
/// `err`, all typed and mixed, a wrong type, and one in a generic function.
const TYPED: &str = "enum Shape {\n\tRect(int w, int h)\n\tDot\n}\n\nenum Tree[T] {\n\tLeaf\n\tNode(T value, Tree[T] left, Tree[T] right)\n}\n\nint area(Shape s) {\n\tswitch s {\n\tcase Shape.Rect(int w, int h):\n\t\treturn w * h\n\tcase Shape.Dot:\n\t\treturn 0\n\t}\n}\n\nint width(Shape s) {\n\tswitch s {\n\tcase Shape.Rect(w, str h):\n\t\treturn w + h - h\n\tcase Shape.Dot:\n\t\treturn 0\n\t}\n}\n\nint sum(Tree[int] t) {\n\tswitch t {\n\tcase Tree.Leaf:\n\t\treturn 0\n\tcase Tree.Node(int v, _, Tree[int] r):\n\t\treturn v + sum(r)\n\t}\n}\n\nvoid show[T](?T o) {\n\tswitch o {\n\tcase some(T v):\n\t\tprint(\"{v}\")\n\tcase none:\n\t\tprint(0)\n\t}\n}\n\nvoid main() {\n\tprint(area(Shape.Rect(2, 3)) + width(Shape.Dot) + sum(Tree.Leaf))\n\tshow(\"42\".parse_int())\n\tshow(\"a\")\n\tswitch \"42\".parse_int() {\n\tcase some(str n):\n\t\tprint(n + 1)\n\tcase none:\n\t\tprint(0)\n\t}\n\tint|str r = err(\"bad\")\n\tswitch r {\n\tcase ok(int // the value\n\t):\n\tcase err(str e): // why\n\t\tprint(e)\n\t}\n}\n";

#[test]
fn test_a_pattern_with_types_is_one_error_at_its_first_type() {
    let src = TYPED.replace(
        "case ok(int // the value\n\t):",
        "case ok(int n):\n\t\tprint(n)",
    );
    let typed = |at: &str, name: &str, variant: &str, case: &str| {
        format!("{at} R10.pattern_type | this pattern gives `{name}` a type, but `{variant}` already tells it | {case}")
    };
    assert_eq!(
        said(&src),
        [
            typed("13:18", "w", "Shape.Rect", "case Shape.Rect(w, h):"),
            typed("22:21", "h", "Shape.Rect", "case Shape.Rect(w, h):"),
            typed("33:17", "v", "Tree.Node", "case Tree.Node(v, _, r):"),
            typed("40:12", "v", "some", "case some(v):"),
            typed("52:12", "n", "some", "case some(n):"),
            typed("59:10", "n", "ok", "case ok(n):"),
            typed("61:11", "e", "err", "case err(e):"),
        ]
    );
}

#[test]
fn test_dif_fix_removes_the_types_without_hints_and_keeps_output_and_comments() {
    let src = TYPED.replace(
        "case ok(int // the value\n\t):",
        "case ok(int n): // the value\n\t\tprint(n)",
    );
    let (out, left, n) = dif::fix_source("main.dif", &src, false);
    assert_eq!((n, left), (7, vec![]));
    let bare = [
        ("Shape.Rect(int w, int h)", "Shape.Rect(w, h)"),
        ("Shape.Rect(w, str h)", "Shape.Rect(w, h)"),
        ("Tree.Node(int v, _, Tree[int] r)", "Tree.Node(v, _, r)"),
        ("some(T v)", "some(v)"),
        ("some(str n)", "some(n)"),
        ("ok(int n)", "ok(n)"),
        ("err(str e)", "err(e)"),
    ];
    let want = bare.iter().fold(src.clone(), |s, (a, b)| s.replace(a, b));
    assert_eq!(out, want);
}

#[test]
fn empty_type_parameters_are_removed_and_the_program_runs() {
    let before = "// one\npub int one[]() { // gives one\n\treturn 1\n}\n\nstruct P[] { // a point\n\tint x\n}\n\nint P.get[ ]() {\n\treturn self.x\n}\n\nenum E[]{\n\tA\n}\n\nvoid main() {\n\tP p = P{x: 3}\n\tprint(one())\n\tprint(p.get())\n\tprint(E.A)\n}\n";
    let after = before.replace("[]", "").replace("[ ]", "");
    let (out, diags, n) = dif::fix_source("main.dif", before, false);
    assert_eq!((out.as_str(), n), (after.as_str(), 4));
    assert!(diags.is_empty(), "{diags:?}");
    let dir = std::env::temp_dir().join(format!("dif-fix-{}-empty-tparams", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.dif"), &out).unwrap();
    let run = dif_command::dif()
        .current_dir(&dir)
        .args(["run", "main.dif"])
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(String::from_utf8_lossy(&run.stdout), "1\n3\nE.A\n");
    assert!(run.status.success());
}

#[test]
fn a_comment_between_empty_type_parameter_brackets_keeps_them() {
    let src =
        "struct P[ // why\n] {\n\tint x\n}\n\nvoid main() {\n\tP p = P{x: 3}\n\tprint(p.x)\n}\n";
    let (out, diags, n) = dif::fix_source("main.dif", src, false);
    assert_eq!((out.as_str(), n), (src, 0));
    assert_eq!(ids(&diags), ["R27.empty_type_params"]);
    assert_eq!((diags[0].pos.line, diags[0].pos.col), (1, 9));
}

/// A type of a module, a comment between the values and a pattern in a module file.
#[test]
fn test_a_pattern_with_module_types_is_fixed_and_prints_the_same() {
    let dir = std::env::temp_dir().join(format!("dif-fix-{}-pattern-types", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let lib = "pub struct Point {\n\tint x\n}\n\npub enum Shape {\n\tAt(Point p, int r)\n}\n";
    let main = "use geo\n\nvoid main() {\n\tgeo.Shape s = geo.Shape.At(geo.Point{x: 1}, 2)\n\tswitch s {\n\tcase geo.Shape.At(geo.Point p, // the middle\n\tint r):\n\t\tprint(p.x + r)\n\t}\n}\n";
    std::fs::write(dir.join("geo.dif"), lib).unwrap();
    std::fs::write(dir.join("main.dif"), main).unwrap();
    let dif = |args: &[&str]| {
        let out = dif_command::dif()
            .current_dir(&dir)
            .args(args)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned();
        (out.status.code(), text)
    };
    let (code, said) = dif(&["check", "main.dif"]);
    assert_eq!(code, Some(1), "{said}");
    assert_eq!(
        said,
        "main.dif:6:20: error[R10]: this pattern gives `p` a type, but `geo.Shape.At` already tells it\n  hint: case geo.Shape.At(p, r):\n"
    );
    assert_eq!(dif(&["fix", "main.dif"]).0, Some(0));
    let fixed = std::fs::read_to_string(dir.join("main.dif")).unwrap();
    let bare = main.replace("geo.Point p,", "p,").replace("int r):", "r):");
    assert_eq!(fixed, bare);
    assert_eq!(dif(&["run", "main.dif"]), (Some(0), "3\n".to_string()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Function literals with the return type that every place here tells, one inside the other.
const OLD_LITERALS: &str = r#"struct Item {
	str name
	int amount
}

void|str twice(void|str(int) f, int n) {
	try f(n)
	try f(n + 1)
}

void each([]int xs, void(int) f) {
	for int x in xs { f(x) }
}

int call(int() f): f()

void main() {
	[]Item items = [Item{name: "a", amount: 2}, Item{name: "b", amount: 5}]
	print(items.filter(bool(Item a) { return a.amount > 2 }).map(str(Item a) { return a.name }))
	print(items.map(int(Item a) { return [1, 2].map(int(int x) { return x * a.amount }).len() }))
	each([1, 2], void(int x) { print(x) })
	print(call(int() { return 41 }))
	switch twice(void|str(int n) {
		if n > 2 { return err("big") }
		print(n)
	}, 1) {
	case ok:
		print("ok")
	case err(e):
		print(e)
	}
	void(mut Item) up = void(mut Item a) { a.amount += 1 }
	Item it = Item{name: "c", amount: 1}
	up(mut it)
	print(it.amount)
	[]f64 ones = [1, 2].map(f64(int x) { return 1 })
	print(ones)
}
"#;

const LONG_LITERAL: &str = "R26.literal_return_type";

/// The heads that `dif fix` shortens, in the order of the program.
const HEADS: [(&str, &str); 9] = [
    ("bool(Item a) {", "Item a {"),
    ("str(Item a) {", "Item a {"),
    ("int(Item a) {", "Item a {"),
    ("map(int(int x) {", "map(int x {"),
    ("void(int x) {", "int x {"),
    ("int() {", "() {"),
    ("twice(void|str(int n) {", "twice(int n {"),
    ("= void(mut Item a) {", "= mut Item a {"),
    ("map(f64(int x) {", "map(int x {"),
];

#[test]
fn function_literals_lose_the_return_type_their_place_tells() {
    let (out, left, n) = dif::fix_source("main.dif", OLD_LITERALS, false);
    let want = HEADS
        .iter()
        .fold(OLD_LITERALS.to_string(), |s, (old, new)| {
            assert_eq!(s.matches(old).count(), 1, "{old}");
            s.replace(old, new)
        });
    assert_eq!((out.as_str(), n), (want.as_str(), HEADS.len()));
    assert_eq!(left, vec![]);
    assert_eq!(dif::fix_source("main.dif", &out, false), (out, vec![], 0));
}

/// The output is that of the program from when its literals were valid as they are.
#[test]
fn a_program_prints_the_same_without_the_return_types() {
    let (out, _, _) = dif::fix_source("main.dif", OLD_LITERALS, false);
    let dir = std::env::temp_dir().join(format!("dif-fix-old-literals-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.dif"), out).unwrap();
    let mut dif = dif_command::dif();
    let ran = dif.current_dir(&dir).args(["run", "main.dif"]).output();
    std::fs::remove_dir_all(&dir).unwrap();
    let printed = String::from_utf8(ran.unwrap().stdout).unwrap();
    assert_eq!(printed, "[\"b\"]\n[2, 2]\n1\n2\n41\n1\n2\nok\n2\n[1, 1]\n");
}

#[test]
fn a_return_type_goes_with_a_comment_beside_it_only_by_hand() {
    let src = "void main() {\n\tprint([1].map(int( // why\n\t\tint x) { return x }))\n}\n";
    let (out, left, n) = dif::fix_source("main.dif", src, true);
    assert_eq!((out.as_str(), n), (src, 0));
    assert_eq!(left[0].hint.as_deref(), Some("write int x: x"));
}

/// A type parameter comes from the literal alone, and there `1` is an `int`.
#[test]
fn a_return_type_that_nothing_else_tells_is_an_error_without_a_fix() {
    for (literal, short) in [
        ("f64(int x) { return 1 }", "int x: 1"),
        ("?int(int x) { return x }", "int x: x"),
        ("?int(int x) { return none }", "int x: none"),
        (
            "?int(int x) { return if x > 1: x else: none }",
            "int x: if x > 1: x else: none",
        ),
        (
            "map[str]?int(int x) { return {\"a\": 1, \"b\": none} }",
            "int x: {\"a\": 1, \"b\": none}",
        ),
        ("int|str(int x) { return x }", "int x: x"),
    ] {
        let src = format!("void main() {{\n\tprint([1].map({literal}))\n}}\n");
        let (out, left, n) = dif::fix_source("main.dif", &src, true);
        assert_eq!((out, n), (src, 0));
        assert_eq!(ids(&left), [LONG_LITERAL]);
        let hint = format!("declare a variable with the type first and write {short} there");
        assert_eq!(left[0].hint, Some(hint));
    }
}

#[test]
fn a_return_type_goes_from_a_branch_and_from_a_head_over_several_lines() {
    let program = |body: &str| format!("void main() {{\n\t{body}\n\tprint(f(1, 2))\n}}\n");
    for (old, new) in [
        (
            "int(int, int) f = int(int sum,\n\t\tint x) { return sum + x }",
            "int(int, int) f = int sum,\n\t\tint x { return sum + x }",
        ),
        (
            "int(int, int) f = int(\n\t\tint sum,\n\t\tint x,\n\t) { return sum + x }",
            "int(int, int) f = int sum,\n\t\tint x { return sum + x }",
        ),
        (
            "int(int, int) f = if true {\n\t\tint(int a, int b) { return a }\n\t} else { int(int a, int b) { return b } }",
            "int(int, int) f = if true {\n\t\tint a, int b { return a }\n\t} else { int a, int b { return b } }",
        ),
        (
            "int(int, int) f = switch 1 {\n\tcase 1: // why,\n\t\tint(int a, int b) { return a }\n\tdefault:\n\t\tint(int a, int b) { return b }\n\t}",
            "int(int, int) f = switch 1 {\n\tcase 1: // why,\n\t\tint a, int b { return a }\n\tdefault:\n\t\tint a, int b { return b }\n\t}",
        ),
    ] {
        let (out, left, _) = dif::fix_source("main.dif", &program(old), true);
        assert_eq!((out, left), (program(new), vec![]));
        let text = program(new);
        let start = dif::Start::single("main.dif", text.as_bytes());
        let laid_out = dif::format_program(&start, &dif::Memory::default()).unwrap();
        assert_eq!(dif::check_source(&laid_out), vec![], "{laid_out}");
    }
}

fn formatted(src: &str) -> String {
    let start = dif::Start::single("main.dif", src.as_bytes());
    dif::format_program(&start, &dif::Memory::default()).unwrap_or_else(|d| panic!("{d:#?}\n{src}"))
}

/// A file that `dif fmt` saw first ends in the same form as one that `dif fix` saw first.
#[test]
fn fix_finds_the_old_literals_after_fmt_too() {
    let head = "enum Seat { Free, Taken, Held(int n) }\n\nT same[T](T x): x\n\nvoid main() {\n";
    for (old, new) in [
        ("Seat(int x) { return Seat.Taken }", "int x: Seat.Taken"),
        ("Seat(int x) { return Seat.Held(x) }", "int x: Seat.Held(x)"),
        (
            "[]Seat(int x) { return [Seat.Free, Seat.Taken] }",
            "int x: [Seat.Free, Seat.Taken]",
        ),
        (
            "Seat(int x) { return if x > 1 { Seat.Free } else { Seat.Taken } }",
            "int x: if x > 1: Seat.Free else: Seat.Taken",
        ),
        (
            "Seat(int x) {\n\t\tif x > 1 { return Seat.Free }\n\t\treturn Seat.Taken\n\t}",
            "int x {\n\t\tif x > 1: return Seat.Free\n\t\treturn Taken\n\t}",
        ),
        (
            "[]Seat(int x) { return [x].map(Seat(int y) { return Seat.Held(y) }) }",
            "int x: [x].map(int y: Seat.Held(y))",
        ),
    ] {
        let program =
            |l: &str| format!("{head}\tprint([1].map({l}))\n\tprint(same([2].map({l})))\n}}\n");
        let (old, new) = (program(old), program(new));
        let fixed = |src: &str| {
            let (out, left, _) = dif::fix_source("main.dif", src, true);
            assert_eq!(left, vec![], "{out}");
            formatted(&out)
        };
        let first = formatted(&old);
        assert_eq!(formatted(&first), first);
        assert_eq!(fixed(&old), new);
        assert_eq!(fixed(&first), new);
        assert_eq!(
            dif::check_hints("main.dif", new.as_bytes()),
            vec![],
            "{new}"
        );
    }
}

#[test]
fn the_error_of_a_literal_names_its_type_and_shows_it_without() {
    let dir = std::env::temp_dir().join(format!("dif-fix-literal-note-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = "void main() {\n\tprint([1, 2].filter(bool(int x) { return x > 1 }))\n}\n";
    std::fs::write(dir.join("main.dif"), src).unwrap();
    let run = |args: &[&str]| {
        let out = dif_command::dif()
            .current_dir(&dir)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        [out.stdout, out.stderr].map(|b| String::from_utf8(b).unwrap())
    };
    let msg = "this function literal names its return type `bool`, but a literal never does";
    let [_, text] = run(&["check", "main.dif"]);
    let [json, _] = run(&["check", "--json", "main.dif"]);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(
        text.contains(&format!("main.dif:2:22: error[R26]: {msg}\n")),
        "{text}"
    );
    assert!(text.contains("hint: write int x: x > 1\n"), "{text}");
    for part in [
        format!("\"id\":\"{LONG_LITERAL}\",\"severity\":\"error\""),
        "\"line\":2,\"col\":22".to_string(),
        format!("\"message\":\"{msg}\""),
        "\"hint\":\"write int x: x > 1\"".to_string(),
        "\"fix\":{\"offset\":35,\"end\":47,\"text\":\"int x \"}".to_string(),
    ] {
        assert!(json.contains(&part), "{part}\n{json}");
    }
}

#[test]
fn a_place_tells_the_types_of_a_literal_and_of_the_one_inside() {
    let program = |outer: &str, inner: &str| {
        format!("void main() {{\n\t[][](f64(int)) rates = [1].map({outer} {{ return [{inner} {{ return 1 }}] }})\n\tprint(rates[0][0](2))\n}}\n")
    };
    let old = program("[](f64(int))(int a)", "f64(int b)");
    let new = program("int a", "int b");
    assert_eq!(dif::fix_source("main.dif", &old, true), (new, vec![], 2));
}
