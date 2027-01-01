//! Compiles the runtime (`rt/dif_rt.c`) into the object file that `dif run` and `dif test` link.
//! Without a C compiler, or when `dif` is built for another kind of machine, the object is empty and
//! `dif` compiles the runtime with every program instead.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    for input in [
        "build.rs",
        "rt/dif_rt.c",
        "rt/dif_rt.h",
        "rt/dif_tcc.h",
        "rt/dif_unicode.h",
    ] {
        println!("cargo:rerun-if-changed={input}");
    }
    println!("cargo:rerun-if-env-changed=CC");
    let object = PathBuf::from(var("OUT_DIR")).join("dif_rt.o");
    let native = machine("HOST") == machine("TARGET");
    if native && compilers().iter().any(|cc| compile(cc, &object)) {
        return;
    }
    if native {
        println!("cargo:warning=no C compiler could compile the runtime: `dif run` starts slower");
    }
    std::fs::write(&object, []).expect("OUT_DIR is writable");
}

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

/// `x86_64` and `linux`: `dif` itself may use another C library than the programs. Where theirs is not
/// that of the object, it does not link (`dif_init`), and `dif` compiles the runtime along.
fn machine(which: &str) -> (String, bool) {
    let triple = var(which);
    let architecture = triple.split('-').next().unwrap_or_default();
    (architecture.to_string(), triple.contains("-linux-"))
}

/// First the choice of `dif` itself, `$CC`; the others stand in for tcc (rt/dif_rt.c).
fn compilers() -> Vec<String> {
    let mut all = vec![var("CC")];
    all.extend(["cc", "gcc", "clang"].map(String::from));
    all.retain(|cc| !cc.is_empty());
    all
}

/// `-fPIE` links into programs with and without a fixed address; without the checks that some
/// systems turn on, the object also fits an older glibc.
fn compile(cc: &str, object: &Path) -> bool {
    let out = Command::new(cc)
        .args(["-std=c11", "-O2", "-fPIE", "-fno-stack-protector"])
        .args(["-U_FORTIFY_SOURCE", "-D_FORTIFY_SOURCE=0"])
        .args(["-fno-strict-aliasing", "-ffp-contract=off"])
        .args(["-DDIF_RT_KEPT", "-c", "-o"])
        .arg(object)
        .arg("rt/dif_rt.c")
        .output();
    out.is_ok_and(|o| o.status.success())
}
