//! `dif fmt [--check] <file | dir | ->` (spec §0): lays out files, or standard input.

use std::io::{Read, Write};
use std::path::Path;
use std::process::ExitCode;

use crate::term::{self, failure, plain, Stream, Style, Text};
use crate::{dif_test, replace_file, report, status_line, usage};

/// The name of standard input in messages.
const STDIN: &str = "<stdin>";

pub fn run(args: &[String]) -> Result<ExitCode, ExitCode> {
    let (mut check, mut paths) = (false, Vec::new());
    for a in args {
        match a.as_str() {
            "--check" => check = true,
            s if s.starts_with('-') && s != "-" => {
                return Err(usage(&format!("unknown option {s}")))
            }
            _ => paths.push(a.as_str()),
        }
    }
    match paths.as_slice() {
        ["-"] => Ok(ExitCode::from(stdin(check))),
        [path] => paths_in(path, check),
        _ => Err(usage("")),
    }
}

fn stdin(check: bool) -> u8 {
    let mut bytes = Vec::new();
    if let Err(e) = std::io::stdin().read_to_end(&mut bytes) {
        failure(&format!("cannot read {STDIN}: {e}"));
        return 2;
    }
    let start = dif::Start::single(STDIN, &bytes);
    let text = match dif::format_program(&start, &dif::Disk) {
        Ok(text) => text,
        Err(diags) => {
            report(&diags, false, &start);
            return 1;
        }
    };
    if check {
        let differs = text.as_bytes() != bytes;
        if differs {
            say(true, STDIN);
        }
        return differs.into();
    }
    match std::io::stdout().write_all(text.as_bytes()) {
        Ok(()) => 0,
        Err(e) => {
            failure(&format!("cannot write the result: {e}"));
            2
        }
    }
}

fn paths_in(path: &str, check: bool) -> Result<ExitCode, ExitCode> {
    let mut files = Vec::new();
    dif_test::collect(Path::new(path), &mut files).map_err(|e| {
        failure(&format!("cannot read {path}: {e}"));
        ExitCode::from(2)
    })?;
    files.sort();
    let base = dif_test::folder_base(path);
    let mut results = Vec::new();
    for (k, f) in files.iter().enumerate() {
        let name = f.strip_prefix("./").unwrap_or(f).display().to_string();
        status_line::counted_step("formatting", &name, k, files.len());
        let result = file(f, &name, base.as_deref(), check).unwrap_or_else(|e| {
            failure(&e);
            Laid::NotWritten
        });
        // the last line says it for a single file
        if result == Laid::Differently && (files.len() > 1 || !term::shows_both_streams()) {
            say(check, &name);
        }
        results.push((name, result));
    }
    close(&results, check);
    // 2 beats 1 beats 0, as in `dif fix`
    let codes = results.iter().map(|(_, result)| match result {
        Laid::NotWritten => 2,
        Laid::HasErrors => 1,
        Laid::Differently => check.into(),
        Laid::Same => 0,
    });
    Ok(ExitCode::from(codes.max().unwrap_or(0)))
}

/// How `dif fmt` found a file.
#[derive(Clone, Copy, PartialEq)]
enum Laid {
    Same,
    Differently,
    HasErrors,
    NotWritten,
}

/// Lays out one file; writes it only if it changes.
fn file(path: &Path, name: &str, base: Option<&str>, check: bool) -> Result<Laid, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {name}: {e}"))?;
    let start = dif::Start {
        path: name,
        bytes: &bytes,
        base,
    };
    let text = match dif::format_program(&start, &dif::Disk) {
        Ok(text) => text,
        Err(diags) => {
            report(&diags, false, &start);
            return Ok(Laid::HasErrors);
        }
    };
    if text.as_bytes() == bytes {
        return Ok(Laid::Same);
    }
    if !check {
        replace_file(path, &text).map_err(|e| format!("cannot write {name}: {e}"))?;
    }
    Ok(Laid::Differently)
}

/// One line on stdout; a reader that stops early must not end the run between two files.
fn say(check: bool, name: &str) {
    let what = if check { "not formatted" } else { "formatted" };
    let Some(look) = Stream::Out.look() else {
        status_line::make_way(|| {
            let _ = writeln!(std::io::stdout(), "{what} {name}");
        });
        return;
    };
    let mut text = Text::new(look);
    text.put(Style::Plain, &format!("{what} "));
    text.put(Style::Place, name).end_line();
    term::print(Stream::Out, text);
}

fn close(results: &[(String, Laid)], check: bool) {
    let count = |laid: Laid| results.iter().filter(|(_, l)| *l == laid).count();
    let (changed, broken) = (count(Laid::Differently), count(Laid::HasErrors));
    let failed = broken + count(Laid::NotWritten);
    let mut facts = vec![(Style::Strong, term::count(results.len(), "file"))];
    if let [(name, _)] = results {
        facts = vec![(Style::Strong, name.clone())];
        match (changed, check) {
            (1, true) => facts.push((Style::Bad, "not formatted".into())),
            (1, false) => facts.push(plain("formatted")),
            _ if failed == 0 => facts.push(plain("already formatted")),
            _ => facts.push((Style::Bad, "left as it is".into())),
        }
    } else {
        match (changed, check) {
            (0, _) if failed == 0 => facts.push(plain("all formatted already")),
            (0, _) => {}
            (n, true) => facts.push((Style::Bad, format!("{n} not formatted"))),
            (n, false) => facts.push(plain(format!("{n} formatted"))),
        }
        if failed > 0 {
            facts.push((Style::Bad, format!("{failed} left as they are")));
        }
    }
    term::closing(failed == 0 && !(check && changed > 0), &facts);
}
