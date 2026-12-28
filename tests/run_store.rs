//! `dif run` starts an unchanged program without the C compiler, and never a wrong one.

use std::fs;
use std::io::Write;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

mod dif_command;

const HELLO: &str = "void main() {\n\tprint(\"hello\")\n}\n";
/// Up to its first line of input it waits.
const ECHO: &str = "use std.io\n\nvoid!io.IoErr main() {\n\tprint(\"up\")\n\tfor str line in try io.lines() {\n\t\tprint(line)\n\t}\n}\n";

/// A folder with programs, a store and a C compiler that counts its calls.
struct Dir {
    path: PathBuf,
    base: PathBuf,
}

impl Dir {
    fn new() -> Dir {
        let dir = Dir {
            path: dif_command::new_cache_folder(),
            base: dif_command::new_cache_folder(),
        };
        fs::create_dir(dir.path.join("tmp")).unwrap();
        dir.file("main.dif", HELLO);
        dir.compiler("cc");
        dir
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.path.join(name);
        fs::write(&path, text).unwrap();
        path
    }

    fn script(&self, name: &str, text: &str) -> PathBuf {
        let new = self.file("new-script", &format!("#!/bin/sh\n{text}\n"));
        set_mode(&new, 0o755);
        let path = self.path.join(name);
        fs::rename(new, &path).unwrap();
        path
    }

    fn compiler(&self, name: &str) -> PathBuf {
        let calls = self.path.join("calls");
        let real = real_compiler();
        self.script(
            name,
            &format!(
                "echo \"$*\" >>{}\nexec {} \"$@\"",
                calls.display(),
                real.display()
            ),
        )
    }

    fn dif(&self, args: &[&str]) -> Command {
        let mut dif = dif_command::dif();
        dif.current_dir(&self.path)
            .args(args)
            .env("XDG_CACHE_HOME", &self.base)
            .env("TMPDIR", self.path.join("tmp"))
            .env("CC", self.path.join("cc"));
        dif
    }

    fn run(&self) -> Command {
        self.dif(&["run", "main.dif"])
    }

    fn store(&self) -> PathBuf {
        self.base.join("dif")
    }

    fn entries(&self) -> Vec<PathBuf> {
        fs::read_dir(self.store())
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect()
    }

    /// The only entry.
    fn entry(&self) -> PathBuf {
        let entries = self.entries();
        assert_eq!(entries.len(), 1, "{entries:?}");
        entries[0].clone()
    }

    fn calls(&self) -> usize {
        fs::read_to_string(self.path.join("calls")).map_or(0, |calls| calls.lines().count())
    }

    /// Runs `command`, which prints `want` and ends well; whether it called the C compiler.
    #[track_caller]
    fn compiles(&self, command: &mut Command, want: &str) -> bool {
        let before = self.calls();
        let out = command.output().unwrap();
        assert_eq!(told(&out), (want.into(), String::new(), Some(0)));
        self.calls() > before
    }

    /// The program is in the store after this.
    #[track_caller]
    fn fill(&self) {
        assert!(self.compiles(&mut self.run(), "hello\n"));
        assert!(!self.compiles(&mut self.run(), "hello\n"));
    }
}

fn real_compiler() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap();
    let mut files = std::env::split_paths(&path).flat_map(|p| [p.join("gcc"), p.join("clang")]);
    files
        .find(|f| f.exists())
        .expect("gcc or clang is needed for these tests")
}

fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn told(out: &Output) -> (String, String, Option<i32>) {
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (text(&out.stdout), text(&out.stderr), out.status.code())
}

/// Starts `ECHO` and waits until it runs.
fn start_echo(dir: &Dir) -> Child {
    let mut run = dir.run();
    let mut child = run
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut up = [0; 3];
    std::io::Read::read_exact(child.stdout.as_mut().unwrap(), &mut up).unwrap();
    assert_eq!(&up, b"up\n");
    child
}

#[test]
fn a_program_from_the_store_behaves_like_the_compiled_one() {
    let dir = Dir::new();
    dir.file("main.dif", "use std.io\nuse std.os\n\nvoid!io.IoErr main() {\n\t[]str args = os.args()\n\tprint(args)\n\tstr own = try io.read_file(\"/proc/self/cmdline\")\n\tprint(own.contains(\"/program\"))\n\tfor str line in try io.lines() {\n\t\tio.eprint(line)\n\t}\n\tprint(args[7])\n}\n");
    let run = |args: &[&str]| {
        let mut run = dir.run();
        let child = run.args(args).stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = child.stderr(Stdio::piped()).spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"one\ntwo\n")
            .unwrap();
        told(&child.wait_with_output().unwrap())
    };
    let first = run(&["-x", "a b"]);
    let calls = dir.calls();
    let second = run(&["-x", "a b"]);
    assert_eq!(dir.calls(), calls);
    assert_eq!(first, second);
    let (out, err, code) = second;
    assert!(out.starts_with("[\"-x\", \"a b\"]\ntrue\n"), "{out}{err}");
    let panic = "one\ntwo\npanic: index 7 out of bounds for length 2 (main.dif:12:12)\n";
    assert_eq!((err.as_str(), code), (panic, Some(2)));
    assert!(run(&[]).0.starts_with("[]\n"));
    assert_eq!(dir.calls(), calls);
}

#[test]
fn a_changed_module_is_compiled() {
    let dir = Dir::new();
    dir.file(
        "main.dif",
        "use word\n\nvoid main() {\n\tprint(word.text())\n}\n",
    );
    let word = |text: &str| {
        dir.file(
            "word.dif",
            &format!("pub str text() {{\n\treturn \"{text}\"\n}}\n"),
        )
    };
    word("old");
    assert!(dir.compiles(&mut dir.run(), "old\n"));
    word("new");
    assert!(dir.compiles(&mut dir.run(), "new\n"));
    word("old");
    assert!(!dir.compiles(&mut dir.run(), "old\n"));
}

#[test]
fn a_renamed_program_names_its_new_file_in_a_panic() {
    let dir = Dir::new();
    let program = "void main() {\n\t[]int xs = [1]\n\tint i = 3\n\tprint(xs[i])\n}\n";
    for name in ["a.dif", "b.dif", "a.dif"] {
        dir.file(name, program);
        let out = dir.dif(&["run", name]).output().unwrap();
        let want = format!("panic: index 3 out of bounds for length 1 ({name}:4:10)\n");
        assert_eq!(told(&out), (String::new(), want, Some(2)));
    }
    assert_eq!(dir.entries().len(), 2);
}

#[test]
fn another_compiler_compiles_again() {
    let dir = Dir::new();
    dir.fill();
    let other = dir.compiler("other-cc");
    assert!(dir.compiles(dir.run().env("CC", &other), "hello\n"));
    assert!(!dir.compiles(dir.run().env("CC", &other), "hello\n"));
    assert!(!dir.compiles(&mut dir.run(), "hello\n"));
}

/// Same path, same size, same time of the last change: once a new file, once written over.
#[test]
fn a_compiler_replaced_behind_its_path_compiles_again() {
    let dir = Dir::new();
    let cc = dir.path.join("cc");
    let written_over = || fs::write(&cc, fs::read(&cc).unwrap()).unwrap();
    let renamed = || drop(dir.compiler("cc"));
    for replace in [&renamed as &dyn Fn(), &written_over] {
        dir.fill();
        let before = fs::metadata(&cc).unwrap();
        replace();
        let file = fs::File::options().write(true).open(&cc).unwrap();
        file.set_modified(before.modified().unwrap()).unwrap();
        drop(file);
        let after = fs::metadata(&cc).unwrap();
        assert_eq!(before.len(), after.len());
        assert_eq!(before.modified().unwrap(), after.modified().unwrap());
        assert!(dir.compiles(&mut dir.run(), "hello\n"));
        fs::remove_dir_all(dir.store()).unwrap();
    }
}

/// `cc` is a script and stays the same; it calls a compiler that says where it is.
#[test]
fn a_new_version_behind_a_wrapper_script_compiles_again() {
    let dir = Dir::new();
    let real = dir.compiler("real");
    let version = |number: u8| {
        let says = format!(
            "[ \"$1\" != --version ] || echo \"version {number} in {}\"",
            real.display()
        );
        let calls = dir.compiler("counting");
        dir.script("real", &format!("{says}\nexec {} \"$@\"", calls.display()));
    };
    version(1);
    dir.script("cc", &format!("exec {} \"$@\"", real.display()));
    dir.fill();
    version(2);
    dir.fill();
}

#[test]
fn a_compiler_that_names_no_files_is_asked_every_time() {
    let dir = Dir::new();
    let counting = dir.compiler("counting");
    dir.script(
        "cc",
        &format!(
            "[ \"$1\" = --version ] && exit 0\nexec {} \"$@\"",
            counting.display()
        ),
    );
    for _ in 0..2 {
        assert!(dir.compiles(&mut dir.run(), "hello\n"));
    }
    assert_eq!(dir.entries(), [""; 0].map(PathBuf::from));
}

#[test]
fn only_variables_for_the_compiler_compile_again() {
    let dir = Dir::new();
    dir.fill();
    let include = dir.path.join("include");
    fs::create_dir(&include).unwrap();
    assert!(dir.compiles(dir.run().env("CPATH", &include), "hello\n"));
    assert!(!dir.compiles(dir.run().env("CPATH", &include), "hello\n"));
    assert!(!dir.compiles(dir.run().env("EDITOR", "vi"), "hello\n"));
}

/// Its version stays the same.
#[test]
fn a_rebuilt_dif_compiles_again() {
    let dir = Dir::new();
    let own = dir.path.join("dif");
    let run = || {
        let mut run = Command::new(&own);
        run.args(["run", "main.dif"]).current_dir(&dir.path);
        run.envs(dir.run().get_envs().filter_map(|(k, v)| Some((k, v?))));
        run
    };
    for _ in 0..2 {
        let new = dir.path.join("dif-new");
        fs::copy(dif_command::PATH, &new).unwrap();
        fs::rename(&new, &own).unwrap();
        assert!(dir.compiles(&mut run(), "hello\n"));
        assert!(!dir.compiles(&mut run(), "hello\n"));
    }
}

#[test]
fn many_runs_at_the_same_time_are_all_right() {
    let dir = Dir::new();
    let start = || {
        dir.run()
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    for _ in 0..3 {
        let runs: Vec<Child> = (0..6).map(|_| start()).collect();
        for run in runs {
            let out = run.wait_with_output().unwrap();
            assert_eq!(told(&out), ("hello\n".into(), String::new(), Some(0)));
        }
    }
    dir.entry();
    assert!(!dir.compiles(&mut dir.run(), "hello\n"));
}

#[test]
fn a_running_program_does_not_need_its_entry() {
    let dir = Dir::new();
    dir.file("main.dif", ECHO);
    let first = start_echo(&dir);
    let end = Instant::now() + Duration::from_secs(20);
    while !dir.store().exists() || dir.entries().iter().all(|e| e.extension().is_some()) {
        assert!(Instant::now() < end, "no entry while the program runs");
        std::thread::sleep(Duration::from_millis(5));
    }
    let calls = dir.calls();
    let second = start_echo(&dir);
    assert_eq!(dir.calls(), calls);
    fs::remove_dir_all(dir.store()).unwrap();
    for mut child in [first, second] {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"still here\n")
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert_eq!(told(&out), ("still here\n".into(), String::new(), Some(0)));
    }
}

#[test]
fn a_signal_ends_a_program_from_the_store_without_leftovers() {
    let dir = Dir::new();
    dir.file("main.dif", ECHO);
    drop(start_echo(&dir).wait_with_output().unwrap());
    let calls = dir.calls();
    let child = start_echo(&dir);
    let kill = Command::new("kill").arg(child.id().to_string()).status();
    assert!(kill.unwrap().success());
    let out = child.wait_with_output().unwrap();
    let signal = std::os::unix::process::ExitStatusExt::signal(&out.status);
    assert_eq!((signal, dir.calls()), (Some(15), calls));
    assert_eq!(fs::read_dir(dir.path.join("tmp")).unwrap().count(), 0);
}

#[test]
fn a_damaged_entry_is_replaced() {
    let dir = Dir::new();
    dir.fill();
    let whole = fs::read(dir.entry()).unwrap();
    let mut flipped = whole.clone();
    flipped[whole.len() / 9] ^= 1;
    for damaged in [
        &whole[..whole.len() / 2],
        &flipped,
        b"",
        b"#!/bin/sh\necho wrong\n",
    ] {
        fs::write(dir.entry(), damaged).unwrap();
        dir.fill();
    }
    set_mode(&dir.entry(), 0o000);
    dir.fill();
}

#[test]
fn a_folder_in_place_of_an_entry_does_no_harm() {
    let dir = Dir::new();
    dir.fill();
    let entry = dir.entry();
    fs::remove_file(&entry).unwrap();
    fs::create_dir_all(entry.join("full")).unwrap();
    assert!(dir.compiles(&mut dir.run(), "hello\n"));
    assert_eq!(dir.entry(), entry);
}

#[test]
fn what_others_can_write_is_not_started() {
    let dir = Dir::new();
    dir.fill();
    set_mode(&dir.entry(), 0o620);
    dir.fill();
    for mode in [0o720, 0o702] {
        set_mode(&dir.store(), mode);
        assert!(dir.compiles(&mut dir.run(), "hello\n"), "{mode:o}");
    }
    set_mode(&dir.store(), 0o755);
    assert!(!dir.compiles(&mut dir.run(), "hello\n"));
}

#[test]
fn links_are_neither_read_nor_written_through() {
    let dir = Dir::new();
    dir.fill();
    let (entry, elsewhere) = (dir.entry(), dir.path.join("elsewhere"));
    fs::rename(&entry, &elsewhere).unwrap();
    symlink(&elsewhere, &entry).unwrap();
    let before = fs::read(&elsewhere).unwrap();
    let time = fs::metadata(&elsewhere).unwrap().modified().unwrap();
    dir.fill();
    assert!(fs::symlink_metadata(&entry).unwrap().is_file());
    assert_eq!(fs::read(&elsewhere).unwrap(), before);
    assert_eq!(fs::metadata(&elsewhere).unwrap().modified().unwrap(), time);

    let target = dir.path.join("target");
    fs::rename(dir.store(), &target).unwrap();
    symlink(&target, dir.store()).unwrap();
    assert!(dir.compiles(&mut dir.run(), "hello\n"));
    fs::remove_file(target.join(entry.file_name().unwrap())).unwrap();
    assert!(dir.compiles(&mut dir.run(), "hello\n"));
    assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
}

#[test]
fn the_new_folders_are_only_for_the_user() {
    let dir = Dir::new();
    let base = dir.path.join("new");
    assert!(dir.compiles(dir.run().env("XDG_CACHE_HOME", &base), "hello\n"));
    for folder in [&base, &base.join("dif")] {
        assert_eq!(
            fs::metadata(folder).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }
}

#[test]
fn without_a_usable_folder_the_program_runs_as_before() {
    let dir = Dir::new();
    let (closed, file) = (dir.path.join("closed"), dir.file("file", ""));
    fs::create_dir(&closed).unwrap();
    set_mode(&closed, 0o555);
    for base in [&closed, &file, &dir.path.join("no/such/folder")] {
        for _ in 0..2 {
            let mut run = dir.run();
            assert!(
                dir.compiles(run.env("XDG_CACHE_HOME", base), "hello\n"),
                "{base:?}"
            );
        }
    }
    let missing = dir.path.join("no-home");
    for home in [None, Some(&missing)] {
        let mut run = dir.run();
        run.env_remove("XDG_CACHE_HOME").env_remove("HOME");
        run.envs(home.map(|home| ("HOME", home)));
        assert!(dir.compiles(&mut run, "hello\n"));
    }
    assert!(!missing.exists());
}

#[test]
fn a_store_that_is_only_readable_still_serves() {
    let dir = Dir::new();
    dir.fill();
    set_mode(&dir.store(), 0o500);
    assert!(!dir.compiles(&mut dir.run(), "hello\n"));
    dir.file("main.dif", &HELLO.replace("hello", "other"));
    assert!(dir.compiles(&mut dir.run(), "other\n"));
    dir.entry();
    set_mode(&dir.store(), 0o700);
}

#[test]
fn a_relative_cache_folder_does_not_count() {
    let dir = Dir::new();
    let home = dir.path.join("home");
    fs::create_dir(&home).unwrap();
    let run = || {
        let mut run = dir.run();
        run.env("XDG_CACHE_HOME", "relative").env("HOME", &home);
        run
    };
    assert!(dir.compiles(&mut run(), "hello\n"));
    assert!(!dir.compiles(&mut run(), "hello\n"));
    assert!(home.join(".cache/dif").exists() && !dir.path.join("relative").exists());
}

#[test]
fn the_other_commands_do_not_use_the_store() {
    let dir = Dir::new();
    dir.file(
        "main.dif",
        &format!("{HELLO}\ntest \"t\" {{\n\texpect(true)\n}}\n"),
    );
    let others: [&[&str]; 5] = [
        &["build", "main.dif", "-o", "out"],
        &["test", "main.dif"],
        &["check", "main.dif"],
        &["fix", "main.dif"],
        &["fmt", "main.dif"],
    ];
    let all = || {
        for args in others {
            let out = dir.dif(args).output().unwrap();
            assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
        }
    };
    all();
    assert!(!dir.store().exists());
    dir.fill();
    let entry = dir.entry();
    let time = fs::metadata(&entry).unwrap().modified().unwrap();
    let calls = dir.calls();
    all();
    assert!(dir.calls() >= calls + 4, "build and test ask and compile");
    assert_eq!(fs::metadata(dir.entry()).unwrap().modified().unwrap(), time);
}

/// `dif_command` gives each call a store of its own.
#[test]
fn only_the_helper_of_the_tests_knows_where_dif_is() {
    let variable = ["CARGO_BIN_EXE", "_dif"].concat();
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let files = fs::read_dir(tests).unwrap().map(|e| e.unwrap().path());
    for file in files.filter(|f| f.extension().is_some_and(|e| e == "rs")) {
        let text = fs::read_to_string(&file).unwrap();
        assert!(
            !text.contains(&variable),
            "{file:?}: use dif_command::dif()"
        );
    }
}
