//! `io.IoErr` is the old name of `io.Err` (spec §4.6): one error with a fix at each place.

fn found(src: &str) -> Vec<String> {
    let text = |d: dif::diag::Diag| {
        let hint = d.hint.as_deref().unwrap_or("").to_string();
        format!("{}:{} {} {} | {hint}", d.pos.line, d.pos.col, d.id, d.msg)
    };
    dif::check_source(src).into_iter().map(text).collect()
}

const EVERY_PLACE: &str = "enum Wrap {
	Io(@.IoErr cause)
}

str say(@.IoErr e): switch e {
	case @.IoErr.NotFound(path): \"gone: {path}\"
	default: \"{[@.IoErr.Other(OLD, OLD)].len()} IoErr\"
}

str|Wrap read(): try @.read_file(\"x\") or Wrap.Io // IoErr

void|@.IoErr main() {
	[]@.IoErr es = [@.IoErr.NotFound(\"a\")]
	map[str](str|@.IoErr) m = {\"b\": err @.IoErr.InvalidUtf8(\"c\")}
	print(es.map(@.IoErr e: e.text()))
	switch @.read_file(\"b\") {
	case err @.IoErr.NotFound(path): print(path)
	case err e: print(\"{e} {m}\")
	default: print(read())
	}
	str s = try @.read_file(\"x\") or @.IoErr.NotFound(\"b\")
	print(s)
}
";

fn program(name: &str, head: &str) -> String {
    let body = EVERY_PLACE.replace('@', name);
    format!("use std.io{head}\n\nconst str OLD = \"IoErr\"\n\n{body}")
}

#[test]
fn every_use_of_the_old_name_is_one_error_and_its_fix() {
    for (name, head) in [("io", ""), ("files", " as files")] {
        let old = program(name, head);
        let want = format!("R16.io_err the error type of `std.io` is called `{name}.Err`, not `{name}.IoErr` | {name}.Err");
        let got = found(&old);
        assert_eq!(got.len(), 12, "{got:#?}");
        assert!(got.iter().all(|d| d.ends_with(&want)), "{got:#?}");
        assert!(
            got[0].starts_with(&format!("6:{} ", name.len() + 6)),
            "{}",
            got[0]
        );

        let (new, rest, _) = dif::fix_source("main.dif", &old, false);
        let right = old.replace(&format!("{name}.IoErr"), &format!("{name}.Err"));
        assert_eq!((new, rest), (right, Vec::new()));
    }
}

#[test]
fn a_type_of_the_program_may_be_called_io_err() {
    let own = "use std.io\n\nenum IoErr {\n\tMine\n\tIo(io.Err cause)\n}\n\nstr|IoErr read(): try io.read_file(\"x\") or IoErr.Io\n\nvoid main() {\n\tIoErr e = IoErr.Mine\n\tprint(e)\n\tprint(read())\n}\n";
    assert_eq!(found(own), [""; 0]);
}

#[test]
fn an_error_type_of_the_program_and_the_standard_one_are_told_apart() {
    let program = |body: &str| {
        format!(
            "use std.io\n\nenum Err {{\n\tNotFound(str path)\n}}\n\n{body}\n\nvoid main() {{}}\n"
        )
    };
    let cases = [
        (
            "str|Err a(): try io.read_file(\"x\")",
            "7:14 R12.try_error_mismatch `try` gives io.Err, but the function returns str|Err | `Err` has no variant for it: add `Cause(io.Err cause)` to enum Err, then try io.read_file(\"x\") or Err.Cause",
        ),
        (
            "str|Err a(): try io.read_file(\"x\") or NotFound",
            "7:39 R8.alt_holds `Err.NotFound` holds str, but the cause is io.Err | handle the error with switch: case ok(…): … case err(…): …",
        ),
        (
            "io.Err a(): Err.NotFound(\"x\")",
            "7:13 R8.type_mismatch expected io.Err, found Err | ",
        ),
        (
            "Err a(): io.Err.NotFound(\"x\")",
            "7:10 R8.type_mismatch expected Err, found io.Err | ",
        ),
    ];
    for (body, want) in cases {
        assert_eq!(found(&program(body)), [want], "{body}");
    }
}
