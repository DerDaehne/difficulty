//! After a small change `dif run` compiles only the parts of a large program whose C changed, and
//! the program is the same as one compiled from nothing.

use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

mod changing_program;
mod dif_command;

use changing_program::Program;

/// As in `src/c_compiler.rs`.
const ROOM: usize = 32_000;

/// A folder with a store and a C compiler that notes its calls.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        let dir = Dir(dif_command::new_cache_folder());
        dir.compiler("");
        dir
    }

    /// `script` runs before the real compiler.
    fn compiler(&self, script: &str) {
        let path = self.0.join("cc");
        let text = format!("#!/bin/sh\necho \"$*\" >>calls\n{script}\nexec gcc \"$@\"\n");
        fs::write(&path, text).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn write(&self, files: &[(String, String)]) {
        for (name, text) in files {
            fs::write(self.0.join(name), text).unwrap();
        }
    }

    fn run(&self) -> Command {
        let mut dif = dif_command::dif();
        dif.current_dir(&self.0)
            .args(["run", "main.dif"])
            .env("XDG_CACHE_HOME", self.0.join("cache"))
            .env("CC", self.0.join("cc"))
            .env_remove("DIF_PARTS")
            .stdin(Stdio::null());
        dif
    }

    fn output(&self) -> (String, String, Option<i32>) {
        told(&self.run().output().unwrap())
    }

    /// What the program does without a store.
    fn output_of_a_new_build(&self) -> (String, String, Option<i32>) {
        let mut run = self.run();
        run.env("CC", "gcc").env("XDG_CACHE_HOME", "/dev/null");
        told(&run.output().unwrap())
    }

    /// The calls of the C compiler since the last time: all, and those for a part.
    fn new_calls(&self) -> (usize, usize) {
        let calls = fs::read_to_string(self.0.join("calls")).unwrap_or_default();
        fs::write(self.0.join("calls"), "").unwrap();
        let parts = calls.lines().filter(|c| c.contains(" -c ")).count();
        (calls.lines().count(), parts)
    }

    fn entries(&self) -> Vec<PathBuf> {
        let entries = fs::read_dir(self.0.join("cache/dif")).unwrap();
        entries.map(|e| e.unwrap().path()).collect()
    }
}

fn told(out: &Output) -> (String, String, Option<i32>) {
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (text(&out.stdout), text(&out.stderr), out.status.code())
}

fn parts(program: &Program) -> Vec<String> {
    parts_of(&program.files())
}

fn parts_of(files: &[(String, String)]) -> Vec<String> {
    let mut modules = dif::Memory::default();
    for (name, text) in &files[1..] {
        modules.0.insert(name.into(), text.as_str().into());
    }
    let start = dif::Start::single("main.dif", files[0].1.as_bytes());
    let code = dif::program_code(&start, &modules);
    code.unwrap_or_else(|c| panic!("{:#?}", c.diags))
        .stable_parts(ROOM)
}

/// The parts of `after` that `before` does not have.
fn new_parts(before: &[String], after: &[String]) -> Vec<String> {
    let known: HashSet<&String> = before.iter().collect();
    after
        .iter()
        .filter(|p| !known.contains(p))
        .cloned()
        .collect()
}

#[test]
fn only_the_parts_with_another_text_are_compiled() {
    let dir = Dir::new();
    let mut program = Program::new(1, 60);
    dir.write(&program.files());
    let first = parts(&program);
    assert!(first.len() > 4, "{}", first.len());
    assert_eq!(dir.output(), dir.output_of_a_new_build());
    // all parts, the question for the files of the compiler, the linking
    assert_eq!(dir.new_calls(), (first.len() + 2, first.len()));

    program.units[7].number += 1;
    dir.write(&program.files());
    let second = parts(&program);
    assert_eq!(new_parts(&first, &second).len(), 1);
    assert_eq!(dir.output(), dir.output_of_a_new_build());
    assert_eq!(dir.new_calls(), (2, 1), "one part and the linking");

    // the lines are in the last file
    program.lines_above += 1;
    dir.write(&program.files());
    assert_eq!(
        new_parts(&second, &parts(&program)),
        [parts(&program).pop().unwrap()]
    );
    assert_eq!(dir.output(), dir.output_of_a_new_build());
    assert_eq!(dir.new_calls(), (2, 1));
    assert_eq!(dir.output(), dir.output_of_a_new_build());
    assert_eq!(dir.new_calls(), (0, 0), "nothing changed");
}

#[test]
fn a_changed_struct_compiles_all_parts_that_use_it() {
    let dir = Dir::new();
    let mut program = Program::new(2, 60);
    dir.write(&program.files());
    let before = parts(&program);
    dir.output();
    dir.new_calls();

    program.shared_fields += 1;
    dir.write(&program.files());
    let after = parts(&program);
    let uses = |c: &&String| c.contains("struct d_Shared {");
    let using = after.iter().filter(uses).count();
    assert!(
        using > 1 && using < after.len(),
        "{using} of {}",
        after.len()
    );
    let new = new_parts(&before, &after);
    assert_eq!(new.iter().filter(uses).count(), using);
    let got = dir.output();
    assert_eq!(dir.new_calls().1, new.len());
    assert_eq!(got, dir.output_of_a_new_build());
}

#[test]
fn fifty_random_changes_give_the_program_of_a_new_build() {
    const SEED: u64 = 2_698;
    let dir = Dir::new();
    let mut program = Program::new(SEED, 10);
    let (mut compiled, mut all) = (0, 0);
    let mut changes = String::new();
    for round in 0..=50 {
        let change = if round == 0 {
            "start".into()
        } else {
            program.change()
        };
        changes.push_str(&format!("{change}\n"));
        dir.write(&program.files());
        let got = dir.output();
        assert_eq!(
            got,
            dir.output_of_a_new_build(),
            "seed {SEED}, change {round}: {change}"
        );
        assert_eq!(got.2, Some(2), "the program ends with a panic: {}", got.1);
        compiled += dir.new_calls().1;
        all += parts(&program).len();
    }
    for kind in [
        "fields =",
        "variants =",
        "constant =",
        "generic body =",
        "type argument =",
        "captured =",
        "new unit",
        "unit removed",
        "units before",
    ] {
        assert!(changes.contains(kind), "no {kind} in {changes}");
    }
    assert!(compiled * 2 < all, "{compiled} of {all} parts compiled");
}

/// The size limit of a part is passed several times.
#[test]
fn a_growing_function_only_divides_its_own_part() {
    let program = Program::new(3, 16);
    let mut files = program.files();
    let mut before = parts_of(&files);
    let mut counts = HashSet::new();
    for step in 0..30 {
        let more = format!(
            "int grown(int x) {{\n{}\treturn x\n}}\n",
            "\tprint(x / 3 + 1)\n".repeat(step * 18)
        );
        files[0].1 = format!("{}\n{more}", program.files()[0].1);
        let after = parts_of(&files);
        let new = new_parts(&before, &after).len();
        // its part and the last file, which has the lines; each division adds one
        let most = 2 + after.len().saturating_sub(before.len());
        assert!(new <= most, "step {step}: {new} new parts, {most} expected");
        counts.insert(after.len());
        before = after;
    }
    assert!(counts.len() > 1, "no part was divided: {counts:?}");
}

#[test]
fn a_moved_function_changes_only_the_file_with_the_lines() {
    let mut files = Program::new(7, 16).files();
    let rest = files[0].1.clone();
    let moved = "int moved(int x) {\n\treturn x / 3\n}\n";
    files[0].1 = format!("{rest}\n{moved}");
    let before = parts_of(&files);
    files[0].1 = rest.replacen("\nstruct ", &format!("\n{moved}\nstruct "), 1);
    let after = parts_of(&files);
    assert_eq!(new_parts(&before, &after), after[after.len() - 1..]);
}

/// Most changes of a type change all its functions for printing and comparing.
#[test]
fn the_helpers_of_a_type_are_in_one_part() {
    let parts = parts(&Program::new(8, 30));
    let defines = |part: &str, name: &str| {
        let mut lines = part
            .lines()
            .filter(|l| l.ends_with('{') && !l.starts_with("static"));
        lines.any(|l| l.contains(name))
    };
    let mut used = HashSet::new();
    for id in 1..=30 {
        let helpers = ["dif_put", "dg_dec", "dg_hash"].map(|h| format!("{h}_Item{id}("));
        let places = helpers.map(|h| parts.iter().position(|p| defines(p, &h)));
        let first = places[0].expect("every unit prints its items");
        assert_eq!(places, [Some(first); 3], "Item{id}");
        used.insert(first);
    }
    assert!(used.len() > 3, "{used:?}");
}

#[test]
fn a_damaged_object_file_is_replaced() {
    let dir = Dir::new();
    let mut program = Program::new(4, 40);
    dir.write(&program.files());
    dir.output();
    dir.new_calls();
    for entry in dir.entries() {
        let mut bytes = fs::read(&entry).unwrap();
        bytes[2_000] ^= 1;
        fs::write(&entry, bytes).unwrap();
    }
    program.units[3].number += 1;
    dir.write(&program.files());
    assert_eq!(dir.output(), dir.output_of_a_new_build());
    assert_eq!(dir.new_calls().1, parts(&program).len());
    program.units[3].number += 1;
    dir.write(&program.files());
    assert_eq!(dir.output(), dir.output_of_a_new_build());
    assert_eq!(dir.new_calls().1, 1);
}

#[test]
fn another_compiler_compiles_all_parts_again() {
    let dir = Dir::new();
    let mut program = Program::new(5, 40);
    dir.write(&program.files());
    dir.output();
    dir.new_calls();
    dir.compiler("# new version");
    program.units[3].number += 1;
    dir.write(&program.files());
    assert_eq!(dir.output(), dir.output_of_a_new_build());
    assert_eq!(dir.new_calls().1, parts(&program).len());
}

/// They could be the reason, so the next run does not trust them.
#[test]
fn parts_that_do_not_link_are_not_kept() {
    let dir = Dir::new();
    let program = Program::new(6, 40);
    dir.write(&program.files());
    dir.compiler("[ -e good ] || case \" $* \" in *_1.o\\ *) exit 1 ;; esac");
    let want = dir.output_of_a_new_build();
    assert_eq!(dir.output(), want);
    assert_eq!(
        dir.entries().len(),
        1,
        "only the program, compiled as one file"
    );
    fs::write(dir.0.join("good"), "").unwrap();
    fs::remove_file(&dir.entries()[0]).unwrap();
    dir.new_calls();
    assert_eq!(dir.output(), want);
    assert_eq!(dir.new_calls().1, parts(&program).len());
}
