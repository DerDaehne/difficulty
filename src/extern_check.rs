//! What is wrong with the `extern` blocks (R17) of a program that the C compiler rejects. A program
//! that it accepts never comes here.

use std::path::Path;
use std::process::Command;

use crate::c_compiler::{with_suffix, Compiler, Failure, LANGUAGE, LIBRARIES};
use crate::dif_test::par_map;
use crate::work;
use dif::diag::Diag;
use dif::{Code, Probe};

/// No warnings, no program; tcc does not know `-fsyntax-only` and writes the object file.
const ONLY_ERRORS: &[&str] = &["-w", "-fsyntax-only", "-c", "-o"];
/// All errors: for clang and for gcc, which rejects the first one. tcc always stops at the first.
const WITHOUT_LIMIT: &[&str] = &["-ferror-limit=0", "-fmax-errors=0"];

/// A wrong function fails several checks, and a right one too: a compiler that names one error
/// stopped there. It is asked again without the lines that failed, until it finds no more.
fn every_error(probe: &Probe, first: String, ask: impl Fn(String) -> Option<String>) -> String {
    let mut said = first;
    let mut found = 0;
    let stopped_early = probe.failures(&said) == 1;
    while stopped_early && probe.failures(&said) > found {
        found = probe.failures(&said);
        said += &ask(probe.rest(&said)).unwrap_or_default();
    }
    said
}

impl Compiler<'_> {
    /// `Err` with the messages for the `extern` blocks, if they are the reason.
    pub fn check_externs(&self, code: &Code, base: &Path) -> Result<(), Failure> {
        if !code.has_externs() {
            return Ok(());
        }
        let diags = self.wrong_declarations(code, base).unwrap_or_default();
        if diags.is_empty() {
            return Ok(());
        }
        Err(Failure {
            message: String::new(),
            code: 1,
            diags,
        })
    }

    /// `None`: the C compiler cannot be asked.
    fn wrong_declarations(&self, code: &Code, base: &Path) -> Option<Vec<Diag>> {
        let probe = code.extern_probe();
        let file = with_suffix(base, "_extern.c");
        let ask = |c: String, limit: &str| {
            work::write(&file, c.as_bytes()).ok()?;
            let mut command = Command::new(self.cc);
            command.arg(LANGUAGE).args(self.flags).args(ONLY_ERRORS);
            command.arg(with_suffix(base, "_extern.o")).arg(limit);
            let said = work::output(command.arg(&file).env("LC_ALL", "C"));
            Some(String::from_utf8_lossy(&said.ok()?.stderr).into_owned())
        };
        let mut said = WITHOUT_LIMIT.iter().filter_map(|l| ask(probe.c(), l));
        let said = said.find(|said| probe.is_read(said))?;
        let said = every_error(&probe, said, |c| ask(c, WITHOUT_LIMIT[0]));
        let diags = code.extern_diags(&probe, &said);
        Some(match diags.is_empty() {
            true => self.not_linked(code, base),
            false => diags,
        })
    }

    /// The functions that a header declares and no library has.
    fn not_linked(&self, code: &Code, base: &Path) -> Vec<Diag> {
        let count = code.extern_count();
        let links = |name: &str, which| {
            let file = with_suffix(base, &format!("_{name}.c"));
            let written = work::write(&file, code.link_probe(which).as_bytes());
            let mut command = Command::new(self.cc);
            command
                .args([LANGUAGE, "-w", "-o"])
                .arg(with_suffix(base, &format!("_{name}")));
            let output = work::output(command.arg(&file).arg(LIBRARIES));
            written.is_ok() && output.is_ok_and(|o| o.status.success())
        };
        if links("links_all", 0..count) || !links("links_none", 0..0) {
            return Vec::new();
        }
        let found = par_map(count, |k| links(&format!("links_{k}"), k..k + 1));
        let missing: Vec<usize> = (0..count).filter(|&k| !found[k]).collect();
        code.not_linked(&missing)
    }
}
