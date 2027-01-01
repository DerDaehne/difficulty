//! Builds a program in parts, as `dif run` does with a large one.

use std::path::{Path, PathBuf};
use std::process::Command;

const COMMON: [&str; 3] = ["-std=c11", "-fno-strict-aliasing", "-ffp-contract=off"];

fn call(cc: &str, flags: &[&str], args: &[&Path], what: &str) {
    let r = Command::new(cc)
        .args(COMMON)
        .args(flags)
        .args(args)
        .output()
        .expect("a C compiler is needed for these tests");
    let errors = String::from_utf8_lossy(&r.stderr);
    assert!(r.status.success(), "{what}: {errors}");
}

/// The runtime as an object file in `dir`, made with `flags`; for tcc by another compiler, as in
/// `build.rs`.
pub fn runtime(cc: &str, flags: &[&str], dir: &Path) -> PathBuf {
    let cc = if cc.ends_with("tcc") { "cc" } else { cc };
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("rt/dif_rt.c");
    let object = dir.join("dif_rt.o");
    let output = [
        Path::new("-fPIE"),
        Path::new("-c"),
        Path::new("-o"),
        &object,
    ];
    call(cc, flags, &[&output[..], &[&source]].concat(), "runtime");
    object
}

/// Compiles every part with all warnings as errors and links them to `dir/program`.
pub fn build(cc: &str, flags: &[&str], parts: &[String], runtime: &Path, dir: &Path) -> PathBuf {
    let flags = [flags, &["-Wall", "-Wextra", "-Werror", "-DDIF_RT_SHARED"]].concat();
    let mut objects = Vec::new();
    for (k, c) in parts.iter().enumerate() {
        let (c_file, object) = (dir.join(format!("{k}.c")), dir.join(format!("{k}.o")));
        std::fs::write(&c_file, c).unwrap();
        let args = [Path::new("-c"), Path::new("-o"), &object, &c_file];
        call(cc, &flags, &args, &c_file.display().to_string());
        objects.push(object);
    }
    let program = dir.join("program");
    let mut args = vec![Path::new("-o"), &program];
    args.extend(objects.iter().map(PathBuf::as_path));
    args.extend([runtime, Path::new("-lm")]);
    call(cc, &flags, &args, "link");
    program
}
