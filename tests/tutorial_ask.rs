//! How the robot of the last chapter calls `curl`: what it hands over, and what it says when that fails.
//! Small scripts take the place of `curl`, so nothing here needs a network or a key.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

mod dif_command;

const KEY: &str = "secret\"\nproxy = \"http://192.0.2.1\\";
const ANSWER: &str = r#"printf '%s' '{"choices": [{"message": {"role": "assistant", "content": "A\u001b[2JB\u009b"}}]}'"#;

struct Robot {
    folder: PathBuf,
}

impl Robot {
    /// The finished program, with a limit short enough for a test.
    fn new() -> Robot {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let program = fs::read_to_string(root.join("site/tutorial/9/robot.dif")).unwrap();
        let hurried = program.replace("60 * time.SECOND", "2 * time.SECOND");
        assert_ne!(program, hurried);
        let folder = dif_command::new_cache_folder();
        fs::write(folder.join("robot.dif"), hurried).unwrap();
        fs::create_dir(folder.join("bin")).unwrap();
        let mut build = dif_command::dif();
        let build = build.args(["build", "robot.dif", "-o", "robot"]);
        assert!(build.current_dir(&folder).status().unwrap().success());
        Robot { folder }
    }

    /// What Rob prints for a question and a move after it when `curl` is this script.
    fn answers(&self, curl: &str) -> String {
        let script = self.folder.join("bin/curl");
        fs::write(&script, format!("#!/bin/sh\n{curl}\n")).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let path = std::env::var("PATH").unwrap();
        self.answers_with_path(&format!("{}:{path}", self.folder.join("bin").display()))
    }

    fn answers_with_path(&self, path: &str) -> String {
        let typed = self.folder.join("typed.txt");
        fs::write(&typed, "ask \"why\\\" \\n url = \"b\nmove 1\n").unwrap();
        let _ = fs::remove_file(self.folder.join("memory.txt"));
        let out = Command::new(self.folder.join("robot"))
            .current_dir(&self.folder)
            .env("PATH", path)
            .env("ROB_ADDRESS", "https://ai.example/v1/chat/completions")
            .env("ROB_MODEL", "small\"\nurl = \"https://192.0.2.1")
            .env("ROB_KEY", KEY)
            .stdin(fs::File::open(typed).unwrap())
            .output()
            .unwrap();
        let stdout = String::from_utf8(out.stdout).unwrap();
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert_eq!((&*stderr, out.status.code()), ("", Some(0)));
        assert!(!stdout.contains("secret"), "{stdout}");
        let (_, answers) = stdout.split_once("> Let me think.\n").unwrap();
        let (answer, _) = answers.split_once("\n> Rob is at 1, battery 9\n").unwrap();
        answer.to_string()
    }

    fn recorded(&self, name: &str) -> String {
        fs::read_to_string(self.folder.join(name)).unwrap()
    }
}

#[test]
fn curl_gets_the_key_only_as_input_and_no_value_adds_an_option() {
    let robot = Robot::new();
    robot.answers(&format!(
        "printf '%s\\n' \"$@\" > args.txt; cat > input.txt; {ANSWER}"
    ));
    assert_eq!(
        robot.recorded("args.txt"),
        "--silent\n--show-error\n--fail\n--config\n-\n"
    );
    let expected = [
        r#"url = "https://ai.example/v1/chat/completions""#,
        r#"header = "Content-Type: application/json""#,
        r#"data = "{\"model\":\"small\\\"\\nurl = \\\"https://192.0.2.1\",\"messages\":[{\"role\":\"user\",\"content\":\"\\\"why\\\\\\\" \\\\n url = \\\"b\"}]}""#,
        r#"header = "Authorization: Bearer secret\"\nproxy = \"http://192.0.2.1\\""#,
    ];
    assert_eq!(robot.recorded("input.txt"), expected.join("\n"));
}

#[test]
fn control_characters_of_an_answer_do_not_reach_the_terminal() {
    assert_eq!(Robot::new().answers(ANSWER), "A[2JB");
}

#[test]
fn each_failure_has_a_sentence_and_the_robot_goes_on() {
    let robot = Robot::new();
    let failed =
        |code: u8, reason: &str| format!("cat; echo 'curl: ({code}) {reason}' >&2; exit {code}");
    let unclear = "I do not understand what the service sent.";
    for (curl, expected) in [
        (
            failed(22, "The requested URL returned error: 401"),
            "The service does not accept the key in ROB_KEY.",
        ),
        (
            failed(22, "The requested URL returned error: 500"),
            "I got no answer: curl ended with exit code 22: curl: (22) The requested URL returned error: 500",
        ),
        (
            failed(6, "Could not resolve host: ai.example"),
            "I got no answer: curl ended with exit code 6: curl: (6) Could not resolve host: ai.example",
        ),
        ("exec sleep 30".into(), "I waited a minute, but no answer came."),
        ("cat".into(), unclear),
        ("echo '{\"choices\": []}'".into(), unclear),
        ("echo '{\"error\": {\"message\": \"no\"}}'".into(), unclear),
    ] {
        assert_eq!(robot.answers(&curl), expected, "{curl}");
    }
    let empty = dif_command::new_cache_folder();
    assert_eq!(
        robot.answers_with_path(empty.to_str().unwrap()),
        "I ask with the program curl, and it is not installed."
    );
}

#[test]
fn a_robot_without_an_address_says_how_to_give_him_one() {
    let robot = Robot::new();
    let typed = robot.folder.join("typed.txt");
    fs::write(&typed, "ask why\nmove 1\n").unwrap();
    let out = Command::new(robot.folder.join("robot"))
        .current_dir(&robot.folder)
        .env_remove("ROB_ADDRESS")
        .env("ROB_MODEL", "small")
        .stdin(fs::File::open(typed).unwrap())
        .output()
        .unwrap();
    let (_, answers) = std::str::from_utf8(&out.stdout)
        .unwrap()
        .split_once('\n')
        .unwrap();
    assert_eq!(
        answers,
        "> I have no brain yet. Set ROB_ADDRESS and ROB_MODEL, then start me again.\n> Rob is at 1, battery 9\n> "
    );
}
