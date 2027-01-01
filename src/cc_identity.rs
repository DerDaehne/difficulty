//! Which C compiler is this? `dif run` has to know it before each start, without the time that a
//! call of the compiler takes. So the first run asks the compiler once which files it uses, and
//! later runs only look whether one of them changed.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::cache::{file_state, FileStates};

/// For gcc and clang the version, and the commands for compiling and linking without running them:
/// they name the programs, libraries and folders behind a driver or a wrapper script. tcc, one
/// program, rejects that question and names its folders for the second.
pub const QUESTIONS: [&[&str]; 2] = [&["--version", "-###", "-x", "c", "-", "-lm"], &["-vv"]];

/// Variables that change what gcc, clang, the linker or a wrapper of them does.
const VARIABLES: &[&str] = &[
    "COMPILER_PATH",
    "CPATH",
    "C_INCLUDE_PATH",
    "DIF_PARTS",
    "GNUTARGET",
    "LDEMULATION",
    "LIBRARY_PATH",
    "MACOSX_DEPLOYMENT_TARGET",
    "PATH",
    "SDKROOT",
    "SOURCE_DATE_EPOCH",
];
const VARIABLE_GROUPS: &[&str] = &[
    "CCACHE_", "CCC_", "CLANG_", "COLLECT_", "DISTCC_", "GCC_", "LD_", "NIX_",
];
/// A new folder for each `nix develop`; it says nothing about the compiler.
const IGNORED: &str = "NIX_BUILD_TOP";

/// The C compiler `cc`, this `dif` and the environment, as far as they are known without a call;
/// `None` if one of them is not found.
pub fn known_before(cc: &str) -> Option<String> {
    let found = find(cc)?;
    let target = std::fs::canonicalize(&found).ok()?;
    let compiler = file_state(target.to_str()?)?;
    let dif = own_state()?;
    let variables = variables(std::env::vars_os());
    Some(format!("{:?}", (cc, found, compiler, dif, variables)))
}

/// The files and folders in the answer to one of the `QUESTIONS`; none: the compiler cannot be
/// recognised.
pub fn files_behind(answer: &str) -> FileStates {
    let mut paths = named_paths(answer);
    if !paths.is_empty() {
        // gcc looks for them in PATH if it has none of its own
        paths.extend(["as", "ld"].into_iter().filter_map(find));
    }
    FileStates::of(&paths)
}

/// Also inside of `-L/usr/lib`, `"-plugin-opt=/usr/…"` and `COMPILER_PATH=/usr/…:/usr/…`.
fn named_paths(answer: &str) -> BTreeSet<PathBuf> {
    let words = answer.split(|c: char| c.is_whitespace() || "\"':=,".contains(c));
    let paths = words.filter_map(|word| Some(&word[word.find('/')?..]));
    let named = paths.filter(|path| *path != "/").map(PathBuf::from);
    named.filter(|path| path.exists()).collect()
}

/// The running program itself, also when its file was replaced after the start.
fn own_state() -> Option<String> {
    file_state("/proc/self/exe").or_else(|| file_state(std::env::current_exe().ok()?.to_str()?))
}

fn variables(all: impl Iterator<Item = (OsString, OsString)>) -> Vec<(OsString, OsString)> {
    let counts = |name: &str| {
        let in_group = VARIABLE_GROUPS.iter().any(|group| name.starts_with(group));
        (in_group && name != IGNORED) || VARIABLES.contains(&name)
    };
    let mut chosen: Vec<_> = all
        .filter(|(name, _)| name.to_str().is_some_and(counts))
        .collect();
    chosen.sort();
    chosen
}

/// Where the system finds the command `name`.
fn find(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        return Some(name.into());
    }
    let folders = std::env::var_os("PATH")?;
    let mut files = std::env::split_paths(&folders).map(|folder| folder.join(name));
    files.find(|file| is_program(file))
}

fn is_program(file: &Path) -> bool {
    std::fs::metadata(file).is_ok_and(|f| f.is_file() && f.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_names_files_in_options_lists_and_quotes() {
        let folder = std::env::temp_dir().join(format!("dif-named-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let names = ["cc1", "plugin", "crt1.o", "first", "second", "unused"];
        let files = names.map(|name| folder.join(name).to_str().unwrap().to_string());
        for file in &files {
            std::fs::write(file, "").unwrap();
        }
        let [cc1, plugin, crt1, first, second, _] = &files;
        let answer = format!(
            " {cc1} -quiet / \"-plugin-opt={plugin}\" -L{crt1}\nCOMPILER_PATH={first}:{second}\n/no/such/file\n"
        );
        let found = named_paths(&answer);
        std::fs::remove_dir_all(&folder).unwrap();
        let wanted = [cc1, plugin, crt1, first, second].map(PathBuf::from);
        assert_eq!(found, BTreeSet::from(wanted));
    }

    #[test]
    fn an_answer_without_files_identifies_nothing() {
        assert!(files_behind("cc 1.0\n").is_empty());
    }

    #[test]
    fn only_variables_for_the_compiler_count() {
        let pair = |name: &str| (OsString::from(name), OsString::from("x"));
        let all = [
            "NIX_LDFLAGS",
            "TERM",
            "CPATH",
            "NIX_BUILD_TOP",
            "MY_CPATH",
            "GCC_EXEC_PREFIX",
        ];
        let chosen = variables(all.into_iter().map(pair));
        let wanted = ["CPATH", "GCC_EXEC_PREFIX", "NIX_LDFLAGS"];
        assert_eq!(chosen, wanted.map(pair));
    }
}
