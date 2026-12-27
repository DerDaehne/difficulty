//! `dif fmt [--check] <file | dir | ->` (spec §0): lays out files, or standard input.

use std::io::{Read, Write};
use std::path::Path;
use std::process::ExitCode;

use crate::{dif_test, replace_file, report, usage};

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
        eprintln!("dif: cannot read {STDIN}: {e}");
        return 2;
    }
    let text = match dif::format_program(&dif::Start::single(STDIN, &bytes), &dif::Disk) {
        Ok(text) => text,
        Err(diags) => {
            report(&diags, false);
            return 1;
        }
    };
    if check {
        return differs(STDIN, text.as_bytes() != bytes);
    }
    match std::io::stdout().write_all(text.as_bytes()) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("dif: cannot write the result: {e}");
            2
        }
    }
}

fn paths_in(path: &str, check: bool) -> Result<ExitCode, ExitCode> {
    let mut files = Vec::new();
    dif_test::collect(Path::new(path), &mut files).map_err(|e| {
        eprintln!("dif: cannot read {path}: {e}");
        ExitCode::from(2)
    })?;
    files.sort();
    let base = dif_test::folder_base(path);
    // 2 beats 1 beats 0, as in `dif fix`
    let codes = files.iter().map(|f| {
        file(f, base.as_deref(), check).unwrap_or_else(|e| {
            eprintln!("dif: {e}");
            2
        })
    });
    Ok(ExitCode::from(codes.max().unwrap_or(0)))
}

/// Lays out one file and returns the exit code; writes it only if it changes.
fn file(path: &Path, base: Option<&str>, check: bool) -> Result<u8, String> {
    let name = path
        .strip_prefix("./")
        .unwrap_or(path)
        .display()
        .to_string();
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {name}: {e}"))?;
    let start = dif::Start {
        path: &name,
        bytes: &bytes,
        base,
    };
    let text = match dif::format_program(&start, &dif::Disk) {
        Ok(text) => text,
        Err(diags) => {
            report(&diags, false);
            return Ok(1);
        }
    };
    let changed = text.as_bytes() != bytes;
    if check {
        return Ok(differs(&name, changed));
    }
    if changed {
        replace_file(path, &text).map_err(|e| format!("cannot write {name}: {e}"))?;
        say(&format!("formatted {name}"));
    }
    Ok(0)
}

fn differs(name: &str, changed: bool) -> u8 {
    if changed {
        say(&format!("not formatted {name}"));
    }
    changed.into()
}

/// One line on stdout; a reader that stops early must not end the run between two files.
fn say(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
}
