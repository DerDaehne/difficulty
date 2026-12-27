//! The call of the C compiler for a generated program.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// `dif run` and `dif test` want the program soon: see DIF_QUICK_BUILD in the runtime.
pub const QUICK: &[&str] = &["-O1", "-DDIF_QUICK_BUILD"];

/// The compiled runtime (see `build.rs`); empty if `dif` was built without a C compiler.
const RUNTIME: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/dif_rt.o"));

/// Writes the compiled runtime into `dir`; `None`: programs have to bring their own.
pub fn write_runtime(dir: &Path) -> Option<PathBuf> {
    let object = dir.join("dif_rt.o");
    (!RUNTIME.is_empty() && std::fs::write(&object, RUNTIME).is_ok()).then_some(object)
}

/// Compiles `c_file` to `out`. With a `runtime` the C compiler sees only the program's own code.
/// If that fails (made for another machine or C library, say), it compiles the runtime along: only
/// what this second attempt says is about the program.
pub fn compile(
    cc: &str,
    flags: &[&str],
    c_file: &Path,
    out: &Path,
    runtime: Option<&Path>,
) -> std::io::Result<Output> {
    let attempt = |runtime: Option<&Path>| {
        Command::new(cc)
            .arg("-std=c11")
            .args(flags)
            .args(runtime.map(|_| "-DDIF_RT_SHARED"))
            .args(["-fno-strict-aliasing", "-ffp-contract=off", "-o"])
            .arg(out)
            .arg(c_file)
            .args(runtime)
            .arg("-lm")
            .output()
    };
    if runtime.is_some() {
        let linked = attempt(runtime)?;
        if linked.status.success() {
            return Ok(linked);
        }
    }
    attempt(None)
}
