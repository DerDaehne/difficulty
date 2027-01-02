//! `std.secret` (spec §4.6i): no way from a value to a text shows the secret, and only the type of
//! the library is hidden.

use std::path::{Path, PathBuf};

mod dif_command;

const SECRET: &str = "hunter2";

/// Declarations that every program of this file shares.
const TYPES: &str = r#"
struct Login {
	str user
	secret.Text token
}

enum Access {
	Open
	Key(secret.Text key)
	Both(Access a, Access b)
}

secret.Text key() {
	return secret.env("API_KEY") ?? secret.Text{plain: "unset"}
}

bool same(str a, str b) {
	return a == b
}
"#;

fn file(name: &str, src: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("secret-{name}"));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.dif");
    std::fs::write(&path, src).unwrap();
    path
}

/// stdout, stderr and the exit status of `dif <args>` with the secret in `API_KEY`.
fn dif(args: &[&str]) -> (String, String, Option<i32>) {
    let mut command = dif_command::dif();
    let out = command.args(args).env("API_KEY", SECRET).output().unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (text(&out.stdout), text(&out.stderr), out.status.code())
}

fn with_types(uses: &str, code: &str) -> String {
    format!("use std.secret\n{uses}{TYPES}\n{code}")
}

fn run(name: &str, src: &str) -> (String, String, Option<i32>) {
    dif(&["run", file(name, src).to_str().unwrap()])
}

/// The lines below `panic: …` of a program whose `main` holds `body`.
fn values_of(name: &str, body: &str) -> Vec<String> {
    let src = with_types("", &format!("void main() {{\n{body}\n}}\n"));
    let (_, err, code) = run(name, &src);
    assert_eq!(code, Some(2), "{err}");
    assert!(err.starts_with("panic: assertion failed: "), "{err}");
    err.lines().skip(1).map(|l| l.trim().to_string()).collect()
}

#[test]
fn every_way_to_print_shows_stars() {
    let src = with_types(
        "use std.io\n",
        r#"void main() {
	secret.Text k = key()
	Login login = Login{user: "ada", token: k}
	secret.Text|str good = k
	str|secret.Text bad = err(k)
	?secret.Text maybe = k
	map[secret.Text]int counts = {k: 1}
	print(k)
	print("<{k}>")
	print([k, k])
	print({"a": k})
	print(counts)
	print(login)
	print(maybe)
	print(good)
	print(bad)
	print(Access.Key(k))
	print(Access.Both(Access.Key(k), Access.Open))
	print({"all": [login]})
	print("{[maybe, maybe]}")
	io.write(k)
	io.write([login])
	io.eprint(k)
	io.eprint("{login}")
	print(k.plain.len())
}
"#,
    );
    let (out, err, code) = run("print", &src);
    let want = r#"***
<***>
[***, ***]
{"a": ***}
{***: 1}
Login{user: "ada", token: ***}
some(***)
ok(***)
err(***)
Access.Key(***)
Access.Both(Access.Key(***), Access.Open)
{"all": [Login{user: "ada", token: ***}]}
[some(***), some(***)]
***[Login{user: "ada", token: ***}]7
"#;
    assert_eq!((out.as_str(), code), (want, Some(0)), "{err}");
    assert_eq!(err, "***\nLogin{user: \"ada\", token: ***}\n");
}

#[test]
fn a_program_that_ends_with_a_secret_shows_stars() {
    let cases = [
        (
            "main-error",
            "",
            "void|secret.Text main() {\n\treturn err key()\n}\n",
            "error: ***\n",
        ),
        (
            "main-list",
            "",
            "void|[]Login main() {\n\treturn err [Login{user: \"a\", token: key()}]\n}\n",
            "error: [Login{user: \"a\", token: ***}]\n",
        ),
    ];
    for (name, uses, code, want) in cases {
        let (out, err, status) = run(name, &with_types(uses, code));
        assert_ne!(status, Some(0), "{name}");
        assert!(err.contains(want) && !err.contains(SECRET), "{name}: {err}");
        assert_eq!(out, "", "{name}");
    }
}

#[test]
fn assert_hides_both_sides_of_a_comparison_that_reads_plain() {
    let locals = "\tsecret.Text k = key()\n\t[]str words = [\"hunter3\"]\n\tstr other = words[0]\n";
    let cases = [
        ("k.plain == other", "k.plain = ***|other = ***"),
        ("other == k.plain", "other = ***|k.plain = ***"),
        ("same(k.plain, other)", "same(k.plain, other) = ***"),
        (
            "k.plain.len() == other.len() + 1",
            "k.plain.len() = ***|other.len() + 1 = ***",
        ),
        (
            "\"Bearer {k.plain}\" == other",
            "\"Bearer {k.plain}\" = ***|other = ***",
        ),
        ("[k.plain][0] == other", "[k.plain][0] = ***|other = ***"),
        (
            "words.any(str w: w == k.plain)",
            "words.any(str w: w == k.plain) = ***",
        ),
        (
            "other.len() > 5 && k.plain == other",
            "other.len() = 7|k.plain = ***|other = ***",
        ),
        (
            "other == \"x\" || k.plain == other",
            "other = ***|k.plain = ***",
        ),
        (
            "words.len() < k.plain.len() < other.len()",
            "words.len() = ***|k.plain.len() = ***|other.len() = ***",
        ),
        (
            "k == secret.Text{plain: other}",
            "k = ***|secret.Text{plain: other} = ***",
        ),
        (
            "Login{user: other, token: k}.user == \"x\"",
            "Login{user: other, token: k}.user = \"hunter3\"",
        ),
    ];
    for (i, (condition, want)) in cases.into_iter().enumerate() {
        let got = values_of(
            &format!("assert-{i}"),
            &format!("{locals}\tassert({condition})"),
        );
        assert_eq!(got.join("|"), want, "{condition}");
    }
}

#[test]
fn a_copy_of_plain_is_an_ordinary_text() {
    let got = values_of("copy", "\tstr text = key().plain\n\tassert(text == \"\")");
    assert_eq!(got, ["text = \"hunter2\""]);
}

#[test]
fn a_test_shows_stars_in_each_form_of_its_output() {
    let src = with_types(
        "use std.os\n",
        r#"
// double(key()) == [key()]
[]secret.Text double(secret.Text k) { return [k, k] }

void|secret.Text refuse() {
	return err key()
}

test "compare" {
	str other = "hunter3"
	assert(key().plain == other)
}

test "value" {
	print(key())
	[]secret.Text none_yet = []
	assert([key()] == none_yet)
}

test "try" {
	try refuse()
}

test "inner assert" {
	assert_panic("other words", () { assert(key().plain == "") })
}

test "good" {
	print(key())
}
"#,
    );
    let path = file("test", &src);
    for extra in [&[][..], &["--all"], &["--json"]] {
        let args = [&["test", path.to_str().unwrap()], extra].concat();
        let (out, err, code) = dif(&args);
        assert_eq!(code, Some(1), "{out}{err}");
        assert!(!out.contains(SECRET) && !err.contains(SECRET), "{out}{err}");
        assert!(
            !out.contains("hunter3\" ") && !out.contains("= \"hunter3"),
            "{out}"
        );
        // compare 2, value 1, 1 and its output, try 1, inner assert 1, example 0
        assert!(out.matches("***").count() >= 7, "{out}");
        assert!(out.contains("try failed: ***"), "{out}");
    }
}

#[test]
fn only_the_type_of_the_library_is_hidden() {
    let own = "struct Text {\n\tstr plain\n}\n\nvoid main() {\n\tText t = Text{plain: \"seen\"}\n\tprint(t)\n\tassert(t.plain == \"\")\n}\n";
    let (out, err, _) = run("own-type", own);
    assert_eq!(out, "Text{plain: \"seen\"}\n", "{err}");
    assert!(err.ends_with("    t.plain = \"seen\"\n"), "{err}");

    let main = "use secret\nuse std.secret as s\n\nvoid main() {\n\tprint(secret.Text{plain: \"seen\"})\n\tprint(s.Text{plain: \"gone\"})\n\tassert(s.Text{plain: \"gone\"}.plain == secret.Text{plain: \"gone\"}.plain && secret.Text{plain: \"seen\"}.plain == \"\")\n}\n";
    let path = file("own-module", main);
    std::fs::write(
        path.with_file_name("secret.dif"),
        "pub struct Text {\n\tstr plain\n}\n",
    )
    .unwrap();
    let (out, err, _) = dif(&["run", path.to_str().unwrap()]);
    assert_eq!(out, "Text{plain: \"seen\"}\n***\n", "{err}");
    assert!(
        err.ends_with("    secret.Text{plain: \"seen\"}.plain = \"seen\"\n"),
        "{err}"
    );
}

#[test]
fn generic_code_and_methods_keep_the_secret() {
    let src = with_types(
        "",
        r#"struct Pair[T] {
	T a
	T b
}

str Login.shown() {
	return "{self}"
}

void check[T](T a, T b) {
	print([a, b])
	assert(a == b)
}

void main() {
	secret.Text k = key()
	Pair[secret.Text] pair = Pair{a: k, b: k}
	print(pair)
	print(Login{user: "ada", token: k}.shown())
	check(k, secret.Text{plain: "x"})
}
"#,
    );
    let (out, err, code) = run("generic", &src);
    let want = "Pair{a: ***, b: ***}\nLogin{user: \"ada\", token: ***}\n[***, ***]\n";
    assert_eq!((out.as_str(), code), (want, Some(2)), "{err}");
    assert!(err.ends_with("    a = ***\n    b = ***\n"), "{err}");
}

#[test]
fn env_tells_not_set_from_empty() {
    let src = "use std.secret\n\nvoid main() {\n\tprint(secret.env(\"NO_SUCH_VARIABLE\"))\n\tprint((secret.env(\"EMPTY\") ?? secret.Text{plain: \"x\"}).plain == \"\")\n\tprint(secret.Text{plain: \"a\"} == secret.Text{plain: \"a\"}, )\n}\n";
    let path = file("env", &src.replace(", )", ")"));
    let mut command = dif_command::dif();
    let out = command
        .arg("run")
        .arg(path)
        .env("EMPTY", "")
        .env_remove("NO_SUCH_VARIABLE")
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "none\ntrue\ntrue\n");
}

/// Each message of `dif check` as `id: message | hint`.
fn diags(src: &str) -> Vec<String> {
    let diags = dif::check_source(src);
    let line =
        |d: &dif::diag::Diag| format!("{}: {} | {}", d.id, d.msg, d.hint.as_deref().unwrap_or(""));
    diags.iter().map(line).collect()
}

#[test]
fn json_csv_and_cli_refuse_a_secret_at_any_depth() {
    let plain = "use a str: `.plain` gives it, and `secret.Text{plain: …}` makes a secret of it";
    let env = "take it out and read it with `secret.env(\"NAME\")`";
    let fields = "declare a struct with a field for each argument and option";
    let cases = [
		("json", "print(json.encode(key()))", "`std.secret.Text` has no JSON form: a secret stays out of JSON", plain),
		("json", "print(json.encode({\"a\": [Login{user: \"a\", token: key()}]}))", "`Login` has no JSON form: its field `token` is `std.secret.Text`, and a secret stays out of JSON", plain),
		("json", "Login|json.Err x = json.decode(\"\")\n\tprint(x)", "`Login` has no JSON form: its field `token` is `std.secret.Text`, and a secret stays out of JSON", plain),
		("json", "[]?secret.Text|json.Err x = json.decode(\"\")\n\tprint(x)", "`[]?std.secret.Text` has no JSON form: a secret stays out of JSON", plain),
		("csv", "print(csv.encode([key()]))", "`std.secret.Text` cannot be a row: it is a secret", plain),
		("csv", "print(csv.encode([Login{user: \"a\", token: key()}]))", "`Login` cannot be a row: its field `token` is `std.secret.Text`, and it is a secret", plain),
		("csv", "[]Maybe|csv.Err x = csv.decode(\"\")\n\tprint(x)", "`Maybe` cannot be a row: its field `token` is `?std.secret.Text`, and it is a secret", plain),
		("cli", "Login|cli.Err x = cli.parse(os.args())\n\tprint(x)", "`token` is `std.secret.Text`, but other users of the computer can see the arguments of a program", env),
		("cli", "Maybe|cli.Err x = cli.parse(os.args())\n\tprint(x)", "`token` is `?std.secret.Text`, but other users of the computer can see the arguments of a program", env),
		("cli", "secret.Text|cli.Err x = cli.parse(os.args())\n\tprint(x)", "a command line cannot fill `std.secret.Text`", fields),
	];
    for (module, body, message, hint) in cases {
        let code = format!(
            "struct Maybe {{\n\t?secret.Text token = none\n}}\n\nvoid main() {{\n\t{body}\n}}\n"
        );
        let got = diags(&with_types(
            &format!("use std.{module}\nuse std.os\n"),
            &code,
        ));
        assert_eq!(
            got,
            [format!("R28.no_{module}_form: {message} | {hint}")],
            "{body}"
        );
    }
}

#[test]
fn the_ways_of_the_hints_compile() {
    let src = with_types(
        "use std.cli\nuse std.csv\nuse std.json\nuse std.os\n",
        r#"struct Sent {
	str user
	str token
}

struct Options {
	bool quiet = false
}

void|json.Err main() {
	Options o = cli.parse(os.args()) ?? Options{}
	secret.Text token = secret.env("API_KEY") ?? secret.Text{plain: ""}
	Sent sent = Sent{user: "ada", token: token.plain}
	print(json.encode(sent))
	print(csv.encode([sent]))
	Sent got = try json.decode("\{\"user\": \"ada\", \"token\": \"abc\"\}")
	print(Login{user: got.user, token: secret.Text{plain: got.token}})
	print(o.quiet)
}
"#,
    );
    let (out, err, code) = run("hints", &src);
    let want = "{\"user\":\"ada\",\"token\":\"hunter2\"}\nuser,token\nada,hunter2\n\nLogin{user: \"ada\", token: ***}\nfalse\n";
    assert_eq!(
        (out.replace("\r", ""), code),
        (want.to_string(), Some(0)),
        "{err}"
    );
}

#[test]
fn a_hint_writes_the_alias() {
    let src = "use std.cli\nuse std.json\nuse std.os\nuse std.secret as s\n\nstruct O {\n\ts.Text t\n}\n\nvoid main() {\n\tO o = cli.parse(os.args())\n\tprint(json.encode(o))\n}\n";
    let got = diags(src).concat();
    assert!(
        got.contains("`s.env(\"NAME\")`") && got.contains("`s.Text{plain: …}`"),
        "{got}"
    );
}

#[test]
fn a_secret_has_no_order() {
    let got = diags("use std.secret\n\nbool f(secret.Text a, secret.Text b) { return a < b }\n\nvoid main() { print(f(secret.Text{plain: \"\"}, secret.Text{plain: \"\"})) }\n");
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].starts_with("R8."), "{got:?}");
}
