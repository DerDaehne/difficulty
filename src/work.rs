//! The temporary folder and the running C compilers. Neither outlives `dif`, also when a signal
//! ends it.

use std::fs::{DirBuilder, OpenOptions, Permissions};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

use crate::status_line;

/// The process groups of the running C compilers. Whoever starts one or writes into the folder
/// holds the lock, and the end by a signal keeps it: nothing new comes after that.
static COMPILERS: Mutex<Vec<i32>> = Mutex::new(Vec::new());
/// The temporary folder while it exists.
static FOLDER: Mutex<Option<PathBuf>> = Mutex::new(None);
static ONE_ENDED: Condvar = Condvar::new();
static STOPPING: AtomicBool = AtomicBool::new(false);
static SIGNAL_PIPE: AtomicI32 = AtomicI32::new(-1);

mod c {
    pub const SIGHUP: i32 = 1;
    pub const SIGINT: i32 = 2;
    pub const SIGQUIT: i32 = 3;
    pub const SIGKILL: i32 = 9;
    pub const SIGTERM: i32 = 15;
    pub const SIG_DFL: usize = 0;
    pub const SIG_IGN: usize = 1;

    extern "C" {
        pub fn signal(signal: i32, handler: usize) -> usize;
        pub fn write(fd: i32, bytes: *const std::ffi::c_void, count: usize) -> isize;
        pub fn kill(process: i32, signal: i32) -> i32;
        pub fn raise(signal: i32) -> i32;
    }
}

/// The folder of this process, made at the first call: always a new one, only for the user.
pub fn dir() -> std::io::Result<PathBuf> {
    catch_signals()?;
    let _lock = lock();
    let mut folder = folder();
    if let Some(folder) = &*folder {
        return Ok(folder.clone());
    }
    let new = create_folder()?;
    *folder = Some(new.clone());
    // the umask can have taken rights from the user too
    std::fs::set_permissions(&new, Permissions::from_mode(0o700))?;
    Ok(new)
}

/// Whatever has the name already belongs to somebody else and stays as it is.
fn create_folder() -> std::io::Result<PathBuf> {
    let mut name = format!("dif-{}", std::process::id());
    loop {
        let path = std::env::temp_dir().join(&name);
        match DirBuilder::new().mode(0o700).create(&path) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => name = unknown_name(),
            made => return made.map(|()| path),
        }
    }
}

/// Nobody can guess it and take it first.
fn unknown_name() -> String {
    let random = RandomState::new().build_hasher().finish();
    format!("dif-{}-{random:016x}", std::process::id())
}

fn folder() -> MutexGuard<'static, Option<PathBuf>> {
    FOLDER.lock().unwrap_or_else(|e| e.into_inner())
}

/// Removes the folder, if there is one. From then on others can have its name.
pub fn remove_dir() {
    let _lock = lock();
    remove_folder();
}

fn remove_folder() {
    if let Some(folder) = folder().take() {
        let _ = std::fs::remove_dir_all(folder);
    }
}

/// `text` with files in the folder named from there: the rest says nothing to the user.
pub fn without_dir(text: &str) -> String {
    match &*folder() {
        Some(folder) => text.replace(&format!("{}/", folder.display()), ""),
        None => text.into(),
    }
}

/// Removes a folder within the one of this process.
pub fn remove(inner: &Path) {
    let _lock = lock();
    let _ = std::fs::remove_dir_all(inner);
}

pub fn write(file: &Path, content: &[u8]) -> std::io::Result<()> {
    let _lock = lock();
    std::fs::write(file, content)
}

/// `program` as a file that can be started.
pub fn write_program(file: &Path, program: &[u8]) -> std::io::Result<()> {
    let _lock = lock();
    let mut new = OpenOptions::new();
    let mut file = new.write(true).create_new(true).mode(0o777).open(file)?;
    file.write_all(program)
}

pub fn cores() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get())
}

/// Runs a C compiler; never more than one per core at the same time. Its own temporary files go
/// into the folder, and it leads a process group, because it starts processes itself.
pub fn output(command: &mut Command) -> std::io::Result<Output> {
    let temporary = dir()?;
    let mut running = lock();
    while running.len() >= cores() {
        running = ONE_ENDED.wait(running).unwrap_or_else(|e| e.into_inner());
        if STOPPING.load(Ordering::SeqCst) {
            drop(running);
            wait_for_the_end();
        }
    }
    let child = command
        .env("TMPDIR", temporary)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let group = child.id() as i32;
    running.push(group);
    drop(running);
    let output = child.wait_with_output();
    lock().retain(|g| *g != group);
    ONE_ENDED.notify_one();
    output
}

/// Never returns once a signal has come: this thread would report the killed compilers.
fn lock() -> MutexGuard<'static, Vec<i32>> {
    let running = COMPILERS.lock().unwrap_or_else(|e| e.into_inner());
    if STOPPING.load(Ordering::SeqCst) {
        drop(running);
        wait_for_the_end();
    }
    running
}

fn wait_for_the_end() -> ! {
    loop {
        std::thread::park();
    }
}

/// Only what is allowed in a signal handler.
extern "C" fn on_signal(signal: i32) {
    STOPPING.store(true, Ordering::SeqCst);
    let byte = &raw const signal;
    unsafe { c::write(SIGNAL_PIPE.load(Ordering::SeqCst), byte.cast(), 4) };
}

/// From now on SIGINT, SIGTERM, SIGHUP and SIGQUIT clean up before they end `dif`; one that was
/// ignored at the start (`nohup`) stays ignored.
pub fn catch_signals() -> std::io::Result<()> {
    static IS_DONE: Mutex<bool> = Mutex::new(false);
    let mut is_done = IS_DONE.lock().unwrap_or_else(|e| e.into_inner());
    if *is_done {
        return Ok(());
    }
    let (mut read, write) = UnixStream::pair()?;
    SIGNAL_PIPE.store(write.as_raw_fd(), Ordering::SeqCst);
    std::thread::Builder::new().spawn(move || {
        let _open = write;
        let mut signal = [0; 4];
        if read.read_exact(&mut signal).is_ok() {
            end(i32::from_ne_bytes(signal));
        }
    })?;
    let handler = on_signal as extern "C" fn(i32) as usize;
    for signal in [c::SIGINT, c::SIGTERM, c::SIGHUP, c::SIGQUIT] {
        unsafe {
            if c::signal(signal, handler) == c::SIG_IGN {
                c::signal(signal, c::SIG_IGN);
            }
        }
    }
    *is_done = true;
    Ok(())
}

/// Removes the status line, ends the compilers, removes the folder, then ends `dif` by the same
/// signal.
fn end(signal: i32) {
    status_line::end_by_signal();
    let running = COMPILERS.lock().unwrap_or_else(|e| e.into_inner());
    let send = |signal| {
        let alive = |group: &&i32| unsafe { c::kill(-**group, signal) } == 0;
        running.iter().filter(alive).count()
    };
    // SIGTERM first: the C compiler removes a half-written output
    let mut alive = send(c::SIGTERM);
    for round in 0..200 {
        if alive == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
        alive = send(if round < 100 { 0 } else { c::SIGKILL });
    }
    remove_folder();
    unsafe {
        c::signal(signal, c::SIG_DFL);
        c::raise(signal);
    }
}
