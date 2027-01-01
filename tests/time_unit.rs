//! A number of nanoseconds without a unit (R29, spec §4.6b): which programs are refused, and
//! that both readings the hint names compile.

/// `body` of `main` in a file with both modules under their own names.
fn program(body: &str) -> String {
    format!("use std.process\nuse std.time\n\nvoid main() {{\n{body}\n}}\n")
}

fn ids(src: &str) -> Vec<&'static str> {
    dif::check_source(src).iter().map(|d| d.id).collect()
}

const SLEEP: &str =
    "\ttime.sleep(N)\n\tprocess.Command c = process.Command{args: [\"true\"]}\n\tprint(c)";
const LIMIT: &str = "\tprint(process.Command{args: [\"true\"], limit: N})\n\ttime.sleep(0)";
const ASSIGN: &str = "\tprocess.Command c = process.Command{args: [\"true\"]}\n\tc.limit = N\n\tprint(c)\n\ttime.sleep(0)";

#[test]
fn a_literal_under_a_millisecond_is_refused_in_all_three_places() {
    let places = [
        (SLEEP, "R29.sleep_unit"),
        (LIMIT, "R29.limit_unit"),
        (ASSIGN, "R29.limit_unit"),
    ];
    for (place, id) in places {
        for n in ["1", "5", "999_999", "(5)", "((5))", "0x5", "0b101", "5_0"] {
            let src = program(&place.replace('N', n));
            assert_eq!(ids(&src), [id], "{src}");
        }
    }
}

#[test]
fn zero_a_millisecond_negatives_units_names_and_expressions_are_accepted() {
    let valid = [
        "0",
        "0x0",
        "1_000_000",
        "20_000_000",
        "-5",
        "-(5)",
        "NAPPING",
        "n",
        "5s",
        "5ns",
        "999_999ns",
        "5 + 0",
    ];
    for place in [SLEEP, LIMIT, ASSIGN] {
        for n in valid {
            let body = format!("\tint n = 5\n{}", place.replace('N', n));
            let src = format!("{}\nconst int NAPPING = 5\n", program(&body));
            assert_eq!(ids(&src), [] as [&str; 0], "{src}");
        }
    }
}

#[test]
fn both_readings_of_the_hint_compile_without_std_time() {
    for (n, readings) in [
        ("5", ["5s", "5ms"]),
        ("999_999", ["999_999s", "999_999ms"]),
        ("0x10", ["16s", "16ms"]),
    ] {
        let with = |n: &str| {
            format!("use std.process\n\nvoid main() {{\n\tprint(process.Command{{args: [\"true\"], limit: {n}}})\n}}\n")
        };
        let hint = dif::check_source(&with(n)).remove(0).hint;
        let want = format!(
            "write {} for seconds or {} for milliseconds",
            readings[0], readings[1]
        );
        assert_eq!(hint, Some(want));
        for reading in readings {
            assert_eq!(dif::check_source(&with(reading)), []);
        }
    }
}

#[test]
fn a_sleep_function_and_a_limit_field_of_the_program_are_accepted() {
    let src = "struct Command {\n\tint limit = 0\n}\n\nvoid sleep(int n): print(n)\n\n\
        void main() {\n\tsleep(5)\n\tCommand c = Command{limit: 5}\n\tc.limit = 5\n\tprint(c)\n}\n";
    assert_eq!(ids(src), [] as [&str; 0], "{src}");
}
