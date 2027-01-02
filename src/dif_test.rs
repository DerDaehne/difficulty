//! `dif test [path] [filter] [--all] [--json]` (R18): every test runs as its own process of a
//! test binary built from the C of its file (`./prog <k>` runs test `k`).

use std::io::Read;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::term::{self, complaint, failure, plain, Stream, Style, Text};
use crate::{c_compiler, excerpt, status_line, work};
use dif::diag::json_str;
use dif::TestMeta;

const TIMEOUT: Duration = Duration::from_secs(10);

/// Longer expressions do not push the values of the others to the right.
const MOST_ALIGNED: usize = 40;

/// A module with the tests it declares.
struct Unit {
    file: String,
    src: Vec<u8>,
    code: dif::Code,
    tests: Vec<TestMeta>,
}

/// Where a test failed: line, column, byte offset.
type Place = (u32, u32, u32);

struct Failure {
    kind: &'static str,
    place: Option<Place>,
    /// The file of `place` if it is not the test's own.
    elsewhere: Option<Box<str>>,
    message: String,
    values: Vec<(String, String)>,
    output: String,
}

/// `Err` for a test that failed.
type Outcome = Result<(), Failure>;

pub fn run(
    args: &[String],
    usage: impl Fn(&str) -> ExitCode,
    find_cc: impl Fn() -> Result<String, ExitCode>,
    work_dir: impl Fn() -> Result<PathBuf, ExitCode>,
    report: impl Fn(&[dif::diag::Diag], bool, &dif::Start),
) -> Result<ExitCode, ExitCode> {
    let started = Instant::now();
    let (mut all, mut json, mut words) = (false, false, Vec::new());
    for a in args {
        match a.as_str() {
            "--all" => all = true,
            "--json" => json = true,
            s if s.starts_with('-') => return Err(usage(&format!("unknown option {s}"))),
            _ => words.push(a.as_str()),
        }
    }
    if words.len() > 2 {
        return Err(usage(""));
    }
    if json {
        term::write_for_machines();
    }
    let path = words.first().copied().unwrap_or(".");
    let filter = words.get(1).copied();

    let mut files = Vec::new();
    collect(Path::new(path), &mut files).map_err(|e| {
        failure(&format!("cannot read {path}: {e}"));
        ExitCode::from(2)
    })?;
    files.sort();

    // compile every file first: a file that does not compile stops the run (exit 2)
    let base = folder_base(path);
    let mut reported = dif::Reported::default();
    let (mut units, mut errors, mut broken) = (Vec::new(), 0, false);
    for f in &files {
        let file = f.strip_prefix("./").unwrap_or(f).display().to_string();
        let src = std::fs::read(f).map_err(|e| {
            failure(&format!("cannot read {file}: {e}"));
            ExitCode::from(2)
        })?;
        let start = dif::Start {
            path: &file,
            bytes: &src,
            base: base.as_deref(),
        };
        status_line::step("checking", &file);
        match dif::tests_code(&start, &dif::Disk) {
            Ok((code, tests)) => units.push(Unit {
                file,
                src,
                code,
                tests,
            }),
            Err(checked) => {
                let diags = reported.news(checked);
                report(&diags, json, &start);
                errors += diags.len();
                broken = true;
            }
        }
    }
    if broken {
        return Err(no_test_was_run(errors));
    }

    let chosen = |t: &TestMeta| filter.is_none_or(|x| t.name.contains(x));
    let total: usize = units.iter().map(|u| u.tests.len()).sum();
    if units.iter().all(|u| !u.tests.iter().any(chosen)) {
        match filter {
            Some(x) if total > 0 => complaint("error", &format!("no test matches \"{x}\"")),
            _ => complaint("error", "no tests found"),
        }
        return Err(ExitCode::FAILURE);
    }

    let cc = find_cc()?;
    let dir = work_dir()?;
    let runtime = c_compiler::write_runtime(&dir);
    let built = units.iter().filter(|u| u.tests.iter().any(chosen));
    let compiler = c_compiler::Compiler {
        cc: &cc,
        flags: c_compiler::QUICK,
        link_flags: &[],
        stored: None,
        dir: &dir,
        runtime: runtime.as_deref(),
        total: built.clone().map(|u| u.code.size()).sum(),
        shown_as: None,
        headers: None,
    };
    let what = if units.len() == 1 {
        &units[0].file
    } else {
        "tests"
    };
    status_line::counted_step("compiling", what, 0, built.count());
    let built = par_map(units.len(), |i| {
        let u = &units[i];
        if !u.tests.iter().any(chosen) {
            return Ok(PathBuf::new());
        }
        let exe = dir.join(format!("t{i}"));
        let built = compiler.compile(&u.code, &exe, &exe).map(|()| exe);
        status_line::one_done();
        built
    });
    let mut exes = Vec::new();
    for (u, b) in units.iter().zip(built) {
        match b {
            Ok(p) => exes.push(p),
            // wrong `extern` declarations (R17)
            Err(e) if !e.diags.is_empty() => {
                let start = dif::Start {
                    path: &u.file,
                    bytes: &u.src,
                    base: base.as_deref(),
                };
                let diags = reported.news(dif::Checked {
                    diags: e.diags,
                    ..dif::Checked::default()
                });
                report(&diags, json, &start);
                errors += diags.len();
            }
            Err(e) => {
                status_line::end();
                failure(&e.message);
                work::remove_dir();
                return Err(ExitCode::from(3));
            }
        }
    }
    if errors > 0 {
        work::remove_dir();
        return Err(no_test_was_run(errors));
    }

    let jobs: Vec<(usize, usize)> = (units.iter().enumerate())
        .flat_map(|(i, u)| (0..u.tests.len()).map(move |k| (i, k)))
        .filter(|&(i, k)| chosen(&units[i].tests[k]))
        .collect();
    status_line::tests(jobs.len());
    let results = par_map(jobs.len(), |j| {
        let (i, k) = jobs[j];
        status_line::test_started(j, title(&units[i], k, false));
        let result = run_test(&exes[i], k, &units[i]);
        status_line::test_ended(j, result.is_ok());
        result
    });
    work::remove_dir();
    status_line::end();

    let failed = results.iter().filter(|r| r.is_err()).count();
    let passed = results.len() - failed;
    let is_example = |&&(i, k): &&(usize, usize)| units[i].tests[k].is_example;
    let examples = jobs.iter().filter(is_example).count();
    let mut out = String::new();
    if json {
        out.push_str("{\"tests\":[");
        for (n, (&(i, k), r)) in jobs.iter().zip(&results).enumerate() {
            let (u, t) = (&units[i], &units[i].tests[k]);
            if n > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"kind\":\"{}\",\"file\":{},\"line\":{},\"name\":{},\"status\":\"{}\"",
                if t.is_example { "example" } else { "test" },
                json_str(&u.file),
                t.line,
                json_str(&t.name),
                if r.is_ok() { "ok" } else { "fail" }
            ));
            if let Err(f) = r {
                out.push_str(&json_failure(f));
            }
            out.push('}');
        }
        out.push_str(&format!(
            "],\"passed\":{passed},\"failed\":{failed},\"examples\":{examples}}}\n"
        ));
    } else if let Some(look) = Stream::Out.look() {
        let mut text = Text::new(look);
        for (&(i, k), r) in jobs.iter().zip(&results) {
            put_result(&mut text, &units[i], k, r, all);
        }
        put_totals(&mut text, passed, failed, examples, started.elapsed());
        term::print(Stream::Out, text);
    } else {
        for (&(i, k), r) in jobs.iter().zip(&results) {
            let u = &units[i];
            let head = title(u, k, true);
            match r {
                Ok(()) if all => out.push_str(&format!("ok   {head}\n")),
                Ok(()) => {}
                Err(f) => {
                    out.push_str(&format!("FAIL {head}\n"));
                    match f.place {
                        Some((l, c, _)) => {
                            let file = f.elsewhere.as_deref().unwrap_or(&u.file);
                            out.push_str(&format!("    {file}:{l}:{c}: {}\n", f.message))
                        }
                        None => out.push_str(&format!("    {}\n", f.message)),
                    }
                    for (e, v) in &f.values {
                        out.push_str(&format!("        {e} = {v}\n"));
                    }
                    if !f.output.is_empty() {
                        out.push_str("    output:\n");
                        for l in f.output.split_terminator('\n') {
                            let pad = if l.is_empty() { "" } else { "        " };
                            out.push_str(&format!("{pad}{l}\n"));
                        }
                    }
                }
            }
        }
        let of_them = match examples {
            0 => String::new(),
            n => format!(" ({})", term::count(n, "example")),
        };
        out.push_str(&format!(
            "test result: {passed} passed, {failed} failed{of_them}\n"
        ));
    }
    term::write_out(out.as_bytes());
    Ok(if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// `math.dif:3 test "addition"`, or shorter without the line.
fn title(u: &Unit, k: usize, has_line: bool) -> String {
    let t = &u.tests[k];
    let name = shown_name(t);
    match (has_line, t.is_example) {
        (false, _) => format!("{} {name}", u.file),
        (true, true) => format!("{}:{} example {name}", u.file, t.line),
        (true, false) => format!("{}:{} test {name}", u.file, t.line),
    }
}

/// An example is code, a test name a text.
fn shown_name(t: &TestMeta) -> String {
    match t.is_example {
        true => format!("`{}`", t.name),
        false => format!("\"{}\"", escape(&t.name)),
    }
}

/// One test in a terminal: a failed one with the source line, the values and what it wrote.
fn put_result(text: &mut Text, u: &Unit, k: usize, result: &Outcome, all: bool) {
    let t = &u.tests[k];
    if result.is_ok() && !all {
        return;
    }
    text.mark(result.is_ok())
        .put(Style::Strong, &shown_name(t))
        .put(Style::Plain, "  ")
        .put(Style::Place, &format!("{}:{}", u.file, t.line))
        .end_line();
    if let Err(f) = result {
        put_failure(text, u, f);
        text.end_line();
    }
}

fn put_totals(text: &mut Text, passed: usize, failed: usize, examples: usize, time: Duration) {
    let mut facts = Vec::new();
    if failed > 0 {
        facts.push((Style::Bad, format!("{failed} failed")));
    }
    facts.push(plain(format!("{passed} passed")));
    if examples > 0 {
        facts.push(plain(term::count(examples, "example")));
    }
    facts.push(plain(status_line::seconds(time, 2)));
    text.mark(failed == 0).facts(&facts).end_line();
}

/// Closes a run with errors in the code.
fn no_test_was_run(errors: usize) -> ExitCode {
    let errors = (Style::Bad, term::count(errors, "error"));
    term::closing(false, &[errors, plain("no test was run")]);
    ExitCode::from(2)
}

fn put_failure(text: &mut Text, u: &Unit, f: &Failure) {
    text.put(Style::Plain, &format!("  {}", f.message))
        .end_line();
    if let Some((line, column, offset)) = f.place {
        let file = f.elsewhere.as_deref().unwrap_or(&u.file);
        let read = f.elsewhere.as_deref().map(std::fs::read);
        let source = read.map_or(u.src.clone(), |bytes| bytes.unwrap_or_default());
        text.put(Style::Place, &format!("  {file}:{line}:{column}"));
        text.end_line();
        if !source.is_empty() {
            let part = excerpt::condition_at(&source, offset as usize, &f.message);
            excerpt::put_excerpt(text, &source, line, part, Style::Bad);
        }
    }
    let widest = f.values.iter().map(|(e, _)| e.chars().count()).max();
    let widest = widest.unwrap_or(0).min(MOST_ALIGNED);
    for (e, v) in &f.values {
        text.put(Style::Plain, &format!("  {e:<widest$} = {v}"))
            .end_line();
    }
    if !f.output.is_empty() {
        text.put(Style::Minor, "  output:").end_line();
    }
    for line in f.output.split_terminator('\n') {
        text.put(Style::Plain, &format!("    {line}")).end_line();
    }
}

/// A test name as written in the source: `"`, `\` and control characters escaped.
fn escape(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '"' | '\\' => o.extend(['\\', c]),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => o.push_str("\\r"),
            '\0' => o.push_str("\\0"),
            c if c < ' ' => o.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => o.push(c),
        }
    }
    o
}

fn json_failure(f: &Failure) -> String {
    let file = f.elsewhere.as_deref();
    let file = file.map_or(String::new(), |p| format!("\"file\":{},", json_str(p)));
    let at = match f.place {
        Some((l, c, o)) => format!("{file}\"line\":{l},\"column\":{c},\"offset\":{o}"),
        None => "\"line\":null,\"column\":null,\"offset\":null".into(),
    };
    let values: Vec<String> = (f.values.iter())
        .map(|(e, v)| format!("{{\"expr\":{},\"value\":{}}}", json_str(e), json_str(v)))
        .collect();
    format!(
        ",\"failure\":{{\"kind\":\"{}\",{at},\"message\":{},\"values\":[{}],\"output\":{}}}",
        f.kind,
        json_str(&f.message),
        values.join(","),
        json_str(&f.output)
    )
}

/// The folder `use` paths resolve from when `path` is a folder: every file below it is a start
/// file of its own, and all share the folder given.
pub(crate) fn folder_base(path: &str) -> Option<String> {
    let folder = Path::new(path);
    let shown = folder.strip_prefix("./").unwrap_or(folder);
    let shown = if shown == Path::new(".") {
        Path::new("")
    } else {
        shown
    };
    folder.is_dir().then(|| shown.display().to_string())
}

/// A file as it is named, or the `.dif` files of a directory, recursively.
pub(crate) fn collect(p: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if !p.is_dir() {
        std::fs::metadata(p)?;
        out.push(p.to_path_buf());
        return Ok(());
    }
    for e in std::fs::read_dir(p)? {
        let p = e?.path();
        if p.is_dir() {
            collect(&p, out)?;
        } else if p.extension().is_some_and(|e| e == "dif") {
            out.push(p);
        }
    }
    Ok(())
}

/// `f(0..n)` on all cores; results in order.
pub(crate) fn par_map<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let slots: Vec<Mutex<Option<T>>> = (0..n).map(|_| Mutex::new(None)).collect();
    let workers = work::cores();
    let work = || loop {
        let i = next.fetch_add(1, Ordering::Relaxed);
        if i >= n {
            break;
        }
        let v = f(i);
        *slots[i].lock().unwrap_or_else(|e| e.into_inner()) = Some(v);
    };
    std::thread::scope(|s| {
        for _ in 1..workers.min(n) {
            // at a limit of threads the others do the work
            if std::thread::Builder::new().spawn_scoped(s, work).is_err() {
                break;
            }
        }
        work();
    });
    slots
        .into_iter()
        .filter_map(|m| m.into_inner().unwrap_or_else(|e| e.into_inner()))
        .collect()
}

fn run_test(exe: &Path, k: usize, u: &Unit) -> Outcome {
    let name = Path::new(&u.file).file_stem().unwrap_or_default();
    let spawned = Command::new(exe)
        .arg0(name)
        .arg(k.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = spawned.map_err(|e| crash(format!("cannot start the test: {e}"), ""))?;
    let drain = |mut p: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut v = Vec::new();
            let _ = p.read_to_end(&mut v);
            String::from_utf8_lossy(&v).into_owned()
        })
    };
    let out = child.stdout.take().map(|p| drain(Box::new(p)));
    let err = child.stderr.take().map(|p| drain(Box::new(p)));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if start.elapsed() < TIMEOUT => std::thread::sleep(Duration::from_millis(2)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let join = |h: Option<std::thread::JoinHandle<String>>| {
        h.and_then(|h| h.join().ok()).unwrap_or_default()
    };
    let (output, stderr) = (join(out), join(err));
    let Some(status) = status else {
        return Err(crash_kind(
            "timeout",
            "timed out after 10 s".into(),
            &output,
        ));
    };
    if let Some(sig) = status.signal() {
        return Err(crash_kind(
            "crash",
            format!("killed by signal {sig}"),
            &output,
        ));
    }
    let code = status.code().unwrap_or(-1);
    let line = |prefix: &str| stderr.lines().rev().find_map(|l| l.strip_prefix(prefix));
    match code {
        3 => match line("dif-test-fail\t") {
            Some(rec) => Err(record(rec, &output)),
            None => Err(crash("the test failed without a report".into(), &output)),
        },
        2 => match line("panic: ").and_then(parse_panic) {
            Some((msg, file, l, c)) => {
                // a panic in another module: its offset counts in that file
                let elsewhere = (file != u.file).then(|| file.into_boxed_str());
                let read = |f: &str| std::fs::read(f).unwrap_or_default();
                let at = match &elsewhere {
                    Some(f) => offset(&read(f), l, c),
                    None => offset(&u.src, l, c),
                };
                let is_check = msg.starts_with("assertion failed: ");
                let (kind, message) = if is_check {
                    ("assert", msg)
                } else {
                    ("panic", format!("panic: {msg}"))
                };
                Err(Failure {
                    kind,
                    place: Some((l, c, at)),
                    elsewhere,
                    message,
                    values: shown_values(&stderr),
                    output,
                })
            }
            None if line("panic: ") == Some("stack overflow") => {
                Err(crash("stack overflow".into(), &output))
            }
            None => Err(crash(
                "exited with code 2 without a panic message".into(),
                &output,
            )),
        },
        0 => Ok(()),
        n => Err(crash(format!("exited with code {n}"), &output)),
    }
}

fn crash(message: String, output: &str) -> Failure {
    crash_kind("crash", message, output)
}

fn crash_kind(kind: &'static str, message: String, output: &str) -> Failure {
    Failure {
        kind,
        place: None,
        elsewhere: None,
        message,
        values: Vec::new(),
        output: output.into(),
    }
}

/// The operands of a failed `assert`: the indented lines after the last panic line. A value has
/// no raw control character, so the last separator (`DIF_VALUE_SEP`) is the right one.
fn shown_values(stderr: &str) -> Vec<(String, String)> {
    let lines: Vec<&str> = stderr.lines().collect();
    let after = lines.iter().rposition(|l| l.starts_with("panic: "));
    values_in(&lines[after.map_or(lines.len(), |k| k + 1)..])
}

fn values_in(lines: &[&str]) -> Vec<(String, String)> {
    (lines.iter())
        .filter_map(|l| l.strip_prefix("    ")?.rsplit_once('\u{1f}'))
        .map(|(text, value)| (text.to_string(), value.to_string()))
        .collect()
}

/// `msg (file:line:col)` of a panic line.
fn parse_panic(s: &str) -> Option<(String, String, u32, u32)> {
    let (msg, at) = s.strip_suffix(')')?.rsplit_once(" (")?;
    let mut parts = at.rsplitn(3, ':');
    let col = parts.next()?.parse().ok()?;
    let line = parts.next()?.parse().ok()?;
    Some((msg.to_string(), parts.next()?.to_string(), line, col))
}

/// Byte offset of a line and column (in characters, from 1).
fn offset(src: &[u8], line: u32, col: u32) -> u32 {
    let text = String::from_utf8_lossy(src);
    let mut at = 0;
    for (n, l) in text.split_inclusive('\n').enumerate() {
        if n + 1 == line as usize {
            let chars: usize = l.chars().take(col as usize - 1).map(char::len_utf8).sum();
            return (at + chars) as u32;
        }
        at += l.len();
    }
    at as u32
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(c) => out.push(c),
            None => {}
        }
    }
    out
}

/// A report line of the test binary: `kind line col offset payload…`.
fn record(rec: &str, output: &str) -> Failure {
    let f: Vec<&str> = rec.split('\t').collect();
    let num = |i: usize| f.get(i).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    let payload = |i: usize| f.get(i).map(|s| unescape(s)).unwrap_or_default();
    let place = (num(1), num(2), num(3));
    let (kind, message) = if f[0] == "try" {
        ("try", format!("try failed: {}", payload(4)))
    } else {
        let want = format!("expected a panic containing \"{}\"", payload(4));
        let message = match f.get(5) {
            Some(got) => format!("{want}, got \"{}\"", unescape(got)),
            None => format!("{want}, but the block finished"),
        };
        ("panics", message)
    };
    Failure {
        kind,
        place: Some(place),
        elsewhere: None,
        message,
        values: values_in(&payload(6).lines().collect::<Vec<_>>()),
        output: output.into(),
    }
}
