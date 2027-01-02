//! When the text of `io.write` leaves the program (spec §4.6): at a pipe or a file as late as
//! that of `print`. `terminal.rs` has the terminal.

use std::process::Stdio;

mod dif_command;

/// Runs `body` with stdout going to the file `out`, which `size()` measures, and one line on
/// stdin. Gives that file, stderr and the exit code.
fn run(body: &str) -> (String, String, Option<i32>) {
    let dir = dif_command::new_cache_folder();
    let size = "int size() {\n\tswitch fs.info(\"out\") {\n\tcase ok found: return found.size\n\tcase err _: return -1\n\t}\n}\n";
    let src = format!("use std.fs\nuse std.io\nuse std.os\nuse std.time\n\n{size}\nvoid|io.IoErr main() {{\n\tio.write(\"ä> \")\n{body}}}\n");
    std::fs::write(dir.join("main.dif"), src).unwrap();
    std::fs::write(dir.join("in"), "line\n").unwrap();
    let open = |name: &str| std::fs::File::open(dir.join(name)).unwrap();
    let shown = std::fs::File::create(dir.join("out")).unwrap();
    let mut dif = dif_command::dif();
    let program = dif.args(["run", "main.dif"]).current_dir(&dir);
    let program = program.stdin(open("in")).stdout(shown);
    let out = program.stderr(Stdio::piped()).output().unwrap();
    let shown = std::fs::read_to_string(dir.join("out")).unwrap();
    let err = String::from_utf8(out.stderr).unwrap();
    (shown, err, out.status.code())
}

#[test]
fn a_file_gets_the_text_before_a_read_and_a_wait_but_not_at_once() {
    for (wait, name) in [
        ("_ = io.read_line()", "read_line"),
        ("for str _ in try io.lines(): break", "lines"),
        ("time.sleep(1_000_000)", "sleep"),
    ] {
        let body =
            format!("\tint before = size()\n\t{wait}\n\tio.eprint(\"{{before}} {{size()}}\")\n");
        let want = ("ä> ".to_string(), "0 4\n".to_string(), Some(0));
        assert_eq!(run(&body), want, "{name}");
    }
}

#[test]
fn a_file_gets_the_text_at_every_end_of_the_program() {
    let shown = "ä> ".to_string();
    let panic = "panic: index 3 out of bounds for length 0 (main.dif:16:10)\n".to_string();
    let abort = run("\t[]int xs = []\n\tprint(xs[3])\n");
    assert_eq!(abort, (shown.clone(), panic, Some(2)));
    assert_eq!(
        run("\tos.exit(4)\n"),
        (shown.clone(), String::new(), Some(4))
    );
    assert_eq!(run(""), (shown, String::new(), Some(0)));
}
