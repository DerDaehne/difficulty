//! `std.time`, `std.random` and `std.math` (spec §4.6b to §4.6d) where a golden test cannot look:
//! aborts, messages, the examples. The waits have lower bounds only.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

mod dif_command;

fn run(name: &str, src: &str, args: &[&str]) -> (String, String, Option<i32>) {
    let dir = dif_command::new_cache_folder();
    let file = dir.join(name);
    std::fs::write(&file, src).unwrap();
    let mut dif = dif_command::dif();
    let out = dif.arg("run").arg(name).args(args).current_dir(&dir);
    let out = out.output().unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (text(&out.stdout), text(&out.stderr), out.status.code())
}

fn example(name: &str, args: &[&str]) -> String {
    let path = format!("{}/examples/{name}.dif", env!("CARGO_MANIFEST_DIR"));
    let src = std::fs::read_to_string(path).unwrap();
    let (out, err, code) = run("main.dif", &src, args);
    assert_eq!((err.as_str(), code), ("", Some(0)), "{name}");
    out
}

fn diags(uses: &str, body: &str) -> Vec<String> {
    let src = format!("{uses}\n\nvoid main() {{\n\t{body}\n}}\n");
    let line = |d: &dif::diag::Diag| {
        let hint = d.hint.as_ref().map_or(String::new(), |h| format!(" | {h}"));
        format!("{}:{} {} {}{hint}", d.pos.line, d.pos.col, d.code, d.msg)
    };
    dif::check_source(&src).iter().map(line).collect()
}

#[test]
fn a_wrong_number_stops_the_program_at_the_call() {
    let dice = "use std.random\n\nvoid main() {\n\trandom.Source r = random.seeded(1)\n\tprint(r.between(6, 1))\n}\n";
    let nap = "use std.time\n\nvoid nap(int n): time.sleep(n)\n\nvoid main(): nap(-1)\n";
    for (src, panic) in [
        (dice, "between: 6 is greater than 1 (main.dif:5:10)"),
        (nap, "sleep: -1 nanoseconds is less than 0 (main.dif:3:18)"),
    ] {
        let want = (String::new(), format!("panic: {panic}\n"), Some(2));
        assert_eq!(run("main.dif", src, &[]), want);
    }
}

#[test]
fn what_was_printed_shows_before_a_wait() {
    let dir = dif_command::new_cache_folder();
    let src = "use std.time\n\nvoid main() {\n\tprint(\"first\")\n\ttime.sleep(time.HOUR)\n}\n";
    std::fs::write(dir.join("main.dif"), src).unwrap();
    let build = ["build", "main.dif", "-o", "main"];
    let mut dif = dif_command::dif();
    assert!(dif
        .args(build)
        .current_dir(&dir)
        .status()
        .unwrap()
        .success());
    let mut program = Command::new(dir.join("main"));
    let mut child = program.stdout(Stdio::piped()).spawn().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let reader = thread::spawn(move || {
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        line
    });
    let end = Instant::now() + Duration::from_secs(20);
    while !reader.is_finished() && Instant::now() < end {
        thread::sleep(Duration::from_millis(10));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(reader.join().unwrap(), "first\n");
}

#[test]
fn messages_name_the_modules() {
    let missing = |m: &str, at: u32| {
        format!("4:{at} R16 `{m}` is not imported | add use std.{m} at the top of the file")
    };
    let io = "use std.io";
    assert_eq!(diags(io, "print(math.PI)")[0], missing("math", 8));
    assert_eq!(diags(io, "time.sleep(1)")[0], missing("time", 2));
    let source = "?random.Source r = none\n\tprint(r)";
    assert_eq!(diags(io, source)[0], missing("random", 2));
    let inner = "4:6 R4 `random` has no function `unsigned`";
    assert_eq!(diags("use std.random", "_ = random.unsigned(1)"), [inner]);
    for name in [
        "time_now",
        "time_ticks",
        "time_sleep",
        "random_seed",
        "panic",
    ] {
        let want = format!("4:6 R4 `os` has no function `{name}`");
        assert_eq!(diags("use std.os", &format!("_ = os.{name}()")), [want]);
    }
    let log = "4:8 R4 `f64` has no method `log` | did you mean ln, log2 or log10?";
    assert_eq!(diags(io, "print((2.0).log())")[0], log);
}

#[test]
fn the_names_of_the_modules_are_free_without_a_use_line() {
    let body = "str time = \"abc\"\n\tf64 math = 0\n\tint random = time.len()\n\tprint(\"{time} {math.cos()} {random}\")";
    let src = format!("void main() {{\n\t{body}\n}}\n");
    let want = ("abc 1 3\n".to_string(), String::new(), Some(0));
    assert_eq!(run("main.dif", &src, &[]), want);
}

// The counts come from another program, with the published C code of SplitMix64.
const DICE: &str = "\
\x202   91 ####\n\
\x203  199 #########\n\
\x204  292 ##############\n\
\x205  389 ###################\n\
\x206  513 #########################\n\
\x207  612 ##############################\n\
\x208  525 ##########################\n\
\x209  396 ###################\n\
10  307 ###############\n\
11  182 #########\n\
12   94 ####\n\
next round: Cleo, Bo, Dan, Ada\n";

#[test]
fn the_dice_fall_as_the_seed_says() {
    assert_eq!(example("dice", &["42"]), DICE);
    assert_eq!(example("dice", &[]).lines().count(), 12);
}

#[test]
fn the_metronome_keeps_its_pace() {
    let start = Instant::now();
    let beats = example("metronome", &["5", "3000"]);
    assert_eq!(beats, "TICK\ntick\ntick\ntick\nTICK\n");
    assert!(start.elapsed() >= Duration::from_millis(80));
}

#[test]
fn when_translates_dates_and_seconds() {
    let args = ["1798740309", "2026-12-31", "1969-12-31", "2023-02-29", "x"];
    let want = "\
1798740309: 2026-12-31T18:05:09Z
2026-12-31: 1798675200
1969-12-31: -86400
2023-02-29: no date and no number of seconds
x: no date and no number of seconds
";
    assert_eq!(example("when", &args), want);
    assert_eq!(example("when", &[]).lines().count(), 1);
}
