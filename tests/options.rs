//! Options of functions (R25): what `dif fix`, `dif fmt` and a panic make of them. The forms and
//! their output are tests/ok/options_*.dif and tests/modules/options_across_files, the messages
//! tests/messages.txt.

mod dif_command;

const FUNCTIONS: &str =
    "str connect(str host, int port = 443, bool tls = true): \"{host}:{port} {tls}\"

T last[T](T x, []T xs = [], int skip = 0): xs.last() ?? x

struct P {
	int x
}

int P.at(int a, int n = 2): self.x + a * 10 + n * 100
";

fn program(call: &str) -> String {
    format!("{FUNCTIONS}\nvoid main() {{\n\tP p = P{{x: 1}}\n\tprint(p.x)\n\tprint({call})\n}}\n")
}

/// stdout, stderr and the exit code of `dif run`.
fn run(src: &str) -> (String, String, i32) {
    let folder = dif_command::new_cache_folder();
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("main.dif"), src).unwrap();
    let mut dif = dif_command::dif();
    let out = dif.current_dir(&folder).args(["run", "main.dif"]);
    let out = out.output().unwrap();
    let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
    (
        text(out.stdout),
        text(out.stderr),
        out.status.code().unwrap(),
    )
}

#[test]
fn a_fixed_call_runs_and_prints_what_it_means() {
    let cases = [
        (
            r#"connect("a", 80)"#,
            r#"connect("a", port: 80)"#,
            "a:80 true",
        ),
        (
            r#"connect("a", 80, false)"#,
            r#"connect("a", port: 80, tls: false)"#,
            "a:80 false",
        ),
        (
            r#"connect("a", tls: false, 80)"#,
            r#"connect("a", tls: false, port: 80)"#,
            "a:80 false",
        ),
        (
            r#"connect(host: "a", tls: false)"#,
            r#"connect("a", tls: false)"#,
            "a:443 false",
        ),
        (
            r#"connect(tls: false, "a")"#,
            r#"connect("a", tls: false)"#,
            "a:443 false",
        ),
        ("p.at(3, 4)", "p.at(3, n: 4)", "431"),
        ("p.at(n: 4, 3)", "p.at(3, n: 4)", "431"),
        ("p.at(a: 3)", "p.at(3)", "231"),
        ("last(1, [5])", "last(1, xs: [5])", "5"),
        ("last(x: \"a\")", "last(\"a\")", "a"),
    ];
    for (wrong, right, output) in cases {
        let (fixed, left, _) = dif::fix_source("main.dif", &program(wrong), false);
        assert_eq!((fixed.as_str(), left), (program(right).as_str(), vec![]));
        let printed = (format!("1\n{output}\n"), String::new(), 0);
        assert_eq!(run(&fixed), printed, "{wrong}");
    }
}

/// Moved by a fix, the values of `f(5, 6)` would change places.
#[test]
fn an_argument_behind_an_option_of_the_declaration_is_one_message_without_a_fix() {
    for call in ["f(5, 6)", "f(5)", "f(6, a: 5)"] {
        let wrong = format!("int f(int a = 1, int b): a - b\n\nvoid main(): print({call})\n");
        let (fixed, left, n) = dif::fix_source("main.dif", &wrong, false);
        let ids: Vec<&str> = left.iter().map(|d| d.id).collect();
        assert_eq!((fixed, ids, n), (wrong, vec!["R25.option_order"], 0));
    }
}

#[test]
fn names_and_defaults_have_one_form_in_dif_fmt() {
    let src = "enum Level { Low, High(int by) }

int f(int x,int(int) g=int y:y+1,Level level  =  Level.Low): g(x)

void main() {
	print(f(1,g:int y:y*2,level:Level.High( 3 )))
	print(f(1,
	level : Low))
}
";
    let want = "enum Level { Low, High(int by) }

int f(int x, int(int) g = int y: y + 1, Level level = Low): g(x)

void main() {
	print(f(1, g: int y: y * 2, level: High(3)))
	print(f(1,
		level: Low))
}
";
    let format = |src: &str| {
        let start = dif::Start::single("main.dif", src.as_bytes());
        dif::format_program(&start, &dif::Memory::default()).unwrap()
    };
    assert_eq!(format(src), want);
    assert_eq!(format(want), want);
}

#[test]
fn a_panic_in_a_default_names_its_place_in_the_declaration_and_comes_after_the_arguments() {
    let src = "int inverse(int n): 10 / n

int f(
	int a,
	int b = inverse(0),
	int c = [1, 2][5],
): a + b + c

int told(int n) {
	print(n)
	return n
}

void main() {
	print(f(told(1), b: told(2)))
}
";
    let (out, err, code) = run(src);
    assert_eq!((out.as_str(), code), ("1\n2\n", 2), "{err}");
    assert!(err.contains("(main.dif:6:"), "{err}");
}

#[test]
fn a_default_is_computed_only_by_the_calls_that_leave_it_out() {
    let c = |call: &str| {
        let src = format!(
            "int twice(int n): n * 2\n\nint f(int a = twice(4)): a\n\nvoid main(): print({call})\n"
        );
        let c = dif::compile("main.dif", src.as_bytes()).unwrap();
        c[c.rfind("d_main(void)").unwrap()..]
            .matches("dv1_a_d_f()")
            .count()
    };
    assert_eq!((c("f()"), c("f(a: 1)")), (1, 0));
}
