//! The temporary folder of `dif` is always a new one and only for the user; what already has its
//! name stays as it is.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};

mod dif_command;

/// Up to the end of its input it waits.
const PROGRAM: &str = "use std.io\n\nvoid!io.IoErr main() {\n\tprint(\"up\")\n\tfor str line in try io.lines() {\n\t\tprint(line)\n\t}\n}\n\ntest \"t\" {\n\texpect(true)\n}\n";
const TEST: (&str, &str) = ("test main.dif", "test result: 1 passed, 0 failed\n");
const COMMANDS: [(&str, &str); 3] = [
    ("run main.dif", "up\n"),
    ("build main.dif -o out", ""),
    TEST,
];

struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        let dir = Dir(dif_command::new_cache_folder());
        fs::create_dir(dir.0.join("tmp")).unwrap();
        fs::write(dir.0.join("main.dif"), PROGRAM).unwrap();
        dir
    }

    /// In `script` stands `$DIF` for `dif`; after an `exec` it has the process number `$$`.
    fn shell(&self, script: &str) -> Command {
        let dif = dif_command::dif();
        let mut shell = Command::new("sh");
        shell
            .args(["-c", script])
            .current_dir(&self.0)
            .envs(dif.get_envs().filter_map(|(k, v)| Some((k, v?))))
            .env("DIF", dif_command::PATH)
            .env("TMPDIR", self.0.join("tmp"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        shell
    }

    /// A C compiler that runs `script` first, except when it is only asked for its version.
    fn compiler(&self, script: &str) -> PathBuf {
        let path = self.0.join("cc");
        let text =
            format!("#!/bin/sh\n[ \"$1\" = --version ] || {{ {script}; }}\nexec gcc \"$@\"\n");
        fs::write(&path, text).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn temporary_files(&self) -> usize {
        fs::read_dir(self.0.join("tmp")).unwrap().count()
    }
}

fn told(out: &Output) -> (String, String, Option<i32>) {
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (text(&out.stdout), text(&out.stderr), out.status.code())
}

/// What somebody else can put at the name `$N`, which `dif` tries first.
const TAKEN: [&str; 5] = [
    "mkdir -m 777 $N && echo mine >$N/program",
    "echo mine >$N",
    "ln -s ../nowhere $N",
    "mkdir target && echo mine >target/program && ln -s ../target $N",
    "echo mine >target && ln -s ../target $N",
];
/// Kinds, modes, sizes, times and content.
const STATE: &str =
    "ls -lR --time-style=full-iso tmp target nowhere 2>&1; cat tmp/*/* tmp/* target 2>&1";

#[test]
fn what_already_has_the_name_is_neither_used_nor_changed() {
    for taken in TAKEN {
        for (command, want) in COMMANDS {
            let dir = Dir::new();
            let script = format!(
                "N=tmp/dif-$$; {taken} || exit 9; {{ {STATE}; }} >before; exec \"$DIF\" {command}"
            );
            let out = dir.shell(&script).output().unwrap();
            let case = format!("{taken}: {command}");
            assert_eq!(told(&out), (want.into(), "".into(), Some(0)), "{case}");
            let after = told(&dir.shell(STATE).output().unwrap()).0;
            assert_eq!(
                fs::read_to_string(dir.0.join("before")).unwrap(),
                after,
                "{case}"
            );
            assert_eq!(dir.temporary_files(), 1, "{case}");
        }
    }
}

#[test]
fn the_folder_is_only_for_the_user_whatever_the_umask() {
    let usual = ["000", "022"].map(|umask| COMMANDS.map(|command| (umask, command)));
    // with these `dif` cannot use the files it makes itself
    let strict = ["277", "777"].map(|umask| (umask, TEST));
    for (umask, (command, _)) in usual.into_iter().flatten().chain(strict) {
        let dir = Dir::new();
        let cc = dir.compiler("[ -z \"$TMPDIR\" ] || stat -c %a \"$TMPDIR\" >&3");
        // before `dif` has a folder it asks the compiler with the user's `$TMPDIR`
        fs::set_permissions(dir.0.join("tmp"), fs::Permissions::from_mode(0o755)).unwrap();
        let script = format!("exec 3>modes; umask {umask}; exec \"$DIF\" {command}");
        dir.shell(&script).env("CC", cc).output().unwrap();
        let modes = fs::read_to_string(dir.0.join("modes")).unwrap();
        let own: Vec<&str> = modes.lines().filter(|m| *m != "755").collect();
        assert!(
            !own.is_empty() && own.iter().all(|m| *m == "700"),
            "{umask} {command}: {modes}"
        );
        assert_eq!(dir.temporary_files(), 0, "{umask} {command}");
    }
}

/// Waits until the program is up, sends `signal` to `dif` and returns the one that ended it.
fn end_by(signal: &str, mut dif: Child) -> Option<i32> {
    let mut up = [0; 3];
    std::io::Read::read_exact(dif.stdout.as_mut().unwrap(), &mut up).unwrap();
    assert_eq!(&up, b"up\n");
    let mut kill = Command::new("kill");
    assert!(kill
        .args([signal, &dif.id().to_string()])
        .status()
        .unwrap()
        .success());
    std::os::unix::process::ExitStatusExt::signal(&dif.wait().unwrap())
}

#[test]
fn a_signal_removes_the_own_folder_and_no_other() {
    for (signal, number) in [("-INT", 2), ("-TERM", 15)] {
        let dir = Dir::new();
        let script = "N=tmp/dif-$$; mkdir $N && echo mine >$N/program; exec \"$DIF\" run main.dif";
        let dif = dir.shell(script).stdin(Stdio::piped()).spawn().unwrap();
        assert_eq!(end_by(signal, dif), Some(number));
        assert_eq!(dir.temporary_files(), 1, "{signal}");
        let left = told(&dir.shell("cat tmp/*/program").output().unwrap()).0;
        assert_eq!(left, "mine\n", "{signal}");
    }
}

/// Its name is random if the first one is taken.
#[test]
fn a_message_of_the_c_compiler_does_not_name_the_folder() {
    for (command, _) in COMMANDS {
        let dir = Dir::new();
        let cc = dir.compiler("echo \"$TMPDIR/main.c:1: bad\" >&2; exit 1");
        let script = format!("mkdir tmp/dif-$$; exec \"$DIF\" {command}");
        let (_, err, code) = told(&dir.shell(&script).env("CC", cc).output().unwrap());
        assert_eq!(code, Some(3), "{err}");
        assert!(
            err.contains("\nmain.c:1: bad\n") && !err.contains("dif-"),
            "{err}"
        );
    }
}
