//! The programs of the tutorial on the web site: each compiles without a hint, is formatted,
//! passes its tests and answers the typed lines as expected. site/tutorial.py shows the same files on the page.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;

mod dif_command;
mod one_answer;

/// The service says in one line of JSON what site/tutorial/service.py says on the page.
const ANSWER: &str = r#"{"choices": [{"message": {"role": "assistant", "content": "Air scatters blue light more than red light.\nSo blue reaches you from the whole sky."}}]}"#;

const CHAPTERS: [&str; 8] = ["1", "2", "3", "4", "5", "6", "7", "8"];

fn chapter_file(chapter: &str, name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    root.join("site/tutorial").join(chapter).join(name)
}

/// A folder of its own for the program, because the last one keeps a file.
fn program_folder(chapter: &str) -> PathBuf {
    let folder = dif_command::new_cache_folder();
    fs::copy(chapter_file(chapter, "robot.dif"), folder.join("robot.dif")).unwrap();
    folder
}

/// What the command prints; it has to succeed without a word on stderr.
fn output(folder: &Path, args: &[&str], typed: Stdio) -> String {
    let service = one_answer::service(Some(200), ANSWER);
    let mut dif = dif_command::dif();
    let out = dif.args(args).current_dir(folder).stdin(typed);
    let out = out
        .env("ROB_ADDRESS", service.address)
        .env("ROB_MODEL", "name-of-the-model")
        .env_remove("ROB_KEY");
    let out = out.output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!((&*err, out.status.code()), ("", Some(0)), "{args:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn tutorial_programs_are_formatted_and_give_no_hint() {
    for chapter in CHAPTERS {
        let folder = program_folder(chapter);
        for args in [["check", "--hints"], ["fmt", "--check"]] {
            let args = [args[0], args[1], "robot.dif"];
            assert_eq!(output(&folder, &args, Stdio::null()), "", "{chapter}");
        }
    }
}

#[test]
fn tutorial_programs_answer_the_typed_lines() {
    for chapter in CHAPTERS {
        let folder = program_folder(chapter);
        for (typed, expected) in [
            ("typed.txt", "expected.txt"),
            ("typed-again.txt", "expected-again.txt"),
        ] {
            let Ok(expected) = fs::read_to_string(chapter_file(chapter, expected)) else {
                continue;
            };
            let typed = fs::File::open(chapter_file(chapter, typed));
            let typed = typed.map_or_else(|_| Stdio::null(), Stdio::from);
            let answers = output(&folder, &["run", "robot.dif"], typed);
            assert_eq!(answers, expected, "{chapter}");
        }
    }
}

#[test]
fn tutorial_tests_pass() {
    for (chapter, passed) in [("5", 5), ("6", 5), ("7", 5), ("8", 7)] {
        let folder = program_folder(chapter);
        let result = output(&folder, &["test"], Stdio::null());
        let expected = format!("test result: {passed} passed, 0 failed (1 example)\n");
        assert_eq!(result, expected, "{chapter}");
    }
}
