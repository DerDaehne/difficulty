//! The calls of the C compiler for a generated program.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::dif_test::par_map;
use crate::headers::Headers;
use crate::part_store::StoredParts;
use crate::{status_line, tls, work};
use dif::diag::Diag;
use dif::Code;

/// `dif run` and `dif test` want the program soon: see DIF_QUICK_BUILD in the runtime.
pub const QUICK: &[&str] = &["-O1", "-DDIF_QUICK_BUILD"];

/// The compiled runtime (see `build.rs`); empty if `dif` was built without a C compiler.
const RUNTIME: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/dif_rt.o"));

pub const LANGUAGE: &str = "-std=c11";
/// What the generated C relies on.
const SEMANTICS: &[&str] = &["-fno-strict-aliasing", "-ffp-contract=off"];
pub const LIBRARIES: &str = "-lm";
const PART: &[&str] = &["-c", "-DDIF_RT_SHARED"];

/// Everything that decides which program comes out, for the store of `dif run`.
pub fn key(compiler: &str, flags: &[&str], link_flags: &[&str], code: &Code) -> Vec<u8> {
    let arguments = (LANGUAGE, flags, SEMANTICS, link_flags, LIBRARIES);
    let tls = if code.speaks_tls() { tls::VERSION } else { "" };
    format!("{compiler}\n{arguments:?}\n{tls}\n{}", code.whole()).into_bytes()
}

/// The same for the object file of one part, whose C follows.
pub fn part_key(compiler: &str, flags: &[&str]) -> String {
    let arguments = (LANGUAGE, flags, PART, SEMANTICS);
    format!("part\n{compiler}\n{arguments:?}\n")
}

/// Each part repeats the reading of the runtime, so it gets at least this many bytes of the
/// program's C; a program with less than two parts stays one file (bench/README.md).
const PART_BYTES: usize = 20_000;
const MOST_PARTS: usize = 16;
/// A stored part has at most this many bytes of functions: after a small change the user waits for
/// one of them, the first time for all (bench/README.md).
const STORED_PART_BYTES: usize = 32_000;

/// Writes the compiled runtime into `dir`; `None`: programs have to bring their own.
pub fn write_runtime(dir: &Path) -> Option<PathBuf> {
    let object = dir.join("dif_rt.o");
    (!RUNTIME.is_empty() && std::fs::write(&object, RUNTIME).is_ok()).then_some(object)
}

/// Why there is no program: what to print and the exit code.
pub struct Failure {
    pub message: String,
    pub code: u8,
    /// The messages for wrong `extern` declarations (R17) in place of `message`.
    pub diags: Vec<Diag>,
}

/// The C of a part and, if the store has it, its object file.
pub struct Part<'a> {
    pub c: &'a str,
    pub object: Option<&'a [u8]>,
}

pub struct Compiler<'a> {
    pub cc: &'a str,
    pub flags: &'a [&'a str],
    /// `-s` where the program needs no names.
    pub link_flags: &'a [&'a str],
    /// The folder for the files that come with `dif`.
    pub dir: &'a Path,
    /// With it the C compiler sees only the program's own code.
    pub runtime: Option<&'a Path>,
    /// The program in parts that are kept for the next time.
    pub stored: Option<&'a StoredParts>,
    /// `Code::size` of all programs that are compiled at the same time: they share the cores.
    pub total: usize,
    /// The program's name, if its steps are to show in the status line.
    pub shown_as: Option<&'a str>,
    /// Collects the headers, if the program has `extern` blocks and goes to the store.
    pub headers: Option<&'a Headers>,
}

impl Compiler<'_> {
    /// Compiles `code` to `out`; the C files are called `base` with a suffix. If that fails with
    /// the `runtime` (made for another machine or C library, or too many processes at once), one
    /// file with everything follows: only what this second attempt says is about the program.
    pub fn compile(&self, code: &Code, base: &Path, out: &Path) -> Result<(), Failure> {
        if !code.speaks_tls() {
            return self.compile_with(code, base, out, None);
        }
        if let Some(tls) = tls::carried(self.dir) {
            match self.compile_with(code, base, out, Some(tls)) {
                Err(failure) if failure.diags.is_empty() => {}
                done => return done,
            }
        }
        self.show_step("compiling TLS for");
        let tls = tls::built(self.cc, self.dir).map_err(|said| Failure {
            message: format!(
                "`{}` cannot compile the library for https (Mbed TLS) that comes with dif; set CC to gcc or clang\n{said}",
                self.cc
            ),
            code: 2,
            diags: Vec::new(),
        })?;
        self.compile_with(code, base, out, Some(tls))
    }

    /// `tls`: the object that a program with https needs too.
    fn compile_with(
        &self,
        code: &Code,
        base: &Path,
        out: &Path,
        tls: Option<&Path>,
    ) -> Result<(), Failure> {
        if let Some(runtime) = self.runtime {
            let objects: Vec<&Path> = [Some(runtime), tls].into_iter().flatten().collect();
            if self.compile_linked(code, base, out, &objects).is_ok() {
                return Ok(());
            }
            self.check_externs(code, base)?;
        }
        self.show_step("compiling");
        let c_file = with_suffix(base, ".c");
        write(&c_file, code.whole().as_bytes())?;
        let inputs: Vec<&Path> = [Some(c_file.as_path()), tls].into_iter().flatten().collect();
        let compiled = self.call(&[], &inputs, out);
        if compiled.is_err() && self.runtime.is_none() {
            self.check_externs(code, base)?;
        }
        compiled
    }

    /// Large programs are compiled in several parts at the same time.
    fn compile_linked(
        &self,
        code: &Code,
        base: &Path,
        out: &Path,
        libraries: &[&Path],
    ) -> Result<(), Failure> {
        if let Some(stored) = self.stored {
            let objects = self.link_parts(&stored.parts(), base, out, libraries)?;
            stored.keep_new(&objects);
            return Ok(());
        }
        let count = part_count(code.size(), self.total, self.cc);
        if count < 2 {
            self.show_step("compiling");
            let c_file = with_suffix(base, ".c");
            write(&c_file, code.whole().as_bytes())?;
            let inputs = [&[c_file.as_path()], libraries].concat();
            return self.call(&["-DDIF_RT_SHARED"], &inputs, out);
        }
        let parts = code.parts(count);
        let parts: Vec<Part> = parts.iter().map(|c| Part { c, object: None }).collect();
        self.link_parts(&parts, base, out, libraries).map(drop)
    }

    /// Compiles the parts without an object and links all; returns where the objects are.
    fn link_parts(
        &self,
        parts: &[Part],
        base: &Path,
        out: &Path,
        libraries: &[&Path],
    ) -> Result<Vec<PathBuf>, Failure> {
        let objects: Vec<PathBuf> = (0..parts.len())
            .map(|k| with_suffix(base, &format!("_{k}.o")))
            .collect();
        let missing = parts.iter().filter(|p| p.object.is_none()).count();
        if let (Some(name), 1..) = (self.shown_as, missing) {
            status_line::counted_step("compiling", name, 0, missing);
        }
        // the long ones first: none of them is left for the end, when most cores are idle
        let mut order: Vec<usize> = (0..parts.len()).collect();
        order.sort_by_key(|&k| std::cmp::Reverse(parts[k].c.len()));
        let compiled = par_map(parts.len(), |n| {
            let k = order[n];
            match parts[k].object {
                Some(object) => write(&objects[k], object),
                None => self.compile_part(parts[k].c, &objects[k]),
            }
        });
        compiled.into_iter().collect::<Result<(), Failure>>()?;
        let mut inputs: Vec<&Path> = objects.iter().map(PathBuf::as_path).collect();
        inputs.extend(libraries);
        self.show_step("linking");
        self.call(&[], &inputs, out)?;
        Ok(objects)
    }

    fn compile_part(&self, c: &str, object: &Path) -> Result<(), Failure> {
        let c_file = object.with_extension("c");
        write(&c_file, c.as_bytes())?;
        self.call(PART, &[&c_file], object)?;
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
        let source = inputs[0];
        let rule = with_suffix(out, ".d");
        let headers = self
            .headers
            .filter(|_| source.extension() == Some("c".as_ref()));
        if headers.is_some() {
            command.args(["-MD", "-MF"]).arg(&rule);
        }
        if !more.contains(&"-c") {
            command.args(self.link_flags).arg(LIBRARIES);
        }
        let cc = self.cc;
        let r = work::output(&mut command).map_err(|e| Failure {
            message: format!("cannot run the C compiler `{cc}`: {e}"),
            code: 2,
            diags: Vec::new(),
        })?;
        if r.status.success() {
            if let Some(headers) = headers {
                headers.add(&rule, source);
            }
            return Ok(());
        }
        let said = work::without_dir(&String::from_utf8_lossy(&r.stderr));
        Err(Failure {
            message: format!(
                "internal error: the C compiler `{cc}` rejected the generated code\n{said}"
            ),
            code: 3,
            diags: Vec::new(),
        })
    }
}

pub fn with_suffix(base: &Path, suffix: &str) -> PathBuf {
    let mut name = base.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

fn write(file: &Path, content: &[u8]) -> Result<(), Failure> {
    work::write(file, content).map_err(|e| Failure {
        message: work::without_dir(&format!("cannot write {}: {e}", file.display())),
        code: 2,
        diags: Vec::new(),
    })
}

/// tcc reads and translates at the same speed: parts only repeat the reading. The name is enough,
/// a wrong guess costs time and nothing else.
fn is_tcc(cc: &str) -> bool {
    let name = Path::new(cc).file_name().unwrap_or_default();
    name.to_string_lossy().contains("tcc")
}

/// The parts of `code` for the store; `None`: it is small, or for tcc, and stays one file.
pub fn parts_to_store(code: &Code, cc: &str) -> Option<Vec<String>> {
    match forced_count() {
        Some(count) => (count > 1).then(|| code.parts(count)),
        None if is_tcc(cc) => None,
        None => (code.size() >= 2 * PART_BYTES).then(|| code.stable_parts(STORED_PART_BYTES)),
    }
}

/// DIF_PARTS sets the number of parts for tests and measurements.
fn forced_count() -> Option<usize> {
    std::env::var("DIF_PARTS").ok()?.parse().ok()
}

/// A power of two, so that a growing program seldom moves its functions to other parts, and no
/// more parts than its share of the cores.
fn part_count(size: usize, total: usize, cc: &str) -> usize {
    if let Some(count) = forced_count() {
        return count;
    }
    if is_tcc(cc) {
        return 1;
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
