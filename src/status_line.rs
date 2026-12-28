//! The status line: what a longer command is doing, drawn over itself on stderr and gone before
//! anything else is written. It shows only what is known, and no command ever waits for it.

use std::io::Write;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::term::{self, plain, Look, Stream, Style};
use crate::work;

/// A shorter command shows no line: it would only flicker.
const DELAY: Duration = Duration::from_millis(150);
const FRAME: Duration = Duration::from_millis(80);
const BAR: usize = 12;
/// Clears from the start of the line to its end.
const ERASE: &str = "\r\x1b[K";

mod c {
    pub const POLLOUT: i16 = 4;

    #[repr(C)]
    pub struct PollFd {
        pub fd: i32,
        pub events: i16,
        pub revents: i16,
    }

    extern "C" {
        pub fn poll(fds: *mut PollFd, count: std::ffi::c_ulong, timeout: i32) -> i32;
        pub fn tcgetpgrp(fd: i32) -> i32;
        pub fn getpgrp() -> i32;
    }
}

struct Line {
    started: Option<Instant>,
    step: Step,
    is_drawn: bool,
    is_over: bool,
}

#[derive(Default)]
struct Step {
    verb: &'static str,
    what: String,
    /// How many of how many are done.
    done: Option<(usize, usize)>,
    tests: Option<Tests>,
}

#[derive(Default)]
struct Tests {
    failed: usize,
    /// Number and name, the latest last.
    running: Vec<(usize, String)>,
}

static LINE: Mutex<Line> = Mutex::new(Line {
    started: None,
    step: Step {
        verb: "",
        what: String::new(),
        done: None,
        tests: None,
    },
    is_drawn: false,
    is_over: false,
});
static OVER: Condvar = Condvar::new();

fn lock() -> MutexGuard<'static, Line> {
    LINE.lock().unwrap_or_else(|e| e.into_inner())
}

/// `checking kino.dif`
pub fn step(verb: &'static str, what: &str) {
    set(verb, what, None, None);
}

/// `compiling kino.dif 5/16`; `one_done` counts.
pub fn counted_step(verb: &'static str, what: &str, done: usize, total: usize) {
    set(verb, what, Some((done, total)), None);
}

/// A bar of the finished tests.
pub fn tests(total: usize) {
    set("", "", Some((0, total)), Some(Tests::default()));
}

fn set(verb: &'static str, what: &str, done: Option<(usize, usize)>, tests: Option<Tests>) {
    let mut line = lock();
    line.step = Step {
        verb,
        what: what.to_string(),
        done,
        tests,
    };
    if line.started.is_none() && !line.is_over {
        line.started = Some(Instant::now());
        drop(line);
        start();
    }
}

pub fn one_done() {
    if let Some((done, _)) = &mut lock().step.done {
        *done += 1;
    }
}

pub fn test_started(number: usize, name: String) {
    if let Some(tests) = &mut lock().step.tests {
        tests.running.push((number, name));
    }
}

pub fn test_ended(number: usize, passed: bool) {
    if let Some(tests) = &mut lock().step.tests {
        tests.running.retain(|(n, _)| *n != number);
        tests.failed += usize::from(!passed);
    }
    one_done();
}

/// Removes the line for good.
pub fn end() {
    let mut line = lock();
    line.is_over = true;
    line.erase();
    OVER.notify_one();
}

/// `end` for a command ended by a signal: never waits for long, whatever holds the line.
pub fn end_by_signal() {
    for _ in 0..50 {
        if let Ok(mut line) = LINE.try_lock() {
            line.is_over = true;
            if takes_output() {
                line.erase();
            }
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Removes the line and keeps it away while `write` writes something else.
pub fn make_way(write: impl FnOnce()) {
    let mut line = lock();
    line.erase();
    write();
}

fn start() {
    if term::is_dumb() || Stream::Err.look().is_none() {
        return end();
    }
    // without a thread there is no line, and nothing else changes
    let _ = std::thread::Builder::new().spawn(draw_until_over);
}

fn draw_until_over() {
    let mut line = lock();
    let mut can_erase = false;
    while !line.is_over {
        let age = line.started.map_or(DELAY, |start| start.elapsed());
        let wait = DELAY.checked_sub(age).unwrap_or(FRAME);
        if age >= DELAY {
            // a line that a signal would leave behind is not drawn
            can_erase = can_erase || work::catch_signals().is_ok();
            if can_erase && is_in_foreground() && takes_output() {
                line.draw(age);
            }
        }
        line = OVER
            .wait_timeout(line, wait)
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
}

/// `dif build … &` leaves the terminal to the shell.
fn is_in_foreground() -> bool {
    let group = unsafe { c::tcgetpgrp(2) };
    group < 0 || group == unsafe { c::getpgrp() }
}

/// `false` if a write would wait, as after Ctrl-S.
fn takes_output() -> bool {
    let mut stderr = c::PollFd {
        fd: 2,
        events: c::POLLOUT,
        revents: 0,
    };
    unsafe { c::poll(&mut stderr, 1, 0) == 1 }
}

impl Line {
    fn erase(&mut self) {
        if self.is_drawn {
            let _ = std::io::stderr().write_all(ERASE.as_bytes());
            self.is_drawn = false;
        }
    }

    fn draw(&mut self, age: Duration) {
        let Some(look) = Stream::Err.look() else {
            return;
        };
        let frame = format!("{ERASE}{}", self.step.frame(age, look));
        let _ = std::io::stderr().write_all(frame.as_bytes());
        self.is_drawn = true;
    }
}

impl Step {
    /// One column stays free: some terminals wrap a full line.
    fn frame(&self, age: Duration, look: Look) -> String {
        let spinner = spinner(age, look);
        let mut facts = vec![(Style::Place, spinner), plain(" ")];
        match &self.tests {
            Some(tests) => self.put_tests(&mut facts, tests, look),
            None => self.put_step(&mut facts, age, look),
        }
        term::cut(&facts, look.columns.saturating_sub(1), look)
    }

    fn put_step(&self, facts: &mut Vec<(Style, String)>, age: Duration, look: Look) {
        facts.push(plain(format!("{} {}", self.verb, self.what)));
        if let Some((done, total)) = self.done.filter(|(_, total)| *total > 1) {
            facts.push(plain(format!(" {done}/{total}")));
        }
        facts.push((Style::Minor, look.separator().to_string()));
        facts.push((Style::Minor, seconds(age, 1)));
    }

    fn put_tests(&self, facts: &mut Vec<(Style, String)>, tests: &Tests, look: Look) {
        let (done, total) = self.done.unwrap_or_default();
        let separator = (Style::Minor, look.separator().to_string());
        let filled = BAR * done / total.max(1);
        let (full, empty) = if look.unicode {
            ("━", "─")
        } else {
            ("#", "-")
        };
        facts.push(plain(full.repeat(filled)));
        facts.push((Style::Minor, empty.repeat(BAR - filled)));
        facts.push(plain(format!(" {done}/{total}")));
        if tests.failed > 0 {
            facts.push(separator.clone());
            facts.push((Style::Bad, format!("{} failed", tests.failed)));
        }
        if let Some((_, name)) = tests.running.last() {
            facts.extend([separator, plain(name)]);
        }
    }
}

fn spinner(age: Duration, look: Look) -> String {
    let frames = if look.unicode {
        "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏"
    } else {
        "|/-\\"
    };
    let turn = (age.as_millis() / FRAME.as_millis()) as usize;
    let count = frames.chars().count();
    frames.chars().skip(turn % count).take(1).collect()
}

/// `0.8 s`, `2 min 05 s`.
pub fn seconds(time: Duration, digits: usize) -> String {
    let all = time.as_secs();
    if all >= 60 {
        return format!("{} min {:02} s", all / 60, all % 60);
    }
    format!("{:.digits$} s", time.as_secs_f64())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(step: &Step, millis: u64, columns: usize, unicode: bool) -> String {
        let look = Look {
            color: false,
            unicode,
            columns,
        };
        step.frame(Duration::from_millis(millis), look)
    }

    fn compiling(done: Option<(usize, usize)>) -> Step {
        Step {
            verb: "compiling",
            what: "kino.dif".to_string(),
            done,
            tests: None,
        }
    }

    fn testing(done: usize, failed: usize) -> Step {
        let name = |k: usize| (k, format!("math.dif \"test {k}\""));
        Step {
            done: Some((done, 41)),
            tests: Some(Tests {
                failed,
                running: vec![name(7), name(9)],
            }),
            ..Step::default()
        }
    }

    #[test]
    fn a_step_shows_its_name_its_parts_and_the_time() {
        assert_eq!(
            frame(&compiling(None), 800, 80, true),
            "⠋ compiling kino.dif · 0.8 s"
        );
        assert_eq!(
            frame(&compiling(Some((5, 16))), 65_240, 80, true),
            "⠴ compiling kino.dif 5/16 · 1 min 05 s"
        );
        let one = compiling(Some((0, 1)));
        assert_eq!(frame(&one, 800, 80, true), "⠋ compiling kino.dif · 0.8 s");
        assert_eq!(
            frame(&compiling(None), 880, 80, false),
            "\\ compiling kino.dif - 0.9 s"
        );
    }

    #[test]
    fn the_bar_shows_the_share_of_finished_tests() {
        assert_eq!(
            frame(&testing(23, 1), 800, 80, true),
            "⠋ ━━━━━━────── 23/41 · 1 failed · math.dif \"test 9\""
        );
        assert_eq!(
            frame(&testing(40, 0), 800, 80, true),
            "⠋ ━━━━━━━━━━━─ 40/41 · math.dif \"test 9\""
        );
        assert_eq!(
            frame(&testing(41, 0), 800, 80, false),
            "- ############ 41/41 - math.dif \"test 9\""
        );
    }

    #[test]
    fn a_narrow_window_cuts_the_line_one_column_before_its_end() {
        let cut = frame(&testing(23, 1), 800, 30, true);
        assert_eq!(cut, "⠋ ━━━━━━────── 23/41 · 1 fai…");
        assert_eq!(cut.chars().count(), 29);
    }
}
