//! The C headers behind a program with `extern` blocks (R17): its entries in the store of `dif run`
//! are useless as soon as one of them changes.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use crate::cache::FileStates;

/// More folders in which the C compiler looks for headers.
const SEARCHED: &[&str] = &["CPATH", "C_INCLUDE_PATH"];
/// The clock of the file system is behind the clock of the system by up to one tick.
const TICK: Duration = Duration::from_millis(20);

/// Collects the files that the calls of the C compiler read.
pub struct Headers {
    started: SystemTime,
    /// `None`: a call did not say what it read.
    read: Mutex<Option<BTreeSet<PathBuf>>>,
}

impl Headers {
    pub fn new() -> Headers {
        Headers {
            started: SystemTime::now(),
            read: Mutex::new(Some(BTreeSet::new())),
        }
    }

    /// Adds the files of `rule`, which the C compiler wrote for `source` (`-MD`).
    pub fn add(&self, rule: &Path, source: &Path) {
        let named = std::fs::read_to_string(rule).map(|text| prerequisites(&text));
        let mut read = self.read.lock().expect("no thread panics with it");
        match (&mut *read, named) {
            (Some(read), Ok(named)) => read.extend(named.into_iter().filter(|p| p != source)),
            _ => *read = None,
        }
    }

    /// What the program depends on, for the headers called `names`. `None`: that is not known, or
    /// a header changed while the C compiler ran.
    pub fn states(self, names: &[&str]) -> Option<FileStates> {
        let mut paths = self.read.into_inner().ok()??;
        if !paths
            .iter()
            .all(|p| p.is_absolute() && is_older(p, self.started))
        {
            return None;
        }
        for variable in SEARCHED {
            let folders = std::env::var_os(variable).unwrap_or_default();
            for folder in std::env::split_paths(&folders).filter(|_| !folders.is_empty()) {
                if !folder.is_absolute() {
                    return None; // it depends on the current folder, which no entry knows
                }
                paths.extend(names.iter().filter_map(|n| place_of(&folder.join(n))));
            }
        }
        Some(FileStates::of(&paths))
    }
}

/// The folder that changes when somebody creates `file`: a header found before the present one.
fn place_of(file: &Path) -> Option<PathBuf> {
    let mut folders = file.ancestors().skip(1);
    folders.find(|f| f.is_dir()).map(Path::to_path_buf)
}

fn is_older(file: &Path, than: SystemTime) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(found) = std::fs::metadata(file) else {
        return false;
    };
    let changed = Duration::new(found.ctime().max(0) as u64, found.ctime_nsec() as u32);
    SystemTime::UNIX_EPOCH + changed + TICK < than
}

/// The files behind the `:` of a rule of `make`: `\` stands before a line break, a space or a `#`,
/// and `$$` is `$`.
fn prerequisites(rule: &str) -> Vec<PathBuf> {
    let files = rule.split_once(": ").map_or("", |r| r.1);
    let files = files.replace("\\\n", " ").replace("$$", "$");
    let files = files.replace("\\ ", "\0").replace("\\#", "#");
    let files = files.split_whitespace().map(|f| f.replace('\0', " "));
    files.map(PathBuf::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_names_its_files_with_escaped_characters() {
        let rule = "/tmp/a.o: /tmp/a.c /usr/math.h \\\n /my\\ headers/a\\#b.h \\\n  /x/$$y.h\n";
        let wanted = ["/tmp/a.c", "/usr/math.h", "/my headers/a#b.h", "/x/$y.h"];
        assert_eq!(prerequisites(rule), wanted.map(PathBuf::from));
    }
}
