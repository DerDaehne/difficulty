//! The object files of a large program in the store of `dif run`, one entry for each part. The key
//! is the whole C of the part and how it is compiled, so what an object file does cannot depend on
//! anything that changed. After a small change only the parts with another text are compiled.

use std::path::PathBuf;
use std::sync::OnceLock;

use crate::c_compiler::{part_key, parts_to_store, Part, QUICK};
use crate::cache::{Cache, FileStates};
use crate::dif_test::par_map;
use dif::Code;

struct StoredPart {
    /// Ends in the C of the part.
    key: String,
    /// The object file and the files it depends on.
    found: Option<(Vec<u8>, FileStates)>,
}

pub struct StoredParts {
    parts: Vec<StoredPart>,
    c_start: usize,
    /// Which parts were compiled, with their object files.
    new: OnceLock<Vec<(usize, Vec<u8>)>>,
}

impl StoredParts {
    /// `None`: `code` stays one file. `compiler` is what is known about `cc`.
    pub fn load(code: &Code, cache: &Cache, cc: &str, compiler: &str) -> Option<StoredParts> {
        let start = part_key(compiler, QUICK);
        let texts = parts_to_store(code, cc)?;
        let parts = par_map(texts.len(), |k| {
            let key = [start.as_str(), &texts[k]].concat();
            let found = cache.load_with_files(key.as_bytes());
            StoredPart { key, found }
        });
        Some(StoredParts {
            parts,
            c_start: start.len(),
            new: OnceLock::new(),
        })
    }

    /// The files that a part depends on, those of the C compiler among them, if a part tells them:
    /// they are still the same. A part with other headers of `extern` blocks is compiled, which
    /// tells those.
    pub fn known_files(&self) -> Option<FileStates> {
        let mut found = self.parts.iter().filter_map(|p| p.found.as_ref());
        found.next().map(|(_, files)| files.clone())
    }

    pub fn parts(&self) -> Vec<Part<'_>> {
        let parts = self.parts.iter().map(|p| Part {
            c: &p.key[self.c_start..],
            object: p.found.as_ref().map(|(object, _)| object.as_slice()),
        });
        parts.collect()
    }

    /// Takes the `objects` that the store does not have, once they made a program.
    pub fn keep_new(&self, objects: &[PathBuf]) {
        let missing = (0..objects.len()).filter(|&k| self.parts[k].found.is_none());
        let new = missing.filter_map(|k| Some((k, std::fs::read(&objects[k]).ok()?)));
        let _ = self.new.set(new.collect());
    }

    /// Does not clean up: an entry for the whole program follows.
    pub fn save(&self, cache: &Cache, files: &FileStates) {
        let new = self.new.get().map_or(&[][..], Vec::as_slice);
        par_map(new.len(), |n| {
            let (k, object) = &new[n];
            cache.add(self.parts[*k].key.as_bytes(), files, object);
        });
    }
}
