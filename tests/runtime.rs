//! Runs the C tests of the runtime library `rt/dif_rt.h` (`tests/rt/*.c`).
//!
//! Each file is compiled with `-std=c11 -Wall -Wextra -Werror` and run: with the C compiler of the
//! driver (`$CC`, else cc/gcc/clang), with gcc and clang when they exist, with both of those once
//! more as `dif run` and `dif test` compile (linked to `rt/dif_rt.c`; without it,
//! `DIF_QUICK_BUILD`), and once with AddressSanitizer +
//! UndefinedBehaviorSanitizer including the leak check. `perf*.c` runs only
//! optimized and without sanitizers.

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn works(cc: &str) -> bool {
    Command::new(cc)
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Same choice as the driver: `$CC`, else cc, gcc, clang.
fn default_cc() -> String {
    if let Ok(cc) = std::env::var("CC") {
        if !cc.is_empty() {
            return cc;
        }
    }
    ["cc", "gcc", "clang"]
        .iter()
        .find(|c| works(c))
        .expect("no C compiler found (set CC)")
        .to_string()
}

fn sources(perf: bool) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(root().join("tests/rt"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "c"))
        .filter(|p| p.file_name().unwrap().to_str().unwrap().starts_with("perf") == perf)
        .collect();
    v.sort();
    v
}

/// Compiles and runs every source file; collects all failures into one panic.
fn run_all(tag: &str, cc: &str, flags: &[&str], perf: bool) {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("rt-{tag}"));
    std::fs::create_dir_all(&tmp).unwrap();
    let mut bad = String::new();
    for src in sources(perf) {
        let name = src.file_stem().unwrap().to_str().unwrap().to_string();
        let exe = tmp.join(&name);
        let cr = Command::new(cc)
            .args([
                "-std=c11",
                "-D_XOPEN_SOURCE=700",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-g",
            ])
            .args(flags)
            .arg("-I")
            .arg(root().join("rt"))
            .arg(&src)
            .arg("-lm")
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        if !cr.status.success() {
            bad += &format!(
                "[{tag}] {name}: compile failed\n{}\n",
                String::from_utf8_lossy(&cr.stderr)
            );
            continue;
        }
        let rr = Command::new(&exe)
            .current_dir(root().join("tests/rt"))
            .env("DIF_TEST_TMP", &tmp)
            .env("ASAN_OPTIONS", "detect_leaks=1:abort_on_error=0")
            .output()
            .unwrap();
        if !rr.status.success() {
            bad += &format!(
                "[{tag}] {name}: {}\n{}{}\n",
                rr.status,
                String::from_utf8_lossy(&rr.stdout),
                String::from_utf8_lossy(&rr.stderr)
            );
        }
    }
    assert!(bad.is_empty(), "{bad}");
}

#[test]
fn strict_default_compiler() {
    run_all("cc", &default_cc(), &["-O2"], false);
}

#[test]
fn strict_gcc() {
    if works("gcc") {
        run_all("gcc", "gcc", &["-O2"], false);
    } else {
        eprintln!("gcc not found, skipped");
    }
}

#[test]
fn strict_clang() {
    if works("clang") {
        run_all("clang", "clang", &["-O2"], false);
    } else {
        eprintln!("clang not found, skipped (nix shell nixpkgs#clang)");
    }
}

#[test]
fn strict_tcc() {
    if works("tcc") {
        run_all("tcc", "tcc", &[], false);
    } else {
        eprintln!("tcc not found, skipped (nix shell nixpkgs#tinycc)");
    }
}

const QUICK_BUILD: &[&str] = &["-O1", "-DDIF_QUICK_BUILD"];

#[test]
fn quick_build_gcc() {
    if works("gcc") {
        run_all("quick-gcc", "gcc", QUICK_BUILD, false);
    } else {
        eprintln!("gcc not found, skipped");
    }
}

#[test]
fn quick_build_clang() {
    if works("clang") {
        run_all("quick-clang", "clang", QUICK_BUILD, false);
    } else {
        eprintln!("clang not found, skipped (nix shell nixpkgs#clang)");
    }
}

/// One object of the runtime (`rt/dif_rt.c`), linked into programs of two C files.
fn run_linked(object_cc: &str, cc: &str) {
    if !works(object_cc) || !works(cc) {
        eprintln!("{object_cc} or {cc} not found, skipped");
        return;
    }
    let tag = format!("linked-{object_cc}-{cc}");
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR")).join(&tag);
    std::fs::create_dir_all(&tmp).unwrap();
    let object = tmp.join("dif_rt.o");
    let made = Command::new(object_cc)
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-O2", "-fPIE"])
        .args(["-c", "-o"])
        .args([&object, &root().join("rt/dif_rt.c")])
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&made.stderr);
    assert!(made.status.success(), "[{tag}] {errors}");
    let second = tmp.join("second.c");
    let text = "static const char *const dif_file = \"main.dif\";\n#include \"dif_rt.h\"\n";
    std::fs::write(&second, text).unwrap();
    let (object, second) = (object.to_str().unwrap(), second.to_str().unwrap());
    let flags = ["-O1", "-DDIF_RT_SHARED", second, object];
    run_all(&tag, cc, &flags, false);
}

#[test]
fn linked_runtime_gcc_into_gcc() {
    run_linked("gcc", "gcc");
}

#[test]
fn linked_runtime_gcc_into_clang() {
    run_linked("gcc", "clang");
}

#[test]
fn linked_runtime_gcc_into_tcc() {
    run_linked("gcc", "tcc");
}

#[test]
fn linked_runtime_clang_into_gcc() {
    run_linked("clang", "gcc");
}

#[test]
fn linked_runtime_clang_into_clang() {
    run_linked("clang", "clang");
}

/// The runtime itself must be leak free: LSan stays on. `-fno-wrapv` is needed because the gcc
/// wrapper of `nix develop` adds `-fno-strict-overflow` (hardening `strictoverflow`), which
/// implies `-fwrapv`, and gcc then skips the UBSan check of left shifts (shift-base).
#[test]
fn sanitizers() {
    run_all(
        "asan",
        &default_cc(),
        &[
            "-O1",
            "-fno-wrapv",
            "-fsanitize=address,undefined",
            "-fno-sanitize-recover=all",
        ],
        false,
    );
}

#[test]
fn sanitizers_clang() {
    if works("clang") {
        run_all(
            "asan-clang",
            "clang",
            &[
                "-O1",
                "-fno-wrapv",
                "-fsanitize=address,undefined",
                "-fno-sanitize-recover=all",
            ],
            false,
        );
    } else {
        eprintln!("clang not found, skipped");
    }
}

#[test]
fn performance() {
    run_all("perf", &default_cc(), &["-O2"], true);
}
