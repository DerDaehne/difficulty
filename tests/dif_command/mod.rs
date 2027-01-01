//! `dif` as the tests start it.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// For scripts and copies; with `run` they need a `new_cache_folder` too.
#[allow(dead_code)]
pub const PATH: &str = env!("CARGO_BIN_EXE_dif");

/// `dif` with an empty store of its own: a test neither reads nor writes the user's.
pub fn dif() -> Command {
    let mut command = Command::new(PATH);
    command.env("XDG_CACHE_HOME", new_cache_folder());
    command
}

/// The line on stderr when `main` ends with the `io.IoErr` whose text form is `IoErr.{error}`.
#[allow(dead_code)]
pub fn io_error_line(error: &str) -> String {
    let (variant, values) = error.split_once("(\"").unwrap();
    let values: Vec<&str> = values.trim_end_matches("\")").split("\", \"").collect();
    let path = if values[0].is_empty() {
        "\"\""
    } else {
        values[0]
    };
    match variant {
        "NotFound" => format!("error: {path} was not found: no such file or folder\n"),
        "NoPermission" => format!("error: no permission to use {path}\n"),
        "InvalidUtf8" => format!("error: {path} holds text that is not UTF-8\n"),
        _ => format!("error: cannot use {path}: {}\n", values[1]),
    }
}

/// An empty folder that is gone when the test ends.
pub fn new_cache_folder() -> PathBuf {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    thread_local!(static OF_THIS_TEST: Folders = const { Folders(RefCell::new(Vec::new())) });
    let name = format!(
        "cache-{}-{}",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    );
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(&folder).unwrap();
    OF_THIS_TEST.with(|folders| folders.0.borrow_mut().push(folder.clone()));
    folder
}

struct Folders(RefCell<Vec<PathBuf>>);

impl Drop for Folders {
    fn drop(&mut self) {
        for folder in self.0.take() {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}
