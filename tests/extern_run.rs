//! Programs with `extern` blocks (R17) and the C compiler: calls, the comparison with the header,
//! and the store of `dif run` when a header changes. Every test runs with gcc and with clang.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

mod dif_command;

const GOOD: &str = "extern \"math.h\" {\n\tf64 cbrt(f64 x)\n}\n\nvoid main() {\n\tprint(cbrt(1.0) + 2)\n}\n\ntest \"the root\" {\n\tassert(cbrt(1.0) == 1)\n}\n";
const MAIN: &str = "void main() {\n\tprint(1)\n}\n\ntest \"nothing\" {\n\tassert(true)\n}\n";
const WIDTHS: &str = "C's int is c.int, long is c.long, size_t is c.size";

/// A folder with programs, headers in `include`, a store and a C compiler that counts its calls.
struct Dir {
    path: PathBuf,
    store: PathBuf,
}

/// Output, errors and exit status.
type Told = (String, String, Option<i32>);

impl Dir {
    fn new(compiler: &str) -> Dir {
        let dir = Dir {
            path: dif_command::new_cache_folder(),
            store: dif_command::new_cache_folder(),
        };
        fs::create_dir(dir.path.join("include")).unwrap();
        dir.compiler(&format!("exec {compiler} \"$@\""));
        dir
    }

    fn compiler(&self, last_line: &str) {
        let calls = self.path.join("calls");
        let text = format!(
            "#!/bin/sh\necho \"$*\" >>{}\n{last_line}\n",
            calls.display()
        );
        self.file("cc", &text);
        fs::set_permissions(self.path.join("cc"), PermissionsExt::from_mode(0o755)).unwrap();
    }

    fn file(&self, name: &str, text: &str) {
        fs::write(self.path.join(name), text).unwrap();
    }

    /// A header; the clock moves on, so that the store trusts it.
    fn header(&self, name: &str, text: &str) {
        self.file(&format!("include/{name}"), text);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    fn dif(&self, args: &[&str]) -> Command {
        let mut dif = dif_command::dif();
        dif.current_dir(&self.path)
            .args(args)
            .env("XDG_CACHE_HOME", &self.store)
            .env("CPATH", self.path.join("include"))
            .env("CC", self.path.join("cc"));
        dif
    }

    fn told(&self, args: &[&str]) -> Told {
        told(&mut self.dif(args))
    }

    /// `dif run` of `main.dif` with the text `src`.
    fn run(&self, src: &str) -> Told {
        self.file("main.dif", src);
        self.told(&["run", "main.dif"])
    }

    /// How often the C compiler translated or linked since the last question.
    fn new_calls(&self) -> usize {
        let calls = self.path.join("calls");
        let text = fs::read_to_string(&calls).unwrap_or_default();
        let _ = fs::remove_file(calls);
        text.lines().filter(|l| l.contains(" -o ")).count()
    }
}

fn told(command: &mut Command) -> Told {
    let out = command.output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (text(out.stdout), text(out.stderr), out.status.code())
}

fn printed(text: &str) -> Told {
    (text.into(), String::new(), Some(0))
}

/// gcc and clang, as far as they are there.
fn compilers() -> Vec<&'static str> {
    let works = |cc: &&str| {
        let mut version = Command::new(cc);
        let version = version.arg("--version").stdout(Stdio::null()).status();
        version.is_ok_and(|s| s.success())
    };
    let (found, missing): (Vec<_>, Vec<_>) = ["gcc", "clang", "tcc"].into_iter().partition(works);
    eprintln!("not installed, skipped: {missing:?}");
    assert!(!found.is_empty(), "gcc or clang is needed for these tests");
    found
}

/// The lines without the excerpts of the code.
fn messages(stderr: &str) -> Vec<&str> {
    let lines = stderr.lines();
    lines
        .filter(|l| l.starts_with("main.dif:") || l.starts_with("  hint: "))
        .collect()
}

/// A program whose block for `header` holds `lines`; the first one is line 4.
fn declares(header: &str, lines: &str) -> String {
    format!("use std.c\n\nextern \"{header}\" {{\n\t{lines}\n}}\n\n{MAIN}")
}

#[test]
fn a_c_function_is_called_by_run_build_and_test() {
    for cc in compilers() {
        let dir = Dir::new(cc);
        assert_eq!(dir.run(GOOD), printed("3\n"), "{cc}");
        assert_eq!(dir.told(&["build", "main.dif", "-o", "main"]).2, Some(0));
        let built = told(&mut Command::new(dir.path.join("main")));
        assert_eq!(built, printed("3\n"), "{cc}");
        let (out, _, code) = dir.told(&["test", "main.dif"]);
        assert!(out.contains("1 passed"), "{cc}: {out}");
        assert_eq!(code, Some(0));
    }
}

/// The block, its lines, then the message and the hint.
fn wrong_blocks() -> Vec<(&'static str, &'static str, String, String)> {
    let floats = format!("{WIDTHS}; float, pointers and `...` cannot be declared yet");
    let macro_hint = "only functions can be called; write its value as a const";
    vec![
        (
            "stdlib.h",
            "int abs(int n)",
            "4:6: error[R17]: `abs` is declared differently in stdlib.h: there it is c.int abs(c.int n)".into(),
            format!("declare it so; {WIDTHS}"),
        ),
        (
            "math.h",
            "c.int cbrt(f64 x)",
            "4:8: error[R17]: `cbrt` is declared differently in math.h: there it is f64 cbrt(f64 x)".into(),
            format!("declare it so; {WIDTHS}"),
        ),
        (
            "math.h",
            "f64 pow(f64 x)",
            "4:6: error[R17]: `pow` is declared differently in math.h: it does not have 1 parameter there".into(),
            WIDTHS.into(),
        ),
        (
            "math.h",
            "f64 cbrt()",
            "4:6: error[R17]: `cbrt` is declared differently in math.h: it has parameters there".into(),
            WIDTHS.into(),
        ),
        (
            "stdio.h",
            "c.int printf(c.int n)",
            "4:8: error[R17]: `printf` is declared differently in stdio.h".into(),
            floats.clone(),
        ),
        (
            "math.h",
            "f64 sqrtf(f64 x)",
            "4:6: error[R17]: `sqrtf` is declared differently in math.h".into(),
            floats,
        ),
        (
            "math.h",
            "f64 cbrtt(f64 x)",
            "4:6: error[R17]: math.h declares no function `cbrtt`".into(),
            "check the spelling, or name the header that declares it".into(),
        ),
        (
            "math.h",
            "f64 M_PI()",
            "4:6: error[R17]: `M_PI` is a macro in math.h, not a function".into(),
            macro_hint.into(),
        ),
        (
            "errno.h",
            "c.int errno()",
            "4:8: error[R17]: `errno` is a macro in errno.h, not a function".into(),
            macro_hint.into(),
        ),
        (
            "counter.h",
            "c.int counter()",
            "4:8: error[R17]: `counter` is a variable in counter.h, not a function".into(),
            "only functions can be called; remove the line".into(),
        ),
        (
            "nothere.h",
            "c.int f()",
            "3:8: error[R17]: the C compiler finds no header `nothere.h`".into(),
            "check the spelling, or install the package with the header; CPATH names more folders to search".into(),
        ),
        (
            "unfinished.h",
            "c.int unfinished()",
            "3:8: error[R17]: the C compiler finds an error in `unfinished.h`".into(),
            "if it needs another header first, put an `extern` block with that header before this one".into(),
        ),
        (
            "nolib.h",
            "c.int nolib()",
            "4:8: error[R17]: `nolib` is declared in nolib.h, but the C library does not have it".into(),
            "only the C library and its part for mathematics are linked; other libraries cannot be used yet".into(),
        ),
    ]
}

#[test]
fn a_wrong_declaration_is_reported_at_its_place_and_never_in_the_words_of_the_c_compiler() {
    for cc in compilers() {
        let dir = Dir::new(cc);
        dir.header("counter.h", "extern int counter;\n");
        dir.header("nolib.h", "int nolib(void);\n");
        dir.header("unfinished.h", "int unfinished(void\n");
        for (header, line, message, hint) in wrong_blocks() {
            dir.file(
                "main.dif",
                &declares(header, line).replace("print(1)", &used(line)),
            );
            let want = [format!("main.dif:{message}"), format!("  hint: {hint}")];
            for (args, code) in [
                (&["run", "main.dif"][..], 1),
                (&["build", "main.dif", "-o", "main"], 1),
                (&["test", "main.dif"], 2),
            ] {
                let (_, err, status) = dir.told(args);
                assert_eq!(messages(&err), want, "{cc} {args:?} {line}: {err}");
                assert_eq!(err.lines().count(), 2, "{cc}: {err}");
                assert_eq!(status, Some(code), "{cc} {args:?} {line}");
            }
        }
    }
}

/// A call of the function that `line` declares.
fn used(line: &str) -> String {
    let (head, params) = line.split_once('(').unwrap();
    let name = head.split(' ').next_back().unwrap();
    let args = match params.matches(',').count() {
        _ if params == ")" => "",
        0 => "1",
        _ => "1, 1",
    };
    format!("print({name}({args}))")
}

#[test]
fn every_wrong_declaration_gets_its_own_message() {
    let src = declares("stdlib.h", "int abs(int n)\n\tc.long labs(c.long n)\n\tint atoi(int n)\n\tint gone(int n)\n\tint gone_too()");
    for cc in compilers() {
        let (_, err, code) = Dir::new(cc).run(&src);
        let places: Vec<_> = messages(&err)
            .iter()
            .filter_map(|m| m.split(" error").next()?.strip_prefix("main.dif:"))
            .collect();
        assert_eq!(places, ["4:6:", "6:6:", "7:6:", "8:6:"], "{cc}: {err}");
        assert_eq!(code, Some(1));
    }
}

#[test]
fn a_wrong_declaration_in_a_module_is_reported_there() {
    for cc in compilers() {
        let dir = Dir::new(cc);
        dir.file(
            "numbers.dif",
            "extern \"math.h\" {\n\tf64 cbrtt(f64 x)\n}\n\npub int one() {\n\treturn 1\n}\n",
        );
        let (_, err, code) = dir.run("use numbers\n\nvoid main() {\n\tprint(numbers.one())\n}\n");
        assert!(
            err.starts_with("numbers.dif:2:6: error[R17]: "),
            "{cc}: {err}"
        );
        assert_eq!(code, Some(1));
    }
}

#[test]
fn dif_test_gives_the_messages_as_json_too() {
    for cc in compilers() {
        let dir = Dir::new(cc);
        dir.file("main.dif", &declares("stdlib.h", "int abs(int n)"));
        let (out, _, code) = dir.told(&["test", "main.dif", "--json"]);
        assert!(out.contains("\"R17.signature\""), "{cc}: {out}");
        assert_eq!(code, Some(2));
    }
}

#[test]
fn another_error_of_the_c_compiler_stays_an_internal_error() {
    for cc in compilers() {
        let dir = Dir::new(cc);
        for broken in [
            &format!("case \"$1\" in --version) exec {cc} \"$@\";; esac; exec {cc} -Ddif_put_f64=+ \"$@\""),
            "case \"$*\" in *\" -o \"*|*-fsyntax-only*) echo boom >&2; exit 1;; esac",
        ] {
            dir.compiler(broken);
            let (_, err, code) = dir.run(GOOD);
            assert!(
                err.starts_with("dif: internal error: the C compiler"),
                "{err}"
            );
            assert_eq!(code, Some(3), "{cc}");
        }
    }
}

#[test]
fn dif_check_needs_no_c_compiler_and_does_not_look_into_headers() {
    let dir = Dir::new("gcc");
    dir.file("main.dif", &declares("stdlib.h", "int abs(int n)"));
    let mut check = dir.dif(&["check", "main.dif"]);
    let (_, _, code) = told(check.env("PATH", "").env("CC", "/nothing/here"));
    assert_eq!(code, Some(0));
    assert_eq!(dir.new_calls(), 0);
}

#[test]
fn a_right_block_costs_no_call_of_the_c_compiler() {
    for cc in compilers() {
        let dir = Dir::new(cc);
        dir.run("void main() {\n\tprint(3)\n}\n");
        let without = dir.new_calls();
        assert!(without > 0);
        assert_eq!(dir.run(GOOD), printed("3\n"));
        assert_eq!(dir.new_calls(), without, "{cc}");
    }
}

#[test]
fn a_program_without_a_block_has_no_c_for_it() {
    let start = dif::Start::single("main.dif", MAIN.as_bytes());
    let code = dif::program_code(&start, &dif::Memory::default()).unwrap();
    for c in [vec![code.whole()], code.parts(3)].concat() {
        assert!(!c.contains("dif_extern") && !c.contains("DIF_C_CONST"));
    }
}

#[test]
fn macros_and_names_of_a_header_do_not_reach_the_program() {
    let header = "#define min(a, b) ((a) < (b) ? (a) : (b))\n#define I 7\n#define s_ 3\n#define d_n 3\n#define int64_t short\n#define dif_print_int broken\nstatic inline int twice(int a) { return 2 * a; }\n#define twice(a) broken\nint main_menu(void);\n";
    let src = "use std.c\n\nextern \"macros.h\" {\n\tc.int twice(c.int number)\n}\n\nvoid main() {\n\tint n = 3\n\tint I = [n, 5].len()\n\tprint(I.min(n))\n\tprint(twice(4))\n}\n";
    for cc in compilers() {
        let dir = Dir::new(cc);
        dir.header("macros.h", header);
        assert_eq!(dir.run(src), printed("2\n8\n"), "{cc}");
    }
}

#[test]
fn a_header_that_does_not_fit_the_generated_c_is_named() {
    for cc in compilers() {
        let dir = Dir::new(cc);
        dir.header("clash.h", "typedef int dif_str;\nint abs(int);\n");
        let (_, err, code) = dir.run(&declares("clash.h", "c.int abs(c.int n)"));
        let want =
            "main.dif:3:8: error[R17]: the C compiler finds an error in `clash.h`, first at ";
        assert!(
            err.starts_with(want) && err.contains("clash.h:1"), // tcc names no column
            "{cc}: {err}"
        );
        assert_eq!(code, Some(1));

        dir.header(
            "words.h",
            "#define d_n +\nstatic inline int one(int a) { return a; }\n",
        );
        let (_, err, code) = dir.run(&declares("words.h", "c.int one(c.int n)"));
        assert!(err.starts_with("main.dif:"), "{cc}: {err}");
        assert!(
            err.contains("error[R17]") && err.contains("words.h"),
            "{cc}: {err}"
        );
        assert_eq!(code, Some(1));
    }
}

const FROM_HEADER: &str =
    "use std.c\n\nextern \"mine.h\" {\n\tc.int mine()\n}\n\nvoid main() {\n\tprint(mine())\n}\n";

fn mine(value: usize) -> String {
    format!("static inline int mine(void) {{ return {value}; }}\n")
}

#[test]
fn a_changed_header_is_compiled_again() {
    for cc in compilers() {
        for parts in [None, Some("3")] {
            let dir = Dir::new(cc);
            let run = || {
                let mut run = dir.dif(&["run", "main.dif"]);
                parts.map(|n| run.env("DIF_PARTS", n));
                (told(&mut run), dir.new_calls() > 0)
            };
            dir.file("main.dif", FROM_HEADER);
            dir.header("mine.h", "#include \"value.h\"\n");
            dir.header("value.h", &mine(1));
            assert_eq!(run(), (printed("1\n"), true), "{cc} {parts:?}");
            assert_eq!(run(), (printed("1\n"), false), "{cc} {parts:?}");
            // a header that only the header names
            dir.header("value.h", &mine(2));
            assert_eq!(run(), (printed("2\n"), true), "{cc} {parts:?}");
            assert_eq!(run(), (printed("2\n"), false), "{cc} {parts:?}");
            dir.header("mine.h", "");
            let (told, _) = run();
            assert_eq!(told.2, Some(1), "{cc} {parts:?}: {}", told.1);
        }
    }
}

#[test]
fn a_new_header_in_front_of_the_old_one_is_compiled_again() {
    for cc in compilers() {
        let dir = Dir::new(cc);
        let first = dir.path.join("first/later");
        fs::create_dir(dir.path.join("first")).unwrap();
        let folders = format!("{}:{}", first.display(), dir.path.join("include").display());
        let run = || {
            let mut run = dir.dif(&["run", "main.dif"]);
            (told(run.env("CPATH", &folders)), dir.new_calls() > 0)
        };
        dir.file("main.dif", FROM_HEADER);
        dir.header("mine.h", &mine(1));
        assert_eq!(run(), (printed("1\n"), true), "{cc}");
        assert_eq!(run(), (printed("1\n"), false), "{cc}");
        fs::create_dir(&first).unwrap();
        fs::write(first.join("mine.h"), mine(2)).unwrap();
        assert_eq!(run().0, printed("2\n"), "{cc}");
    }
}

#[test]
fn a_header_younger_than_the_build_is_not_trusted() {
    for cc in compilers() {
        let dir = Dir::new(cc);
        dir.header("mine.h", &mine(1));
        // it changes while the C compiler runs
        let header = dir.path.join("include/mine.h");
        let change = format!("echo '{}' >{}", mine(2), header.display());
        let change =
            format!("{cc} \"$@\"; r=$?; case \"$*\" in *\" -o \"*) {change};; esac; exit $r");
        dir.compiler(&change);
        assert_eq!(dir.run(FROM_HEADER), printed("1\n"), "{cc}");
        assert_eq!(dir.run(FROM_HEADER), printed("2\n"), "{cc}");
    }
}

/// Large enough to be compiled in parts, with a function of C in all of them.
fn large(line: &str) -> String {
    let body = "\tn += cbrt(1.0)\n".repeat(80);
    let functions: String = (0..60)
        .map(|k| format!("f64 part{k}() {{\n\tf64 n = 0\n{body}\treturn n\n}}\n\n"))
        .collect();
    let calls: String = (0..60).map(|k| format!("\tprint(part{k}())\n")).collect();
    format!("extern \"math.h\" {{\n\t{line}\n}}\n\n{functions}void main() {{\n{calls}\tprint([8.0].map(cbrt) == [cbrt(8.0)])\n}}\n")
}

#[test]
fn a_large_program_calls_c_from_all_of_its_parts() {
    for cc in compilers() {
        let dir = Dir::new(cc);
        let (out, err, code) = dir.run(&large("f64 cbrt(f64 x)"));
        assert_eq!((err.as_str(), code), ("", Some(0)), "{cc}");
        assert_eq!(out, "80\n".repeat(60) + "true\n", "{cc}");
        assert!(dir.new_calls() > 2, "{cc}: it was compiled as one file");
        let (_, err, code) = dir.run(&large("f64 cbrt(f64 x)\n\ti32 floor(f64 never_called)"));
        let want = "main.dif:3:6: error[R17]: `floor` is declared differently in math.h";
        assert!(err.starts_with(want), "{cc}: {err}");
        assert_eq!(code, Some(1), "{cc}");
    }
}

#[test]
fn a_number_that_does_not_fit_ends_the_program_with_the_number() {
    let cases = [
        (
            "print(c.int(n * 1000000000))",
            "-7000000000 does not fit in c.int",
        ),
        ("print(c.size(n))", "-7 does not fit in c.size"),
        (
            "print(c.int(2147483640) - c.int(n))\n\tprint(c.int(2147483641) - c.int(n))",
            "integer overflow",
        ),
        ("print(c.long(f64(n) * 1e300))", "does not fit in c.long"),
        ("print(c.int(1) / c.int(n + 7))", "division by zero"),
        ("print(c.int(1) << c.int(n + 40))", "shift"),
    ];
    for cc in compilers() {
        let dir = Dir::new(cc);
        for (body, want) in cases {
            let src = format!("use std.c\n\nvoid main() {{\n\tint n = -7\n\t{body}\n}}\n");
            let (_, err, code) = dir.run(&src);
            assert!(
                err.starts_with("panic: ") && err.contains(want),
                "{cc} {body}: {err}"
            );
            assert_eq!(code, Some(2), "{cc} {body}");
        }
    }
}

/// A machine whose `long` has 32 bits: the program says so, it does not calculate something else.
#[test]
fn a_constant_too_large_for_the_types_of_this_machine_stops_the_translation() {
    let code = "use std.c\n\nconst c.long FAR = 5000000000\n\nvoid main() {\n\tprint(FAR)\n}\n";
    for cc in compilers() {
        let dir = Dir::new(cc);
        assert_eq!(dir.run(code), printed("5000000000\n"), "{cc}");
        dir.compiler(&format!("exec {cc} -m32 \"$@\""));
        assert_ne!(dir.run(code).0, "5000000000\n", "{cc}");
    }
}

#[test]
fn a_function_that_two_files_declare_is_reported_in_both() {
    for cc in compilers() {
        let dir = Dir::new(cc);
        let block = "extern \"math.h\" {\n\tf64 cbrtt(f64 x)\n}\n";
        dir.file(
            "numbers.dif",
            &format!("{block}\npub int one() {{\n\treturn 1\n}}\n"),
        );
        let (_, err, code) = dir.run(&format!(
            "use numbers\n\n{block}\nvoid main() {{\n\tprint(numbers.one())\n}}\n"
        ));
        let places: Vec<_> = err.lines().filter(|l| l.contains("error[R17]")).collect();
        let want = [
            "main.dif:4:6: error[R17]: math.h declares no function `cbrtt`",
            "numbers.dif:2:6: error[R17]: math.h declares no function `cbrtt`",
        ];
        assert_eq!(places, want, "{cc}: {err}");
        assert_eq!(code, Some(1));
    }
}
