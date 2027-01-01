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
fn zero_a_millisecond_negatives_names_and_expressions_are_accepted() {
    let valid = [
        "0",
        "0x0",
        "1_000_000",
        "20_000_000",
        "-5",
        "-(5)",
        "NAPPING",
        "n",
        "5 * time.SECOND",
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

/// The program with the literal the message points at replaced by a reading of its hint, and
/// the `use` line the hint asks for.
fn applied(src: &str, reading: usize) -> String {
    let diags = dif::check_source(src);
    assert_eq!(diags.len(), 1, "{src}\n{diags:?}");
    let d = &diags[0];
    let hint = d.hint.as_deref().expect("a hint");
    let (readings, import) = hint.split_once("; add ").unwrap_or((hint, ""));
    let readings = readings.strip_prefix("write ").expect("a hint that writes");
    let (seconds, millis) = readings
        .split_once(" for seconds or ")
        .expect("two readings");
    let millis = millis
        .strip_suffix(" for milliseconds")
        .expect("two readings");
    let new = [seconds, millis][reading];
    let old = seconds.split_once(" * ").expect("a product").0;
    let line = src
        .split('\n')
        .nth(d.pos.line as usize - 1)
        .expect("the line");
    let column = d.pos.col as usize - 1;
    assert!(line[column..].starts_with(old), "{line}");
    let fixed = format!("{}{new}{}", &line[..column], &line[column + old.len()..]);
    let mut lines: Vec<&str> = src.split('\n').collect();
    lines[d.pos.line as usize - 1] = &fixed;
    let uses = import.strip_suffix(" at the top of the file");
    format!(
        "{}{}",
        uses.map_or_else(String::new, |u| format!("{u}\n")),
        lines.join("\n")
    )
}

#[test]
fn both_readings_of_the_hint_compile() {
    let wrong = [
        "use std.time\n\nvoid main(): time.sleep(5)\n",
        "use std.time as t\n\nvoid main(): t.sleep((999_999))\n",
        "use std.process\n\nvoid main() {\n\tprint((process.Command{args: [\"true\"], limit: 0x5}).run())\n}\n",
        "use std.process as p\nuse std.time as t\n\nvoid main() {\n\tprint(p.Command{args: [\"true\"], limit: 5}.run())\n\tt.sleep(0)\n}\n",
        "use std.process\n\nconst int time = 1\n\nvoid main() {\n\tprint(process.Command{args: [\"true\"], limit: 5})\n\tprint(time)\n}\n",
        "use std.process\n\nvoid main() {\n\tint time = 1\n\tprint(process.Command{args: [\"true\"], limit: 5})\n\tprint(time)\n}\n",
        "use std.process\n\nstruct Jobs {\n\t[]process.Command all\n}\n\nvoid main() {\n\tJobs j = Jobs{all: [process.Command{args: [\"true\"]}]}\n\tj.all[0].limit = 5\n\tprint(j)\n}\n",
        "use std.time\n\nT nap[T](T x) {\n\ttime.sleep(5)\n\treturn x\n}\n\nvoid main() {\n\tprint(nap(1))\n\tprint(nap(\"a\"))\n}\n",
    ];
    for src in wrong {
        for reading in [0, 1] {
            let fixed = applied(src, reading);
            assert_eq!(dif::check_source(&fixed), [], "{fixed}");
        }
    }
}

#[test]
fn a_sleep_function_and_a_limit_field_of_the_program_are_accepted() {
    let src = "struct Command {\n\tint limit = 0\n}\n\nvoid sleep(int n): print(n)\n\n\
        void main() {\n\tsleep(5)\n\tCommand c = Command{limit: 5}\n\tc.limit = 5\n\tprint(c)\n}\n";
    assert_eq!(ids(src), [] as [&str; 0], "{src}");
}
