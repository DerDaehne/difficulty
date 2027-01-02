//! Makes the object for TLS: `rt/dif_tls.c` with the library in `mbedtls/`. `build.rs` does it for
//! `dif` itself, and `dif` where that object does not fit (`src/tls.rs`), so this file uses nothing
//! of either.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const GLUE: &str = "rt/dif_tls.c";
const LIBRARY: &str = "mbedtls/src";
const INCLUDES: &[&str] = &[
    "mbedtls",
    "rt",
    "mbedtls/src/include",
    "mbedtls/src/library",
    "mbedtls/src/tf-psa-crypto/include",
    "mbedtls/src/tf-psa-crypto/core",
    "mbedtls/src/tf-psa-crypto/dispatch",
    "mbedtls/src/tf-psa-crypto/extras",
    "mbedtls/src/tf-psa-crypto/platform",
    "mbedtls/src/tf-psa-crypto/utilities",
    "mbedtls/src/tf-psa-crypto/drivers/builtin/include",
    "mbedtls/src/tf-psa-crypto/drivers/builtin/src",
];
/// Hidden names never meet those of another copy of the library that a program links.
const FLAGS: &[&str] = &[
    "-std=c11",
    "-D_GNU_SOURCE",
    "-O2",
    "-fPIE",
    "-fvisibility=hidden",
    "-fstack-protector-strong",
    "-ffunction-sections",
    "-fdata-sections",
    "-U_FORTIFY_SOURCE",
    "-D_FORTIFY_SOURCE=0",
    "-DMBEDTLS_CONFIG_FILE=\"tls_config.h\"",
    "-DTF_PSA_CRYPTO_CONFIG_FILE=\"crypto_config.h\"",
];

/// Compiles all below `root` with `jobs` processes at once and puts one object at `out`; the single
/// ones stay in `work`. The error is what the compiler said.
pub fn build(
    cc: &str,
    more: &[&str],
    root: &Path,
    work: &Path,
    out: &Path,
    jobs: usize,
) -> Result<(), String> {
    let mut sources = vec![root.join(GLUE)];
    c_files(&root.join(LIBRARY), &mut sources).map_err(|e| e.to_string())?;
    sources[1..].sort();
    let objects: Vec<PathBuf> = (0..sources.len())
        .map(|k| work.join(format!("tls_{k}.o")))
        .collect();
    let next = AtomicUsize::new(0);
    let worker = || -> Result<(), String> {
        loop {
            let k = next.fetch_add(1, Ordering::Relaxed);
            let Some(source) = sources.get(k) else {
                return Ok(());
            };
            let mut command = Command::new(cc);
            command.args(FLAGS).args(more);
            command.args(
                INCLUDES
                    .iter()
                    .map(|i| format!("-I{}", root.join(i).display())),
            );
            run(command.arg("-c").arg(source).arg("-o").arg(&objects[k]))?;
        }
    };
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..jobs.max(1)).map(|_| scope.spawn(worker)).collect();
        let ended = workers.into_iter().map(|w| w.join().expect("no panic"));
        ended.collect::<Result<(), String>>()
    })?;
    merge(cc, &objects, out)
}

/// One object of all; without the parts that nobody reaches where the linker can do that.
fn merge(cc: &str, objects: &[PathBuf], out: &Path) -> Result<(), String> {
    let small = [
        "-Wl,--gc-sections",
        "-Wl,-u,dif_tls_start",
        "-Wl,-e,dif_tls_start",
        "-Wl,-S",
    ];
    let link = |more: &[&str]| {
        let mut command = Command::new(cc);
        command.args(["-r", "-nostdlib"]).args(more).arg("-o");
        run(command.arg(out).args(objects))
    };
    link(&small).or_else(|_| link(&[]))
}

fn run(command: &mut Command) -> Result<(), String> {
    let out = command.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    Err(String::from_utf8_lossy(&out.stderr).into_owned())
}

fn c_files(folder: &Path, to: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            c_files(&path, to)?;
        } else if path.extension().is_some_and(|e| e == "c") {
            to.push(path);
        }
    }
    Ok(())
}
