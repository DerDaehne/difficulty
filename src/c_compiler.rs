//! The calls of the C compiler for a generated program.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::dif_test::par_map;
use crate::{status_line, work};
use dif::Code;

/// `dif run` and `dif test` want the program soon: see DIF_QUICK_BUILD in the runtime.
pub const QUICK: &[&str] = &["-O1", "-DDIF_QUICK_BUILD"];

/// The compiled runtime (see `build.rs`); empty if `dif` was built without a C compiler.
const RUNTIME: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/dif_rt.o"));

const LANGUAGE: &str = "-std=c11";
/// What the generated C relies on.
const SEMANTICS: &[&str] = &["-fno-strict-aliasing", "-ffp-contract=off"];
const LIBRARIES: &str = "-lm";

/// Everything that decides which program comes out, for the store of `dif run`.
pub fn key(compiler: &str, flags: &[&str], link_flags: &[&str], code: &Code) -> Vec<u8> {
    let arguments = (LANGUAGE, flags, SEMANTICS, link_flags, LIBRARIES);
    format!("{compiler}\n{arguments:?}\n{}", code.whole()).into_bytes()
}

/// Each part repeats the reading of the runtime, so it gets at least this many bytes of the
/// program's C; a program with less than two parts stays one file (bench/README.md).
const PART_BYTES: usize = 20_000;
const MOST_PARTS: usize = 16;

/// Writes the compiled runtime into `dir`; `None`: programs have to bring their own.
pub fn write_runtime(dir: &Path) -> Option<PathBuf> {
    let object = dir.join("dif_rt.o");
    (!RUNTIME.is_empty() && std::fs::write(&object, RUNTIME).is_ok()).then_some(object)
}

/// Why there is no program: what to print and the exit code.
pub struct Failure {
    pub message: String,
    pub code: u8,
}

pub struct Compiler<'a> {
    pub cc: &'a str,
    pub flags: &'a [&'a str],
    /// `-s` where the program needs no names.
    pub link_flags: &'a [&'a str],
    /// With it the C compiler sees only the program's own code.
    pub runtime: Option<&'a Path>,
    /// `Code::size` of all programs that are compiled at the same time: they share the cores.
    pub total: usize,
    /// The program's name, if its steps are to show in the status line.
    pub shown_as: Option<&'a str>,
}

impl Compiler<'_> {
    /// Compiles `code` to `out`; the C files are called `base` with a suffix. If that fails with
    /// the `runtime` (made for another machine or C library, or too many processes at once), one
    /// file with everything follows: only what this second attempt says is about the program.
    pub fn compile(&self, code: &Code, base: &Path, out: &Path) -> Result<(), Failure> {
        if let Some(runtime) = self.runtime {
            if self.compile_linked(code, base, out, runtime).is_ok() {
                return Ok(());
            }
        }
        self.show_step("compiling");
        let c_file = with_suffix(base, ".c");
        write(&c_file, &code.whole())?;
        self.call(&[], &[&c_file], out)
    }

    /// Large programs are compiled in several parts at the same time.
    fn compile_linked(
        &self,
        code: &Code,
        base: &Path,
        out: &Path,
        runtime: &Path,
    ) -> Result<(), Failure> {
        let count = part_count(code.size(), self.total);
        if count < 2 {
            self.show_step("compiling");
            let c_file = with_suffix(base, ".c");
            write(&c_file, &code.whole())?;
            return self.call(&["-DDIF_RT_SHARED"], &[&c_file, runtime], out);
        }
        let parts = code.parts(count);
        let objects: Vec<PathBuf> = (0..parts.len())
            .map(|k| with_suffix(base, &format!("_{k}.o")))
            .collect();
        if let Some(name) = self.shown_as {
            status_line::counted_step("compiling", name, 0, parts.len());
        }
        let compiled = par_map(parts.len(), |k| self.compile_part(&parts[k], &objects[k]));
        compiled.into_iter().collect::<Result<(), Failure>>()?;
        let mut inputs: Vec<&Path> = objects.iter().map(PathBuf::as_path).collect();
        inputs.push(runtime);
        self.show_step("linking");
        self.call(&[], &inputs, out)
    }

    fn compile_part(&self, c: &str, object: &Path) -> Result<(), Failure> {
        let c_file = object.with_extension("c");
        write(&c_file, c)?;
        self.call(&["-c", "-DDIF_RT_SHARED"], &[&c_file], object)?;
        if self.shown_as.is_some() {
            status_line::one_done();
        }
        Ok(())
    }

    fn show_step(&self, verb: &'static str) {
        if let Some(name) = self.shown_as {
            status_line::step(verb, name);
        }
    }

    fn call(&self, more: &[&str], inputs: &[&Path], out: &Path) -> Result<(), Failure> {
        let mut command = Command::new(self.cc);
        command
            .arg(LANGUAGE)
            .args(self.flags)
            .args(more)
            .args(SEMANTICS)
            .arg("-o")
            .arg(out)
            .args(inputs);
        if !more.contains(&"-c") {
            command.args(self.link_flags).arg(LIBRARIES);
        }
        let cc = self.cc;
        let r = work::output(&mut command).map_err(|e| Failure {
            message: format!("cannot run the C compiler `{cc}`: {e}"),
            code: 2,
        })?;
        if r.status.success() {
            return Ok(());
        }
        let said = work::without_dir(&String::from_utf8_lossy(&r.stderr));
        Err(Failure {
            message: format!(
                "internal error: the C compiler `{cc}` rejected the generated code\n{said}"
            ),
            code: 3,
        })
    }
}

fn with_suffix(base: &Path, suffix: &str) -> PathBuf {
    let mut name = base.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

fn write(file: &Path, text: &str) -> Result<(), Failure> {
    work::write(file, text).map_err(|e| Failure {
        message: work::without_dir(&format!("cannot write {}: {e}", file.display())),
        code: 2,
    })
}

/// A power of two, so that a growing program seldom moves its functions to other parts, and no
/// more parts than its share of the cores. DIF_PARTS sets the number for tests and measurements.
fn part_count(size: usize, total: usize) -> usize {
    let forced = std::env::var("DIF_PARTS").ok().and_then(|n| n.parse().ok());
    if let Some(count) = forced {
        return count;
    }
    // to the nearest: files of almost the same size get the same share
    let cores = (work::cores() * size + total / 2) / total.max(1);
    let most = (size / PART_BYTES).min(MOST_PARTS).min(cores);
    most.checked_ilog2().map_or(1, |exponent| 1 << exponent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_has_the_compiler_the_flags_and_the_whole_c() {
        let code = |number: u8| {
            let src = format!("void main() {{\n\tprint({number})\n}}\n");
            let start = dif::Start::single("main.dif", src.as_bytes());
            dif::program_code(&start, &dif::Disk).unwrap_or_else(|c| panic!("{:?}", c.diags))
        };
        let first = key("cc 1", QUICK, &["-s"], &code(1));
        assert!(first == key("cc 1", QUICK, &["-s"], &code(1)));
        assert!(first != key("cc 2", QUICK, &["-s"], &code(1)));
        assert!(first != key("cc 1", &["-O2"], &["-s"], &code(1)));
        assert!(first != key("cc 1", QUICK, &[], &code(1)));
        assert!(first != key("cc 1", QUICK, &["-s"], &code(2)));
        let runtime = String::from_utf8_lossy(&first).contains("define DIF_PANIC_EXIT");
        assert!(runtime, "the C includes the runtime");
    }
}
