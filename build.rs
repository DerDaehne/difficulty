//! Compiles the runtime (`rt/dif_rt.c`) into the object file that `dif run` and `dif test` link, and
//! TLS into the one for programs that speak https. Without a C compiler, or when `dif` is built for
//! another kind of machine, the objects are empty: `dif` compiles the runtime with every program
//! instead, and TLS once, from the source that it carries too.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "src/tls_build.rs"]
mod tls_build;

fn main() {
    for input in [
        "build.rs",
        "src/tls_build.rs",
        "mbedtls",
        "rt/dif_tls.c",
        "rt/dif_tls.h",
        "rt/dif_rt.c",
        "rt/dif_rt.h",
        "rt/dif_tcc.h",
        "rt/dif_unicode.h",
    ] {
        println!("cargo:rerun-if-changed={input}");
    }
    println!("cargo:rerun-if-env-changed=CC");
    let out = PathBuf::from(var("OUT_DIR"));
    let native = machine("HOST") == machine("TARGET");
    let source = tls_source();
    std::fs::write(out.join("tls_source"), packed(&source)).expect("OUT_DIR is writable");
    tls(native, &out);
    let object = std::fs::read(out.join("dif_tls.o")).expect("it was just written");
    let mut version = DefaultHasher::new();
    (source, object).hash(&mut version);
    println!("cargo:rustc-env=DIF_TLS_VERSION={:016x}", version.finish());
    let object = out.join("dif_rt.o");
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

fn tls(native: bool, out: &Path) {
    let object = out.join("dif_tls.o");
    let jobs = var("NUM_JOBS").parse().unwrap_or(1);
    for cc in compilers().iter().filter(|_| native) {
        match tls_build::build(cc, &[], Path::new("."), out, &object, jobs) {
            Ok(()) => return,
            Err(said) => println!(
                "cargo:warning={cc} could not compile TLS, the first https program starts slower: {}",
                said.lines().next().unwrap_or_default()
            ),
        }
    }
    std::fs::write(&object, []).expect("OUT_DIR is writable");
}

/// Each file that `tls_build` reads: its name, its length and its bytes.
fn tls_source() -> Vec<u8> {
    let mut names = vec![PathBuf::from("rt/dif_tls.c"), "rt/dif_tls.h".into()];
    sources_below(Path::new("mbedtls"), &mut names);
    names.sort();
    let mut all = Vec::new();
    for name in names {
        let content = std::fs::read(&name).expect("the file is there");
        all.extend(format!("{}\n{}\n", name.display(), content.len()).bytes());
        all.extend(content);
    }
    all
}

fn sources_below(folder: &Path, to: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).expect("the folder is there") {
        let path = entry.expect("its entries can be read").path();
        if path.is_dir() {
            sources_below(&path, to);
        } else if path.extension().is_some_and(|e| e == "c" || e == "h") {
            to.push(path);
        }
    }
}

/// How often the same four bytes are looked at for the longest repetition.
const TRIES: usize = 64;
/// A shorter repetition saves nothing.
const SHORTEST: usize = 6;

/// A fifth of the text: bytes that are new, then how many repeat and how far back (`src/tls.rs`
/// reads it).
fn packed(all: &[u8]) -> Vec<u8> {
    let mut places: HashMap<&[u8], Vec<usize>> = HashMap::new();
    let (mut packed, mut new, mut at) = (Vec::new(), 0, 0);
    while at < all.len() {
        let (length, from) = longest_repetition(all, at, &places);
        let step = if length < SHORTEST { 1 } else { length };
        if length >= SHORTEST {
            put(&all[new..at], length, at - from, &mut packed);
            new = at + length;
        }
        for k in at..(at + step).min(all.len().saturating_sub(4)) {
            places.entry(&all[k..k + 4]).or_default().push(k);
        }
        at += step;
    }
    put(&all[new..], 0, 0, &mut packed);
    packed
}

fn longest_repetition(
    all: &[u8],
    at: usize,
    places: &HashMap<&[u8], Vec<usize>>,
) -> (usize, usize) {
    let known = all.get(at..at + 4).and_then(|four| places.get(four));
    let same = |from: usize| {
        let pairs = all[from..].iter().zip(&all[at..]);
        pairs.take_while(|(a, b)| a == b).count()
    };
    let latest = known.into_iter().flatten().rev().take(TRIES);
    latest.map(|&from| (same(from), from)).max().unwrap_or_default()
}

fn put(new: &[u8], length: usize, back: usize, to: &mut Vec<u8>) {
    put_number(new.len(), to);
    to.extend(new);
    put_number(length, to);
    put_number(back, to);
}

fn put_number(mut value: usize, to: &mut Vec<u8>) {
    while value >= 0x80 {
        to.push(value as u8 | 0x80);
        value >>= 7;
    }
    to.push(value as u8);
}
