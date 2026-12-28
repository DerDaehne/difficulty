//! The store of `dif run`: results of the C compiler in the folder `dif` below the user's cache
//! folder. An entry holds its whole key, so a hit never rests on a hash. Whatever is wrong with
//! the folder or an entry only means that `dif` compiles.

use std::collections::BTreeSet;
use std::fs::{DirBuilder, File, Metadata, OpenOptions};
use std::hash::{DefaultHasher, Hasher};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const LIMIT: u64 = 200_000_000;
/// The lengths of content and key, then the checksum of everything before it.
const TRAILER: usize = 3 * 8;

extern "C" {
    fn geteuid() -> u32;
}

pub struct Cache {
    dir: PathBuf,
    limit: u64,
}

impl Cache {
    /// `None`: there is no folder from which it is safe to start programs.
    pub fn open() -> Option<Cache> {
        Cache::below(&user_folder()?, LIMIT)
    }

    /// Creates no more than `base` and `dif`: a home that does not exist stays missing.
    fn below(base: &Path, limit: u64) -> Option<Cache> {
        let dir = base.join("dif");
        for folder in [base, &dir] {
            let _ = DirBuilder::new().mode(0o700).create(folder);
        }
        let found = std::fs::symlink_metadata(&dir).ok()?;
        (found.is_dir() && is_private(&found)).then_some(Cache { dir, limit })
    }

    /// The content saved under `key`, if the files it depends on are still the same.
    pub fn load(&self, key: &[u8]) -> Option<Vec<u8>> {
        Some(self.load_with_files(key)?.0)
    }

    /// Also the files that the content depends on, as they are now.
    pub fn load_with_files(&self, key: &[u8]) -> Option<(Vec<u8>, FileStates)> {
        let (file, mut bytes) = read_private(&self.dir.join(file_name(key)))?;
        let entry = Entry::parse(&bytes)?;
        if entry.key != key || !entry.files.lines().all(is_unchanged) {
            return None;
        }
        let files = FileStates(entry.files.into());
        let length = entry.content.len();
        bytes.truncate(length);
        // the time of the last use, for `make_room`
        let _ = file.set_modified(SystemTime::now());
        Some((bytes, files))
    }

    /// `files`: a change of one of them makes the entry useless.
    pub fn save(&self, key: &[u8], files: &FileStates, content: &[u8]) {
        self.add(key, files, content);
        self.make_room();
    }

    /// For many entries at once: the last one is for `save`.
    pub fn add(&self, key: &[u8], files: &FileStates, content: &[u8]) {
        let bytes = entry_bytes(key, &files.0, content);
        if bytes.len() as u64 > self.limit {
            return;
        }
        let target = self.dir.join(file_name(key));
        let unfinished = target.with_extension(std::process::id().to_string());
        let saved = write_new(&unfinished, &bytes);
        if saved
            .and_then(|()| std::fs::rename(&unfinished, &target))
            .is_err()
        {
            let _ = std::fs::remove_file(&unfinished);
        }
    }

    /// Removes the entries that were not used for the longest time, unfinished ones included.
    fn make_room(&self) {
        let Ok(found) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let own = found
            .flatten()
            .filter(|e| is_own_name(&e.file_name().to_string_lossy()));
        let mut entries: Vec<(SystemTime, u64, PathBuf)> = own
            .filter_map(|e| {
                let file = e.metadata().ok()?;
                Some((file.modified().ok()?, file.len(), e.path()))
            })
            .collect();
        let mut total: u64 = entries.iter().map(|e| e.1).sum();
        entries.sort();
        for (_, size, path) in entries {
            if total <= self.limit {
                break;
            }
            let _ = std::fs::remove_file(path);
            total -= size;
        }
    }
}

/// What tells whether files or folders were changed or replaced; one line each.
#[derive(Clone)]
pub struct FileStates(String);

impl FileStates {
    pub fn of(paths: &BTreeSet<PathBuf>) -> FileStates {
        let lines = paths.iter().filter_map(|path| file_state(path.to_str()?));
        FileStates(lines.map(|line| line + "\n").collect())
    }

    /// The files of both.
    pub fn and(self, other: &FileStates) -> FileStates {
        let lines: BTreeSet<&str> = self.0.lines().chain(other.0.lines()).collect();
        FileStates(lines.into_iter().map(|line| format!("{line}\n")).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The change time is in it because nobody can set it back, unlike the time of the content.
pub fn file_state(path: &str) -> Option<String> {
    let file = std::fs::metadata(path).ok()?;
    Some(format!(
        "{} {} {}.{} {}.{} {path}",
        file.ino(),
        file.len(),
        file.mtime(),
        file.mtime_nsec(),
        file.ctime(),
        file.ctime_nsec(),
    ))
}

fn is_unchanged(line: &str) -> bool {
    let path = line.splitn(5, ' ').last().unwrap_or_default();
    file_state(path).is_some_and(|now| now == line)
}

/// `$XDG_CACHE_HOME` if it is an absolute path, else `$HOME/.cache`, like `os.cache_dir`.
fn user_folder() -> Option<PathBuf> {
    let absolute = |name: &str| {
        let path = PathBuf::from(std::env::var_os(name)?);
        path.is_absolute().then_some(path)
    };
    absolute("XDG_CACHE_HOME").or_else(|| Some(absolute("HOME")?.join(".cache")))
}

/// Only the user can have written it.
fn is_private(file: &Metadata) -> bool {
    file.uid() == unsafe { geteuid() } && file.mode() & 0o022 == 0
}

/// Reads a private file that is no link; what is checked is the file that was opened.
fn read_private(path: &Path) -> Option<(File, Vec<u8>)> {
    let named = std::fs::symlink_metadata(path).ok()?;
    if !named.is_file() {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let opened = file.metadata().ok()?;
    let is_same = (opened.dev(), opened.ino()) == (named.dev(), named.ino());
    if !is_same || !is_private(&opened) {
        return None;
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    Some((file, bytes))
}

/// `create_new` follows no link and touches no file that is already there.
fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut new = OpenOptions::new();
    let mut file = new.write(true).create_new(true).mode(0o600).open(path)?;
    file.write_all(bytes)
}

struct Entry<'a> {
    content: &'a [u8],
    key: &'a [u8],
    files: &'a str,
}

impl Entry<'_> {
    fn parse(bytes: &[u8]) -> Option<Entry<'_>> {
        let (body, trailer) = bytes.split_at_checked(bytes.len().checked_sub(TRAILER)?)?;
        let number = |k: usize| u64::from_le_bytes(trailer[k * 8..][..8].try_into().unwrap());
        if number(2) != checksum(&bytes[..bytes.len() - 8]) {
            return None;
        }
        let (content, rest) = body.split_at_checked(number(0) as usize)?;
        let (key, files) = rest.split_at_checked(number(1) as usize)?;
        let files = std::str::from_utf8(files).ok()?;
        Some(Entry {
            content,
            key,
            files,
        })
    }
}

fn entry_bytes(key: &[u8], files: &str, content: &[u8]) -> Vec<u8> {
    let mut bytes = [content, key, files.as_bytes()].concat();
    bytes.extend((content.len() as u64).to_le_bytes());
    bytes.extend((key.len() as u64).to_le_bytes());
    bytes.extend(checksum(&bytes).to_le_bytes());
    bytes
}

fn checksum(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    hasher.write(bytes);
    hasher.finish()
}

fn file_name(key: &[u8]) -> String {
    format!("{:016x}", checksum(key))
}

/// `<16 hex digits>`, and `.<process>` while it is written. No other file is ever removed.
fn is_own_name(name: &str) -> bool {
    let (hash, process) = name.split_once('.').unwrap_or((name, "0"));
    let is_hash = hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit());
    is_hash && !process.is_empty() && process.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let name = format!("dif-cache-{}-{name}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&folder).unwrap();
            Folder(folder)
        }

        fn cache(&self, limit: u64) -> Cache {
            Cache::below(&self.0, limit).unwrap()
        }

        fn names(&self) -> BTreeSet<String> {
            let found = std::fs::read_dir(self.0.join("dif")).unwrap();
            found
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn no_files() -> FileStates {
        FileStates(String::new())
    }

    fn set_age(cache: &Cache, name: &str, hours: u64) {
        let file = File::options()
            .write(true)
            .open(cache.dir.join(name))
            .unwrap();
        let then = SystemTime::now() - Duration::from_secs(hours * 3600);
        file.set_modified(then).unwrap();
    }

    /// 1 000 bytes with a key of one byte.
    const CONTENT: [u8; 999 - TRAILER] = [7; 999 - TRAILER];

    #[test]
    fn the_entry_that_was_not_used_for_the_longest_time_goes_first() {
        let folder = Folder::new("oldest");
        let cache = folder.cache(3_500);
        for (key, hours) in [(b"a", 5), (b"b", 4), (b"c", 3)] {
            cache.save(key, &no_files(), &CONTENT);
            set_age(&cache, &file_name(key), hours);
        }
        assert_eq!(folder.names().len(), 3);
        assert_eq!(cache.load(b"a"), Some(CONTENT.to_vec()));
        cache.save(b"d", &no_files(), &CONTENT);
        let left = [b"a", b"c", b"d"].map(|key| file_name(key));
        assert_eq!(folder.names(), BTreeSet::from(left));
    }

    #[test]
    fn unfinished_files_go_and_foreign_files_stay() {
        let folder = Folder::new("foreign");
        let cache = folder.cache(2_500);
        let unfinished = "0123456789abcdef.4711";
        let foreign = [
            "notes",
            "0123456789abcdef.txt",
            "0123456789abcdef.",
            "0123456789abcde",
        ];
        for name in [&[unfinished], &foreign[..]].concat() {
            std::fs::write(cache.dir.join(name), [0; 2_000]).unwrap();
            set_age(&cache, name, 9);
        }
        cache.save(b"a", &no_files(), &CONTENT);
        let mut left: BTreeSet<String> = foreign.map(String::from).into();
        left.insert(file_name(b"a"));
        assert_eq!(folder.names(), left);
    }

    #[test]
    fn an_entry_above_the_limit_is_not_kept_and_displaces_nothing() {
        let folder = Folder::new("large");
        let cache = folder.cache(1_500);
        cache.save(b"a", &no_files(), &CONTENT);
        cache.save(b"b", &no_files(), &[0; 1_500]);
        assert_eq!(folder.names(), BTreeSet::from([file_name(b"a")]));
    }

    #[test]
    fn an_entry_of_another_key_is_no_hit() {
        let folder = Folder::new("collision");
        let cache = folder.cache(LIMIT);
        cache.save(b"a", &no_files(), &CONTENT);
        let other = cache.dir.join(file_name(b"b"));
        std::fs::rename(cache.dir.join(file_name(b"a")), other).unwrap();
        assert_eq!(cache.load(b"b"), None);
    }

    #[test]
    fn a_new_file_is_not_written_through_a_link() {
        let folder = Folder::new("link");
        let (link, target) = (folder.0.join("link"), folder.0.join("target"));
        std::fs::write(&target, "mine").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(write_new(&link, b"other").is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"mine");
    }

    #[test]
    fn every_damaged_byte_and_every_missing_end_is_noticed() {
        let folder = Folder::new("damage");
        let cache = folder.cache(LIMIT);
        cache.save(b"key", &no_files(), b"content");
        let path = cache.dir.join(file_name(b"key"));
        let whole = std::fs::read(&path).unwrap();
        assert_eq!(cache.load(b"key"), Some(b"content".to_vec()));
        for k in 0..whole.len() {
            std::fs::write(&path, &whole[..k]).unwrap();
            assert_eq!(cache.load(b"key"), None, "{k} bytes");
            let mut damaged = whole.clone();
            damaged[k] ^= 1;
            std::fs::write(&path, &damaged).unwrap();
            assert_eq!(cache.load(b"key"), None, "byte {k}");
        }
    }

    #[test]
    fn a_changed_or_missing_file_ends_the_entry() {
        let folder = Folder::new("files");
        let cache = folder.cache(LIMIT);
        let paths = ["first", "with space"].map(|name| folder.0.join(name));
        for path in &paths {
            paths.iter().for_each(|p| std::fs::write(p, "old").unwrap());
            cache.save(b"a", &FileStates::of(&paths.clone().into()), b"x");
            assert_eq!(cache.load(b"a"), Some(b"x".to_vec()));
            std::fs::write(path, "longer").unwrap();
            assert_eq!(cache.load(b"a"), None);
            cache.save(b"a", &FileStates::of(&paths.clone().into()), b"x");
            std::fs::remove_file(path).unwrap();
            assert_eq!(cache.load(b"a"), None);
        }
    }
}
