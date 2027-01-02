//! A program compiled in parts: it behaves like one compiled as one file, a small change touches
//! few parts, and `dif` leaves neither files nor C compilers behind, however it ends.

use std::collections::HashSet;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

mod dif_command;
mod in_parts;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("dif-parts-{}-{name}", std::process::id()));
        std::fs::create_dir_all(dir.join("tmp")).unwrap();
        Dir(dir)
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }

    /// `dif <args>` that compiles in `parts` with the C compiler `cc`.
    fn dif(&self, args: &[&str], parts: usize, cc: &Path) -> Command {
        let mut command = dif_command::dif();
        command
            .current_dir(&self.0)
            .args(args)
            .env("TMPDIR", self.0.join("tmp"))
            .env("DIF_PARTS", parts.to_string())
            .env("REAL_CC", compilers()[0])
            .env("CC", cc);
        command
    }

    /// An executable shell script that answers `--version`.
    fn compiler(&self, name: &str, text: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let start = "#!/bin/sh\n[ \"$1\" = --version ] && exit 0\n";
        let path = self.file(name, &format!("{start}{text}"));
        std::fs::set_permissions(&path, PermissionsExt::from_mode(0o755)).unwrap();
        path
    }

    fn left_over(&self) -> Vec<PathBuf> {
        let entries = std::fs::read_dir(self.0.join("tmp")).unwrap();
        entries.map(|e| e.unwrap().path()).collect()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn compilers() -> Vec<&'static str> {
    let works = |cc: &&str| Command::new(cc).arg("--version").output().is_ok();
    let (mut found, missing): (Vec<_>, Vec<_>) =
        ["gcc", "clang", "tcc"].into_iter().partition(works);
    eprintln!("not installed, skipped: {missing:?}");
    if std::env::var_os("DIF_SAN").is_some() {
        found.retain(|cc| *cc != "tcc"); // it has no sanitizers
    }
    assert!(!found.is_empty(), "gcc or clang is needed for these tests");
    found
}

fn code(src: &str, modules: &dif::Memory) -> dif::Code {
    let start = dif::Start::single("main.dif", src.as_bytes());
    dif::program_code(&start, modules).unwrap_or_else(|c| panic!("{c:#?}"))
}

fn split(src: &str, count: usize) -> Vec<String> {
    code(src, &dif::Memory::default()).parts(count)
}

/// Runs `src` in `count` parts: stdout, stderr, exit code.
fn run(cc: &str, src: &str, count: usize, dir: &Dir, flags: &[&str]) -> (String, String, i32) {
    let object = dir.0.join("dif_rt.o");
    if !object.exists() {
        in_parts::runtime(cc, flags, &dir.0);
    }
    let program = in_parts::build(cc, flags, &split(src, count), &object, &dir.0);
    let r = Command::new(program).current_dir(&dir.0).output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    let code = r.status.code().unwrap_or(-1);
    (text(&r.stdout), text(&r.stderr), code)
}

/// With `DIF_SAN=1` under AddressSanitizer and UBSan.
fn flags() -> &'static [&'static str] {
    if std::env::var_os("DIF_SAN").is_none() {
        return &["-O1", "-DDIF_QUICK_BUILD"];
    }
    &[
        "-O1",
        "-DDIF_QUICK_BUILD",
        "-fno-wrapv",
        "-fsanitize=address,undefined",
        "-fno-sanitize-recover=undefined",
    ]
}

fn ok_programs_in_parts(cc: &str) {
    let entries = std::fs::read_dir(Path::new(ROOT).join("tests/ok")).unwrap();
    let paths = entries.map(|e| e.unwrap().path());
    let programs: Vec<_> = paths
        .filter(|p| p.extension().is_some_and(|e| e == "dif"))
        .collect();
    assert!(programs.len() > 40, "{}", programs.len());
    let dir = Dir::new(&format!("ok-{cc}"));
    for file in programs {
        let src = std::fs::read_to_string(&file).unwrap();
        let want = std::fs::read_to_string(file.with_extension("out")).unwrap();
        let got = run(cc, &src, 3, &dir, flags());
        assert_eq!(got, (want, String::new(), 0), "{cc} {}", file.display());
    }
}

#[test]
fn every_valid_program_works_in_parts_with_the_first_compiler() {
    ok_programs_in_parts(compilers()[0]);
}

#[test]
fn every_valid_program_works_in_parts_with_the_second_compiler() {
    match compilers().get(1) {
        Some(cc) => ok_programs_in_parts(cc),
        None => eprintln!("only one C compiler found, skipped"),
    }
}

const FUNCTION_VALUES: &str = r#"enum Shape {
	Box(int side)
	Dot
}

const int LIMIT = 7

struct Rule {
	bool(int) check
	Shape(int) make
}

bool small(int x) {
	return x < LIMIT
}

bool large(int x) {
	return x >= LIMIT
}

Rule first() {
	return Rule{check: small, make: Shape.Box}
}

Rule second() {
	return Rule{check: small, make: Shape.Box}
}

Rule third() {
	return Rule{check: large, make: Shape.Box}
}

void main() {
	print(first() == second())
	print(first() == third())
	print(first())
	[]int xs = [3, 1, 2]
	xs.sort_by(int a, int b { return a > b })
	print(xs)
}
"#;

/// The wrapper of a named function exists once in the program, not once per part.
#[test]
fn function_values_from_different_parts_are_equal() {
    let parts = split(FUNCTION_VALUES, 16);
    let part_with = |text: &str| parts.iter().position(|c| c.contains(text)).unwrap();
    let makers = ["d_first", "d_second", "d_third"].map(|f| part_with(&format!("{f}(void) {{")));
    assert_eq!(HashSet::from(makers).len(), 3, "{makers:?}");
    let dir = Dir::new("values");
    let want = "true\nfalse\nRule{check: small, make: Shape.Box}\n[3, 2, 1]\n";
    let got = run(compilers()[0], FUNCTION_VALUES, 16, &dir, flags());
    assert_eq!(got, (want.into(), String::new(), 0));
}

/// The dense program of the benchmark with about `lines` lines.
fn generated(lines: usize, dir: &Dir) -> String {
    let file = dir.0.join("generated.dif");
    let r = Command::new("bash")
        .arg(format!("{ROOT}/bench/build_time.sh"))
        .args(["write", &lines.to_string()])
        .arg(&file)
        .env("DIF", dif_command::PATH)
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    std::fs::read_to_string(&file).unwrap()
}

#[test]
fn a_changed_function_body_changes_one_part() {
    let src = generated(900, &Dir::new("changed"));
    let body = "total += score % 100\n";
    assert!(src.contains(body), "the generated program looks different");
    let changed = src.replacen(body, "total += score % 101\n", 1);
    let (before, after) = (split(&src, 16), split(&changed, 16));
    assert_eq!((before.len(), after.len()), (16, 16));
    let differ = before.iter().zip(&after).filter(|(a, b)| a != b).count();
    assert_eq!(differ, 1);
}

/// In place of the comment in the first line, so that no other line moves.
#[test]
fn a_new_function_changes_one_part() {
    let src = generated(900, &Dir::new("new"));
    let comment = src.lines().next().unwrap();
    assert!(comment.starts_with("//"), "{comment}");
    let more = src.replacen(comment, "int extra(int x) { return x }", 1);
    let (before, after) = (split(&src, 16), split(&more, 16));
    let differ = before.iter().zip(&after).filter(|(a, b)| a != b).count();
    assert_eq!((after.len(), differ), (16, 1));
}

/// The largest part decides how long the user waits.
#[test]
fn no_part_is_much_larger_than_the_others() {
    let parts = split(&generated(3000, &Dir::new("balance")), 16);
    let runtime = parts[1].find("typedef struct d_").unwrap();
    let sizes: Vec<usize> = parts.iter().map(|c| c.len() - runtime).collect();
    let average = sizes.iter().sum::<usize>() / sizes.len();
    let largest = *sizes.iter().max().unwrap();
    assert!(
        largest * 4 < average * 5,
        "{largest} of {average}: {sizes:?}"
    );
}

#[test]
fn the_same_program_gives_the_same_parts_twice() {
    let src = generated(500, &Dir::new("twice"));
    assert_eq!(split(&src, 8), split(&src, 8));
}

#[test]
fn a_part_declares_only_what_its_functions_use() {
    let src = "struct Circle {\n\tint r\n}\n\nint area(Circle c) {\n\treturn c.r * c.r * 3\n}\n\nint twice(int x) {\n\treturn area(Circle{r: x}) * 2\n}\n\nint plain(int x) {\n\treturn x + 1\n}\n\nvoid main() {\n\tprint(twice(plain(1)))\n}\n";
    let parts = split(src, 64);
    let with = |text: &str| parts.iter().find(|c| c.contains(text)).unwrap();
    assert!(with("d_twice(int64_t d_x) {").contains("struct d_Circle {"));
    let plain = with("d_plain(int64_t d_x) {");
    assert!(!plain.contains("d_Circle") && !plain.contains("d_area"));
}

/// A called function, a method, a generic function and one that nobody calls.
const FUNCTIONS: &str = "struct Box {\n\tint side\n}\n\nint Box.area(): self.side * self.side\n\nT newest[T]([]T xs): xs[xs.len() - 1]\n\nint twice(int x): x * 2\n\nint unused(int x): x * 3\n\nvoid main() {\n\tprint(twice(Box{side: newest([2, 3])}.area()))\n}\n";

/// The lines that start a function of the program, without constants.
fn function_starts(c: &str) -> Vec<&str> {
    let own = ["_area(", "newest", "d_twice(", "d_unused(", "d_main("];
    let starts = c.lines().filter(|l| l.ends_with(") {"));
    let starts = starts.filter(|l| !l.starts_with(' ') && own.iter().any(|name| l.contains(name)));
    starts.collect()
}

/// The C compiler may reshape what no other file calls. `main` is different: see `linkage`.
#[test]
fn one_file_keeps_its_functions_to_itself_and_compiles_without_a_warning() {
    let whole = code(FUNCTIONS, &dif::Memory::default()).whole();
    let starts = function_starts(&whole);
    assert_eq!(starts.len(), 5, "{starts:?}");
    for start in starts {
        let is_main = start.contains("d_main(");
        assert_eq!(start.starts_with("static "), !is_main, "{start}");
    }
    let dir = Dir::new("static");
    let c_file = dir.file("main.c", &whole);
    for cc in compilers() {
        let r = Command::new(cc)
            .args(["-std=c11", "-O2", "-Wall", "-Wextra", "-Werror", "-c", "-o"])
            .arg(dir.0.join("main.o"))
            .arg(&c_file)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&r.stderr);
        assert!(r.status.success(), "{cc}: {said}");
    }
}

#[test]
fn parts_show_their_functions_to_each_other() {
    let parts = split(FUNCTIONS, 64);
    let starts: Vec<&str> = parts.iter().flat_map(|c| function_starts(c)).collect();
    assert_eq!(starts.len(), 5, "{starts:?}");
    assert!(!starts.iter().any(|s| s.contains("static")), "{starts:?}");
    let dir = Dir::new("visible");
    for cc in compilers() {
        let got = run(cc, FUNCTIONS, 64, &dir, flags());
        assert_eq!(got, ("18\n".into(), String::new(), 0), "{cc}");
    }
}

/// Positions of all files change with every line; only one part has to know them.
#[test]
fn only_the_first_part_knows_the_files_of_the_program() {
    let mut modules = dif::Memory::default();
    let shelf = "pub int pick([]int xs, int i) {\n\treturn xs[i]\n}\n";
    modules.0.insert("shelf.dif".into(), shelf.into());
    let main = "use shelf\n\nvoid main() {\n\tprint(shelf.pick([4, 5], 2))\n}\n";
    let parts = code(main, &modules).parts(16);
    assert!(parts.len() > 1);
    let knows: Vec<bool> = parts.iter().map(|c| c.contains("dif_files[]")).collect();
    assert!(knows[0] && !knows[1..].contains(&true), "{knows:?}");
}

#[test]
fn only_large_programs_are_compiled_in_parts() {
    let dir = Dir::new("threshold");
    dir.file("small.dif", SMALL);
    dir.file("large.dif", &generated(900, &dir));
    let wrapper = "echo \"$*\" >>calls\nexec \"$REAL_CC\" \"$@\"\n";
    let (cc, tcc) = (dir.compiler("cc", wrapper), dir.compiler("tcc", wrapper));
    let calls_of = |cc: &Path, command: &str, file: &str| {
        dir.file("calls", "");
        let mut dif = dir.dif(&[command, file], 1, cc);
        let r = dif.env_remove("DIF_PARTS").output().unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        let calls = std::fs::read_to_string(dir.0.join("calls")).unwrap();
        calls.lines().count()
    };
    assert_eq!(calls_of(&cc, "run", "small.dif"), 1);
    assert_eq!(calls_of(&cc, "build", "large.dif"), 1);
    if std::thread::available_parallelism().unwrap().get() > 1 {
        assert!(calls_of(&cc, "run", "large.dif") > 2);
    }
    // tcc is faster than the reading that parts repeat
    assert_eq!(calls_of(&tcc, "run", "large.dif"), 1);
}

/// One part each keeps all cores busy; more would only repeat work.
#[test]
fn many_large_test_files_stay_in_one_part_each() {
    let dir = Dir::new("many");
    let test = "\ntest \"x\" {\n\tassert(true)\n}\n";
    let src = generated(900, &dir) + test;
    std::fs::create_dir(dir.0.join("tests")).unwrap();
    let cores = std::thread::available_parallelism().unwrap().get();
    for k in 0..cores {
        // names of different lengths: the sizes differ by a few bytes
        dir.file(&format!("tests/{}.dif", "t".repeat(k + 1)), &src);
    }
    let cc = dir.compiler("cc", "echo \"$*\" >>calls\nexit 1\n");
    let mut dif = dir.dif(&["test", "tests"], 1, &cc);
    let r = dif.env_remove("DIF_PARTS").output().unwrap();
    assert_eq!(r.status.code(), Some(3));
    let calls = std::fs::read_to_string(dir.0.join("calls")).unwrap();
    assert_eq!(calls.lines().count(), 2 * cores, "{calls}");
    assert!(!calls.contains(" -c "), "{calls}");
}

const SMALL: &str = "int half(int x) {\n\treturn x / 2\n}\n\nint twice(int x) {\n\treturn x * 2\n}\n\nvoid main() {\n\tprint(half(twice(21)))\n}\n\ntest \"half\" {\n\tassert(half(4) == 2)\n}\n";

#[test]
fn several_failing_parts_give_one_error() {
    let dir = Dir::new("failing");
    dir.file("main.dif", SMALL);
    let cc = dir.compiler(
        "cc",
        "echo \"$*\" >>calls\necho 'no such thing' >&2\nexit 1\n",
    );
    for command in ["run", "test"] {
        dir.file("calls", "");
        let r = dir.dif(&[command, "main.dif"], 8, &cc).output().unwrap();
        let (out, err) = (r.stdout, String::from_utf8_lossy(&r.stderr));
        let calls = std::fs::read_to_string(dir.0.join("calls")).unwrap();
        let parts = calls.lines().filter(|c| c.contains(" -c ")).count();
        assert!(parts > 1, "{command}: {calls}");
        assert_eq!((out.len(), r.status.code()), (0, Some(3)), "{command}");
        assert_eq!(err.matches("internal error").count(), 1, "{err}");
        assert_eq!(err.matches("no such thing").count(), 1, "{err}");
        assert_eq!(dir.left_over(), [""; 0].map(PathBuf::from), "{command}");
    }
}

/// `$REAL_CC`, but parts or their linking fail: one file with the runtime follows.
#[test]
fn a_program_whose_parts_do_not_compile_or_link_is_compiled_as_one_file() {
    let dir = Dir::new("fallback");
    dir.file("main.dif", SMALL);
    for (name, bad) in [
        ("compile", "*\\ -c\\ *_1.c"),
        ("link", "*_1.o\\ *dif_rt.o*"),
    ] {
        let script = format!(
            "case \" $* \" in {bad}*) echo hit >>hits; exit 1 ;; esac\nexec \"$REAL_CC\" \"$@\"\n"
        );
        let cc = dir.compiler(name, &script);
        for (command, want) in [
            ("run", "21\n"),
            ("test", "test result: 1 passed, 0 failed\n"),
        ] {
            dir.file("hits", "");
            let r = dir.dif(&[command, "main.dif"], 2, &cc).output().unwrap();
            let hits = std::fs::read_to_string(dir.0.join("hits")).unwrap();
            assert_eq!(hits, "hit\n", "{name} {command}");
            let err = String::from_utf8_lossy(&r.stderr);
            assert_eq!(
                (String::from_utf8_lossy(&r.stdout), err),
                (want.into(), "".into())
            );
        }
    }
}

/// Every call notes how many run at that moment, itself included.
#[test]
fn never_more_c_compilers_than_cores() {
    let dir = Dir::new("limit");
    let cores = std::thread::available_parallelism().unwrap().get();
    std::fs::create_dir(dir.0.join("tests")).unwrap();
    std::fs::create_dir(dir.0.join("running")).unwrap();
    for k in 0..3 {
        dir.file(&format!("tests/t{k}.dif"), &generated(500, &dir));
        let path = dir.0.join(format!("tests/t{k}.dif"));
        let src = std::fs::read_to_string(&path).unwrap() + "\ntest \"x\" {\n\tassert(true)\n}\n";
        std::fs::write(path, src).unwrap();
    }
    let cc = dir.compiler(
        "cc",
        "touch running/$$\nls running | wc -l >>counts\nsleep 0.1\nrm running/$$\nexit 1\n",
    );
    let r = dir.dif(&["test", "tests"], cores, &cc).output().unwrap();
    assert_eq!(r.status.code(), Some(3));
    let counts = std::fs::read_to_string(dir.0.join("counts")).unwrap();
    let counts: Vec<usize> = counts.lines().map(|n| n.trim().parse().unwrap()).collect();
    assert!(counts.len() > 2 * cores, "{} calls", counts.len());
    let most = *counts.iter().max().unwrap();
    assert!(most <= cores, "{most} at the same time on {cores} cores");
}

/// A C compiler that starts another process, as gcc starts cc1; both note their PID and hang.
const HANGS: &str =
    "sleep 100 &\necho half >\"$TMPDIR/cc-half.s\"\necho $! >>pids\necho $$ >>pids\nwait\n";

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "waiting: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn pids(dir: &Dir) -> Vec<String> {
    let text = std::fs::read_to_string(dir.0.join("pids")).unwrap_or_default();
    text.lines().map(String::from).collect()
}

/// A process that has ended but was not waited for yet does not run.
fn runs(pid: &str) -> bool {
    let stat = Command::new("ps").args(["-o", "stat=", "-p", pid]).output();
    let stat = stat.unwrap().stdout;
    !stat.is_empty() && !stat.starts_with(b"Z")
}

fn send(signal: &str, child: &Child) {
    let kill = Command::new("kill")
        .args([signal, &child.id().to_string()])
        .status();
    assert!(kill.unwrap().success());
}

#[test]
fn a_signal_leaves_no_files_and_no_c_compilers() {
    for (signal, number) in [("-INT", 2), ("-TERM", 15), ("-HUP", 1)] {
        for (command, processes) in [("run", 4), ("test", 4), ("build", 2)] {
            let what = format!("{command} {signal}");
            let dir = Dir::new(&format!("signal{signal}-{command}"));
            dir.file("main.dif", SMALL);
            let cc = dir.compiler("cc", HANGS);
            let mut dif = dir.dif(&[command, "main.dif"], 2, &cc);
            dif.stdout(Stdio::piped()).stderr(Stdio::piped());
            let child = dif.spawn().unwrap();
            wait_until(&what, || pids(&dir).len() == processes);
            assert!(pids(&dir).iter().all(|p| runs(p)), "{what}");
            assert_eq!(dir.left_over().len(), 1, "{what}");
            send(signal, &child);
            let r = child.wait_with_output().unwrap();
            assert_eq!(r.status.signal(), Some(number), "{what}");
            assert_eq!((r.stdout.len(), r.stderr.len()), (0, 0), "{what}");
            assert_eq!(dir.left_over(), [""; 0].map(PathBuf::from), "{what}");
            wait_until(&what, || !pids(&dir).iter().any(|p| runs(p)));
        }
    }
}

#[test]
fn the_c_files_are_gone_while_the_program_runs() {
    let dir = Dir::new("running");
    dir.file("main.dif", "use std.io\n\nvoid!io.IoErr main() {\n\tprint(\"up\")\n\tfor str line in try io.lines() {\n\t\tprint(line)\n\t}\n}\n");
    let mut dif = dir.dif(&["run", "main.dif"], 2, Path::new(compilers()[0]));
    dif.stdin(Stdio::piped()).stdout(Stdio::piped());
    let child = dif.spawn().unwrap();
    let files = || -> Vec<_> {
        let folder = dir.left_over().pop();
        let entries = folder.and_then(|f| std::fs::read_dir(f).ok());
        entries
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name())
            .collect()
    };
    let is_there = |name: &str| files().iter().any(|f| f == name);
    wait_until("the program", || is_there("program") && !is_there("c"));
    let r = child.wait_with_output().unwrap();
    assert_eq!(
        (r.stdout.as_slice(), r.status.code()),
        (&b"up\n"[..], Some(0))
    );
    assert_eq!(dir.left_over(), [""; 0].map(PathBuf::from));
}

/// `nohup` and shells that start a job in the background let a program ignore signals.
#[test]
fn an_ignored_signal_stays_ignored() {
    let dir = Dir::new("ignored");
    dir.file("main.dif", SMALL);
    let cc = dir.compiler("cc", "echo x >>pids\nsleep 1\nexec \"$REAL_CC\" \"$@\"\n");
    let dif = dir.dif(&["run", "main.dif"], 2, &cc);
    let mut shell = Command::new("sh");
    shell
        .args(["-c", "trap '' HUP; exec \"$0\" run main.dif"])
        .arg(dif.get_program())
        .current_dir(&dir.0)
        .envs(dif.get_envs().filter_map(|(k, v)| Some((k, v?))))
        .stdout(Stdio::piped());
    let child = shell.spawn().unwrap();
    wait_until("the first part", || !pids(&dir).is_empty());
    send("-HUP", &child);
    let r = child.wait_with_output().unwrap();
    assert_eq!(
        (r.stdout.as_slice(), r.status.code()),
        (&b"21\n"[..], Some(0))
    );
}
