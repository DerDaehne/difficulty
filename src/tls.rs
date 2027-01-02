//! The object with TLS for programs that speak https: the one that `build.rs` made, or one built
//! here from the same source where that does not fit, which is kept in the store.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::cache::{Cache, FileStates};
use crate::{cc_identity, tls_build, work};

/// Empty if `dif` was built without a C compiler or for another kind of machine.
const OBJECT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/dif_tls.o"));
/// The source, packed by `build.rs`.
const SOURCE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/tls_source"));

/// Writes the object that `dif` carries into `dir`, if it has one; once for all programs of this run.
pub fn carried(dir: &Path) -> Option<&'static Path> {
    static WRITTEN: OnceLock<Option<PathBuf>> = OnceLock::new();
    let write = || {
        // for tests: as if it did not fit
        if std::env::var_os("DIF_TLS_BUILD").is_some() {
            return None;
        }
        let object = dir.join("dif_tls.o");
        (!OBJECT.is_empty() && std::fs::write(&object, OBJECT).is_ok()).then_some(object)
    };
    WRITTEN.get_or_init(write).as_deref()
}

/// The object made by `cc`: from the store, else built, which takes some seconds; once as well.
pub fn built(cc: &str, dir: &Path) -> Result<&'static Path, String> {
    static BUILT: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    let built = BUILT.get_or_init(|| stored_or_new(cc, dir));
    built.as_deref().map_err(String::clone)
}

fn stored_or_new(cc: &str, dir: &Path) -> Result<PathBuf, String> {
    let object = dir.join("dif_tls_built.o");
    let store = cc_identity::known_before(cc).and_then(|identity| {
        // it names this `dif` too, so another version of the library is built anew
        Some((Cache::open()?, format!("tls\n{identity}").into_bytes()))
    });
    if let Some(kept) = store.as_ref().and_then(|(cache, key)| cache.load(key)) {
        std::fs::write(&object, kept).map_err(|e| e.to_string())?;
        return Ok(object);
    }
    let folder = dir.join("tls");
    let made = unpack(&folder).map_err(|e| e.to_string());
    let made = made
        .and_then(|()| tls_build::build(cc, &[], &folder, &folder, &object, work::cores()))
        .map_err(|said| work::without_dir(&said));
    let _ = std::fs::remove_dir_all(&folder);
    made?;
    if let (Some((cache, key)), Ok(bytes)) = (store, std::fs::read(&object)) {
        cache.save(&key, &FileStates::of(&Default::default()), &bytes);
    }
    Ok(object)
}

/// Writes the source below `folder`.
fn unpack(folder: &Path) -> std::io::Result<()> {
    for (name, content) in files(&unpacked(SOURCE)) {
        let path = folder.join(name);
        std::fs::create_dir_all(path.parent().expect("it has a folder"))?;
        std::fs::write(path, content)?;
    }
    Ok(())
}

/// The names and contents of the files: `name`, `length` and the bytes of each.
fn files(all: &[u8]) -> Vec<(&str, &[u8])> {
    let mut found = Vec::new();
    let mut rest = all;
    while !rest.is_empty() {
        let (name, after) = line(rest);
        let (length, after) = line(after);
        let (content, after) = after.split_at(length.parse().expect("build.rs wrote a number"));
        found.push((name, content));
        rest = after;
    }
    found
}

fn line(text: &[u8]) -> (&str, &[u8]) {
    let end = text.iter().position(|&b| b == b'\n').expect("a whole line");
    let line = std::str::from_utf8(&text[..end]).expect("build.rs wrote a text");
    (line, &text[end + 1..])
}

/// The reverse of `packed` in `build.rs`: new bytes and repetitions of earlier ones take turns.
fn unpacked(mut packed: &[u8]) -> Vec<u8> {
    let mut all = Vec::new();
    while !packed.is_empty() {
        let new = number(&mut packed);
        let (bytes, rest) = packed.split_at(new);
        all.extend_from_slice(bytes);
        packed = rest;
        let (length, back) = (number(&mut packed), number(&mut packed));
        for _ in 0..length {
            all.push(all[all.len() - back]);
        }
    }
    all
}

/// Seven bits in each byte, the low ones first.
fn number(packed: &mut &[u8]) -> usize {
    let mut value = 0;
    for shift in (0..).step_by(7) {
        let byte = packed[0];
        *packed = &packed[1..];
        value |= usize::from(byte & 0x7F) << shift;
        if byte < 0x80 {
            break;
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_build_carries_the_object() {
        assert!(!OBJECT.is_empty());
    }

    #[test]
    fn the_packed_source_is_the_one_in_the_repository() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let all = unpacked(SOURCE);
        let files = files(&all);
        assert!(files.len() > 190, "{} files", files.len());
        for (name, content) in files {
            assert!(std::fs::read(root.join(name)).unwrap() == content, "{name}");
        }
    }
}
