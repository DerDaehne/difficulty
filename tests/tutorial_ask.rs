//! How the finished robot of the tutorial asks a service: what it sends, and what it says when that fails.
//! A server on this computer takes the place of the service, so nothing here needs a network or a key.

use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;

mod dif_command;
mod one_answer;

use one_answer::service;

const ANSWER: &str =
    r#"{"choices": [{"message": {"role": "assistant", "content": "A\u001b[2JB\u009b"}}]}"#;

struct Robot {
    folder: PathBuf,
}

impl Robot {
    /// The finished program, with a limit short enough for a test.
    fn new() -> Robot {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let program = fs::read_to_string(root.join("site/tutorial/8/robot.dif")).unwrap();
        let hurried = program.replace("60s", "2s");
        assert_ne!(program, hurried);
        let folder = dif_command::new_cache_folder();
        fs::write(folder.join("robot.dif"), hurried).unwrap();
        let mut build = dif_command::dif();
        let build = build.args(["build", "robot.dif", "-o", "robot"]);
        assert!(build.current_dir(&folder).status().unwrap().success());
        Robot { folder }
    }

    /// What Rob prints for a question and a move after it, without the greeting.
    fn says(&self, address: Option<&str>, key: Option<&str>) -> String {
        let typed = self.folder.join("typed.txt");
        fs::write(&typed, "ask \"why\\\" \\n {x}\nmove 1\n").unwrap();
        let _ = fs::remove_file(self.folder.join("memory.txt"));
        let mut robot = Command::new(self.folder.join("robot"));
        robot.env_remove("ROB_ADDRESS").env_remove("ROB_KEY");
        robot.envs(address.map(|address| ("ROB_ADDRESS", address)));
        robot.envs(key.map(|key| ("ROB_KEY", key)));
        robot.env("ROB_MODEL", "small\"model");
        robot.stdin(fs::File::open(typed).unwrap());
        let out = robot.current_dir(&self.folder).output().unwrap();
        let stdout = String::from_utf8(out.stdout).unwrap();
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert_eq!((&*stderr, out.status.code()), ("", Some(0)));
        let (_, answers) = stdout.split_once("\n> ").unwrap();
        let (answer, _) = answers
            .split_once("\n> Rob is at 1, battery 9\n> ")
            .unwrap();
        answer.to_string()
    }

    fn answers(&self, address: &str) -> String {
        let said = self.says(Some(address), Some("only-for-tests"));
        assert!(!said.contains("only-for-tests"), "{said}");
        said.strip_prefix("Let me think.\n").unwrap().to_string()
    }
}

#[test]
fn the_question_goes_out_as_json_and_the_key_as_a_header() {
    let robot = Robot::new();
    let service = service(Some(200), ANSWER);
    robot.answers(&service.address);
    robot.says(Some(&service.address), None);
    let requests = service.requests.lock().unwrap();
    let [with_key, without_key] = &requests[..] else {
        panic!("{requests:?}");
    };
    let (head, body) = with_key.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("POST /v1/chat/completions HTTP/1.1\r\n"));
    assert!(head.contains("\r\nauthorization: Bearer only-for-tests\r\n"));
    assert!(head.contains("\r\ncontent-type: application/json"));
    assert_eq!(
        body,
        r#"{"model":"small\"model","messages":[{"role":"user","content":"\"why\\\" \\n {x}"}]}"#
    );
    assert!(without_key.ends_with(body));
    assert!(!without_key.contains("authorization"), "{without_key}");
}

#[test]
fn control_characters_of_an_answer_do_not_reach_the_terminal() {
    let service = service(Some(200), ANSWER);
    assert_eq!(Robot::new().answers(&service.address), "A[2JB");
}

#[test]
fn each_failure_has_a_sentence_and_the_robot_goes_on() {
    let robot = Robot::new();
    let unclear = "I do not understand what the service sent.";
    let refused = "The service does not accept the key in ROB_KEY.";
    let repeats_key = r#"{"error": "wrong key only-for-tests"}"#;
    for (status, body, expected) in [
        (Some(401), repeats_key, refused),
        (Some(500), repeats_key, "{host} answered with status 500"),
        (None, "", "I waited a minute, but no answer came."),
        (Some(200), "<html>", unclear),
        (Some(200), r#"{"choices": []}"#, unclear),
        (Some(200), r#"{"error": {"message": "no"}}"#, unclear),
    ] {
        let service = service(status, body);
        let host = service.address.split('/').nth(2).unwrap();
        let expected = expected.replace("{host}", host);
        assert_eq!(robot.answers(&service.address), expected, "{body}");
    }
}

#[test]
fn a_service_that_does_not_run_is_named() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    drop(listener);
    let answer = Robot::new().answers(&format!("http://{host}/v1/chat/completions"));
    assert_eq!(answer, format!("I got no answer: no connection to {host}"));
}

#[test]
fn a_robot_without_an_address_says_how_to_give_him_one() {
    assert_eq!(
        Robot::new().says(None, None),
        "I have no brain yet. Set ROB_ADDRESS and ROB_MODEL, then start me again."
    );
}
