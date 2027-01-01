//! Spans of time (`5s`, spec §1.4) and the constants of `std.time` that they replaced: what
//! `dif fix` makes of both. The messages are in `messages.txt`, the limits too.

use std::process::Command;

mod dif_command;

/// A program as it was written before, and what it printed then.
const OLD: &str = r#"use std.time as t

const int GAP = 5 * t.SECOND
const int LONG = t.SECOND * 90 + GAP

struct Job {
	int limit = 2 * t.MINUTE
}

T shown[T](T x) {
	print(3 * t.HOUR)
	return x
}

int halved(int span = t.DAY): span / 2

void main() {
	int n = 7
	print([GAP, LONG, Job{}.limit, shown(n), halved()])
	print([1_500 * t.MILLISECOND, -5 * t.SECOND, -t.SECOND, 10 - 2 * t.MILLISECOND])
	print([n * t.SECOND, t.SECOND * n, (n + 1) * t.SECOND, (5) * t.SECOND, 0x10 * t.SECOND])
	print([2 * 3 * t.SECOND, 60 / 7 * t.SECOND, t.SECOND * 5 * 2, t.DAY / 4 * 1])
	print([t.DAY / t.HOUR, t.HOUR % (7 * t.MINUTE), t.SECOND.max(2 * t.SECOND)])
	print("{5 * t.SECOND} {(f64(3 * t.SECOND) / f64(t.MINUTE)).fixed(3)}")
	print(20 * // twenty
		t.SECOND)
	int span = 60 * t.SECOND
	switch span {
	case t.SECOND: print("a second")
	case t.MINUTE: print("a minute")
	default: print("another span")
	}
	print(t.utc(1_000_000_000 * t.SECOND + t.DAY))
}
"#;

const PRINTED: &str = r#"10800000000000
[5000000000, 95000000000, 120000000000, 7, 43200000000000]
[1500000000, -5000000000, -1000000000, -1999990]
[7000000000, 7000000000, 8000000000, 5000000000, 16000000000]
[6000000000, 8000000000, 10000000000, 21600000000000]
[24, 240000000000, 2000000000]
5000000000 0.050
20000000000
a minute
Date{year: 2001, month: 9, day: 10, hour: 1, minute: 46, second: 40}
"#;

fn fixed(src: &str) -> String {
    let (out, diags, _) = dif::fix_source("main.dif", src, false);
    assert_eq!(diags, [], "{out}");
    out
}

fn run(src: &str) -> String {
    let dir = dif_command::new_cache_folder();
    std::fs::write(dir.join("main.dif"), src).unwrap();
    let mut dif: Command = dif_command::dif();
    let out = dif.args(["run", "main.dif"]).current_dir(&dir).output();
    let out = out.unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn an_old_program_prints_the_same_after_dif_fix() {
    let new = fixed(OLD);
    for old in ["SECOND", "MINUTE", "HOUR", "DAY"] {
        assert!(!new.contains(old), "{new}");
    }
    for line in [
        "const int GAP = 5s\n",
        "const int LONG = 90s + GAP\n",
        "print([1_500ms, -5s, -1s, 10 - 2ms])",
        "print([n * 1s, 1s * n, (n + 1) * 1s, (5) * 1s, 0x10 * 1s])",
        "print([2 * 3 * 1s, 60 / 7 * 1s, 5s * 2, 1d / 4 * 1])",
        "print(20 * // twenty\n\t\t1s)",
    ] {
        assert!(new.contains(line), "{line}\n{new}");
    }
    assert_eq!(run(&new), PRINTED);
}

#[test]
fn every_unit_is_its_number_of_nanoseconds() {
    let src = "void main(): print([1ns, 1us, 1ms, 1s, 1min, 1h, 1d, 0s, 1_500ms, -2min])\n";
    assert_eq!(
        run(src),
        "[1, 1000, 1000000, 1000000000, 60000000000, 3600000000000, 86400000000000, 0, \
         1500000000, -120000000000]\n"
    );
}

#[test]
fn a_span_works_where_a_number_works() {
    let src = r#"const int PAUSE = 20ms

int in_ms(int span = 5s): span / 1ms

void main() {
	print([PAUSE, in_ms(), in_ms(span: 2min), 5s.min(3), 1s * 3, 1s
		.max(2s)])
	print("{1h / 1min}")
	for int span in [1s, 2s, -3s, 4s] {
		switch span {
		case 1s, 2_000ms: print("short")
		case -3s: print("negative")
		default: print("other")
		}
	}
}
"#;
    assert_eq!(
        run(src),
        "[20000000, 5000, 120000, 3, 3000000000, 2000000000]\n60\nshort\nshort\nnegative\nother\n"
    );
}

#[test]
fn a_hex_number_and_an_exponent_keep_their_meaning() {
    let src = "void main(): print(\"{0x1d} {0xd} {1e5} {1_000}\")\n";
    assert_eq!(run(src), "29 13 100000 1000\n");
}

/// The value in `print(…)` after `dif fix`.
fn fixed_value(value: &str) -> String {
    let new = fixed(&format!("void main(): print({value})\n"));
    let new = new.strip_prefix("void main(): print(").unwrap();
    new.strip_suffix(")\n").unwrap().to_string()
}

#[test]
fn a_clear_slip_is_fixed() {
    for (wrong, right) in [
        ("5m", "5min"),
        ("5sec", "5s"),
        ("5S", "5s"),
        ("5MS", "5ms"),
        ("1_0days", "1_0d"),
        ("2w", "14d"),
        ("1.5s", "1_500ms"),
        ("1.5m", "90s"),
        ("0.5d", "12h"),
        ("2.50h", "150min"),
        ("1.000_001s", "1_000_001us"),
        ("5 s", "5s"),
        ("5 minutes", "5min"),
        ("-5 w", "-35d"),
        ("5_s", "5s"),
        ("0xffs", "255s"),
        ("2min 30s", "2min + 30s"),
        ("1h2min3s", "1h + 2min + 3s"),
        ("[2min30s, 1]", "[2min + 30s, 1]"),
    ] {
        assert_eq!(fixed_value(wrong), right, "{wrong}");
    }
}

/// The only message for `body` in `main`: its id, and that it has no fix.
fn only_message(body: &str) -> &'static str {
    let src = format!("void main() {{\n\t{body}\n}}\n");
    let diags = dif::check_source(&src);
    assert_eq!(diags.len(), 1, "{src}\n{diags:?}");
    assert_eq!(diags[0].fix, None, "{src}");
    diags[0].id
}

#[test]
fn what_may_mean_something_else_is_not_fixed() {
    for (body, id) in [
        ("print(5M)", "L8.number_tail"),
        ("print(5y)", "L8.number_tail"),
        ("print(5s2)", "L8.number_tail"),
        ("print(1.5ns)", "L8.unit_fraction"),
        ("print(1e3s)", "L8.unit_fraction"),
        ("print(-2min 30s)", "L8.unit_sum"),
        ("print(3 * 2min30s)", "L8.unit_sum"),
        ("print(2min30s * 3)", "L8.unit_sum"),
        ("int s = 3\n\tprint([5 s])", "S1.expected_op"),
        ("print(200_000 d)", "S1.expected_op"),
    ] {
        assert_eq!(only_message(body), id, "{body}");
    }
}

#[test]
fn a_span_is_an_int_and_no_other_number() {
    for (body, id) in [
        ("i32 x = 5ns\n\tprint(x)", "R8.type_mismatch"),
        ("u64 x = 5ns\n\tprint(x)", "R8.type_mismatch"),
        ("f64 x = 5s / 2\n\tprint(x)", "R8.type_mismatch"),
        ("i32 x = 5\n\tprint(x == 5ns)", "R8.binary_types"),
        (
            "i32 x = 5\n\tswitch x {\n\tcase 5ns: print(1)\n\tdefault: print(2)\n\t}",
            "R8.case_type",
        ),
    ] {
        assert_eq!(only_message(body), id, "{body}");
    }
}

#[test]
fn a_constant_of_the_program_with_an_old_name_is_untouched() {
    let src = "const int SECOND = 3\n\nvoid main(): print(5 * SECOND)\n";
    assert_eq!(fixed(src), src);
}
