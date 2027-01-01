//! No `fix` removes a comment or comments out code (spec §0.3a).

use std::path::Path;

mod dif_command;
mod sources;

/// Every form in which a fix would lose its comment, by the id of the message.
const LOSING: &[(&str, &str)] = &[
    ("L7.wrap_operator", "void main() {\n\tint a = 1\n\tint b = 2\n\tint c = a +% // keep\n\tb\n\tprint(c)\n}\n"),
    ("L7.wrap_operator", "void main() {\n\tint a = 1\n\tint b = 2\n\tint c = a +% /* keep */ b\n\tprint(c)\n}\n"),
    ("R3.body_next_line", "void main() {\n\tbool b = true\n\tif b // keep\n\t{\n\t\tprint(1)\n\t}\n}\n"),
    ("R3.body_next_line", "test \"x\" panics \"p\" // keep\n{\n\tprint(1)\n}\n"),
    ("R18.panics_head", "test \"x\" panics /* head */ \"p\" {\n\tprint(1)\n}\n"),
    ("R3.else_next_line", "void main() {\n\tif true {\n\t\tprint(1)\n\t} // keep\n\telse {\n\t\tprint(2)\n\t}\n}\n"),
    ("R3.else_next_line", "void main() {\n\tif true {\n\t\tprint(1)\n\t}\n\t// keep\n\telse {\n\t\tprint(2)\n\t}\n}\n"),
    ("R3.else_next_line", "void main() {\n\tint x = if true {\n\t\t1\n\t} // keep\n\telse {\n\t\t2\n\t}\n\tprint(x)\n}\n"),
    ("R2.decl_needs_type", "void main() {\n\tvar x = // keep\n\t1\n\tprint(x)\n}\n"),
    ("R2.decl_needs_type", "void main() {\n\tlet x = // keep\n\t1\n\tprint(x)\n}\n"),
    ("R2.typedef_form", "type Op = // keep\nint\n\nvoid main() {\n\tOp x = 1\n\tprint(x)\n}\n"),
    ("R25.named_argument", "int f(int x): x\n\nvoid main() {\n\tprint(f(x: // keep\n\t1))\n}\n"),
    ("R6.mut_extra", "void f(int a) {\n\tprint(a)\n}\n\nvoid main() {\n\tint a = 1\n\tf(mut // keep\n\ta)\n}\n"),
    ("R4.unknown_name", "struct P {\n\tint x\n}\n\nint P.get() {\n\treturn self.x\n}\n\nvoid main() {\n\tP p = P{x: 1}\n\tprint(get(p // keep\n\t))\n}\n"),
    ("R4.unknown_name", "struct P {\n\tint x\n}\n\nint P.add(int n) {\n\treturn self.x + n\n}\n\nvoid main() {\n\tP p = P{x: 1}\n\tprint(add( // keep\n\tp, 2))\n}\n"),
    ("R10.pattern_type", "void main() {\n\t?str o = some(\"a\")\n\tswitch o {\n\tcase some(int // keep\n\tn):\n\t\tprint(n)\n\tcase none:\n\t\tprint(0)\n\t}\n}\n"),
    ("R27.type_arg_inferred", "T id[T](T x) {\n\treturn x\n}\n\nvoid main() {\n\tprint(id[int // keep\n\t](1))\n}\n"),
    ("R27.constraint_every_type", "bool f[equal // keep\nT](T x) {\n\treturn x == x\n}\n\nvoid main() {\n\tprint(f(1))\n}\n"),
    ("R12.or_err_bind", "enum F {\n\tBad\n}\n\nint!str g() {\n\treturn err(\"no\")\n}\n\nint!F h() {\n\tint v = try g() or err(str e): F.Bad(e // keep\n\t)\n\treturn ok(v)\n}\n\nvoid main() {\n\tprint(h().is_ok())\n}\n"),
];

/// Forms whose fix keeps the comment, and `//` inside a string, which is none.
const KEEPING: &[&str] = &[
    "void main() {\n\tint b = 2\n\tint c = (b + // keep\n\t1) +% b\n\tprint(c)\n}\n",
    "void main() {\n\tint a = 1\n\ta ++ // keep\n\tprint(a)\n}\n",
    "void main() {\n\tint a = 1; // keep\n\tprint(a)\n}\n",
    "struct P {\n\tint x\n}\n\nvoid main() {\n\tP p = P{x: 1}\n\tif p == P{x: 1 // keep\n\t} {\n\t\tprint(1)\n\t}\n}\n",
    "enum S {\n\tR(int w, int h)\n}\n\nvoid main() {\n\tS s = S.R(1, 2)\n\tswitch s {\n\tcase S.R(int w, // keep\n\tint h):\n\t\tprint(w + h)\n\t}\n}\n",
    "int f(int x = 1, // keep\nint y = 2) {\n\treturn x + y\n}\n\nvoid main() {\n\tprint(f(1, 2))\n}\n",
    "int f(int x, int y = 1, int z = 2): x + y + z\n\nvoid main() {\n\tprint(f(1, 2, // keep\n\t3))\n}\n",
    "void main() {\n\tprint(0X1F) // keep\n}\n",
    "void main() {\n\tint a = 1\n\tif a == 2 {\n\t\tprint(1)\n\t} elif /* keep */ a == 1 {\n\t\tprint(2)\n\t}\n}\n",
    "void main() {\n\tpub /* keep */ int x = 1\n\tprint(x)\n}\n",
    "void main() {\n\tint a = 1\n\tprint(a +% \"// keep\".len())\n}\n",
];

/// The source without its `keep` or `head` comment.
fn bare(src: &str) -> String {
    (src.replace(" // keep", "").replace("// keep", ""))
        .replace(" /* keep */", "")
        .replace(" /* head */", "")
}

#[test]
fn a_fix_that_would_lose_a_comment_is_withheld() {
    for &(id, src) in LOSING {
        let without = bare(src);
        assert_ne!(without, src);
        let ds = dif::check_source(&without);
        assert!(
            ds.iter().any(|d| d.id == id && d.fix.is_some()),
            "{src}{ds:?}"
        );
        let (out, left, n) = dif::fix_source("main.dif", src, false);
        assert_eq!((out.as_str(), n), (src, 0), "{left:?}");
        let ds = dif::check_source(src);
        let d = ds
            .iter()
            .find(|d| d.id == id)
            .unwrap_or_else(|| panic!("{src}{ds:?}"));
        assert!(d.hint.is_some(), "{src}{d:?}");
        assert!(ds.iter().all(|d| !d.json().contains("\"fix\"")), "{ds:?}");
    }
}

#[test]
fn a_fix_that_keeps_the_comment_is_applied() {
    for &src in KEEPING {
        let (out, _, n) = dif::fix_source("main.dif", src, true);
        assert!(
            n > 0,
            "{src}{:?}",
            dif::check_hints("main.dif", src.as_bytes())
        );
        assert_eq!(comments(&out), comments(src), "{out}");
    }
}

#[test]
fn a_doc_comment_still_becomes_a_comment() {
    let (out, _, n) = dif::fix_source("main.dif", "/// keep\nvoid main() {\n}\n", false);
    assert_eq!((out.as_str(), n), ("// keep\nvoid main() {\n}\n", 1));
}

/// The texts of the comments, sorted; a `//` that swallows code gives another text.
fn comments(src: &str) -> Vec<&str> {
    let mut all: Vec<&str> = (dif::lexer::comments(src).into_iter())
        .map(|(a, b)| &src[a..b])
        .collect();
    all.sort_unstable();
    all
}

/// Every place between two tokens of `src` inside `[from, to]`, the ends included.
fn gaps(src: &str, from: u32, to: u32) -> Vec<usize> {
    let (tokens, _) = dif::lexer::lex(src);
    let mut at: Vec<usize> = (tokens.iter())
        .flat_map(|t| [t.pos.offset, t.end])
        .filter(|&o| from <= o && o <= to)
        .map(|o| o as usize)
        .filter(|&o| src.is_char_boundary(o))
        .collect();
    at.sort_unstable();
    at.dedup();
    at
}

#[test]
fn a_comment_anywhere_in_a_fixed_range_survives_dif_fix() {
    let mut forms = std::collections::BTreeSet::new();
    let (mut variants, mut broken) = (0, Vec::new());
    let all = sources::error_sources()
        .into_iter()
        .chain(LOSING.iter().map(|(id, src)| (id.to_string(), bare(src))));
    for (name, src) in all {
        let diags = dif::check_hints("main.dif", src.as_bytes());
        for d in &diags {
            let Some(fix) = d.fix.as_deref().filter(|_| d.id != "L2.doc_comment") else {
                continue;
            };
            for at in gaps(&src, fix.offset, fix.end) {
                for comment in [" // cut\n", " /* cut */ "] {
                    let with = format!("{}{comment}{}", &src[..at], &src[at..]);
                    let (out, _, _) = dif::fix_source("main.dif", &with, true);
                    variants += 1;
                    forms.insert(d.id);
                    if comments(&out) != comments(&with) {
                        broken.push(format!("{name} {}:\n{with}\n-> {out}", d.id));
                    }
                }
            }
        }
    }
    println!("{variants} variants of {} forms: {forms:?}", forms.len());
    assert!(forms.len() >= 25, "{forms:?}");
    assert!(broken.is_empty(), "{}: {}", broken.len(), broken.join("\n"));
}

#[test]
fn the_command_keeps_the_comment_in_every_file_of_a_program() {
    let dir = std::env::temp_dir().join(format!("dif-keep-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let main = "use m\n\nvoid main() {\n\tprint(m.f(1))\n}\n";
    let module = "pub int f(int b) {\n\treturn b +% // keep\n\tb\n}\n";
    std::fs::write(dir.join("main.dif"), main).unwrap();
    std::fs::write(dir.join("m.dif"), module).unwrap();
    let checked = run(&dir, &["check", "--json", "main.dif"]);
    let folder = run(&dir, &["fix", "."]);
    let after = std::fs::read_to_string(dir.join("m.dif")).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(
        checked.0.contains("\"hint\":\"b.wrap_add(b)\""),
        "{checked:?}"
    );
    assert!(!checked.0.contains("\"fix\""), "{checked:?}");
    assert_eq!((folder.1, after.as_str()), (1, module), "{folder:?}");
    let said = "error[L7]: `+%` does not exist\n  hint: b.wrap_add(b)";
    assert!(folder.0.contains(said), "{folder:?}");
}

/// Runs `dif <args>` in `dir`: all output and the exit code.
fn run(dir: &Path, args: &[&str]) -> (String, i32) {
    let r = dif_command::dif()
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    let text = [r.stdout, r.stderr].concat();
    (
        String::from_utf8_lossy(&text).into_owned(),
        r.status.code().unwrap_or(-1),
    )
}
