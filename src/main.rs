use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Instant;

use dif::diag::Diag;
use headers::Headers;
use part_store::StoredParts;
use term::{count, failure, plain, Stream, Style, Text};

mod c_compiler;
mod cache;
mod cc_identity;
mod char_table;
mod dif_test;
mod doc_page;
mod excerpt;
mod extern_check;
mod fix_diff;
mod fmt_files;
mod headers;
mod part_store;
mod status_line;
mod term;
mod tls;
mod tls_build;
mod work;

/// Command, arguments and what it does; the last only in a terminal.
const COMMANDS: &[(&str, &str, &str)] = &[
    (
        "check",
        "[--json] [--hints] <file.dif>",
        "report the errors",
    ),
    (
        "fix",
        "[--hints] <file.dif | dir>",
        "correct what has one clear fix",
    ),
    (
        "fmt",
        "[--check] <file.dif | dir | ->",
        "lay out the source",
    ),
    ("run", "<file.dif> [args]", "compile and start"),
    (
        "build",
        "<file.dif> [-o <output>]",
        "compile to a native program",
    ),
    ("test", "[path] [filter] [--all] [--json]", "run the tests"),
    ("doc", "[name]", "look up a module, type or function"),
    ("llms", "", "print the short guide to the language"),
    ("version", "", "print the version"),
];

fn main() -> ExitCode {
    let mut own: Vec<OsString> = std::env::args_os().skip(1).collect();
    // `run` has no options: what follows its file is the program's
    let is_run = own.first().is_some_and(|command| command == "run");
    let program = own.split_off(if is_run { own.len().min(2) } else { own.len() });
    // panics on an argument that is not UTF-8, like `std::env::args`
    let args: Vec<String> = own.into_iter().map(|a| a.into_string().unwrap()).collect();
    let result = match args.first().map(String::as_str) {
        Some("check") => check(&args[1..]),
        Some("fix") => fix(&args[1..]),
        Some("fmt") => fmt_files::run(&args[1..]),
        Some("run") => run(&args[1..], &program),
        Some("build") => build(&args[1..]),
        Some("test") => dif_test::run(&args[1..], usage, find_cc, work_dir, report),
        Some("doc") => doc_page::run(&args[1..], usage),
        Some("llms") if args.len() == 1 => {
            doc_page::reference();
            Ok(ExitCode::SUCCESS)
        }
        Some("version" | "--version" | "-v") => {
            version();
            Ok(ExitCode::SUCCESS)
        }
        _ => Err(usage("")),
    };
    status_line::end();
    result.unwrap_or_else(|code| code)
}

fn version() {
    let version = env!("CARGO_PKG_VERSION");
    let Some(look) = Stream::Out.look() else {
        println!("dif {version}");
        return;
    };
    let mut text = Text::new(look);
    text.put(Style::Strong, "dif").put(Style::Plain, " ");
    text.put(Style::Plain, version).end_line();
    term::print(Stream::Out, text);
}

fn usage(msg: &str) -> ExitCode {
    if !msg.is_empty() {
        failure(msg);
    }
    match Stream::Err.look() {
        Some(look) => term::print(Stream::Err, usage_text(Text::new(look))),
        None => eprintln!("{}", plain_usage()),
    }
    ExitCode::from(2)
}

fn plain_usage() -> String {
    let line = |(command, args, _): &(&str, &str, &str)| {
        let line = format!("dif {command} {args}");
        line.trim_end().to_string()
    };
    let lines: Vec<String> = COMMANDS.iter().map(line).collect();
    format!("usage: {}", lines.join("\n       "))
}

fn usage_text(mut text: Text) -> Text {
    const ARGS: usize = 34;
    let has_room = text.look.columns >= 80;
    text.put(Style::Strong, "usage:").end_line();
    for (command, args, what) in COMMANDS {
        text.put(Style::Plain, "  dif ")
            .put(Style::Strong, &format!("{command:<8}"));
        if has_room {
            text.put(Style::Plain, &format!("{args:<ARGS$}"))
                .put(Style::Minor, what);
        } else {
            text.put(Style::Plain, args);
        }
        text.end_line();
    }
    text
}

/// Options of one command: the file, `--json` and `-o <output>` where allowed.
struct Opts {
    file: String,
    json: bool,
    hints: bool,
    out: Option<String>,
}

fn opts(args: &[String], json_ok: bool, out_ok: bool) -> Result<Opts, ExitCode> {
    let mut o = Opts {
        file: String::new(),
        json: false,
        hints: false,
        out: None,
    };
    let mut files = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--json" if json_ok => o.json = true,
            "--hints" if json_ok => o.hints = true,
            "-o" if out_ok => {
                o.out = Some(
                    it.next()
                        .ok_or_else(|| usage("-o needs a file name"))?
                        .clone(),
                )
            }
            s if s.starts_with('-') => return Err(usage(&format!("unknown option {s}"))),
            _ => files.push(a.clone()),
        }
    }
    match files.as_slice() {
        [f] => o.file = f.clone(),
        _ => return Err(usage("")),
    }
    if o.json {
        term::write_for_machines();
    }
    Ok(o)
}

fn read(file: &str) -> Result<Vec<u8>, ExitCode> {
    std::fs::read(file).map_err(|e| {
        failure(&format!("cannot read {file}: {e}"));
        ExitCode::from(2)
    })
}

/// The diagnostics of the program that starts with `start`.
fn report(diags: &[Diag], json: bool, start: &dif::Start) {
    if let (false, Some(look)) = (json, Stream::Err.look()) {
        return excerpt::print(diags, start, look);
    }
    for d in diags {
        if json {
            println!("{}", d.json());
        } else {
            eprintln!("{}", d.render());
        }
    }
}

fn is_error(d: &Diag) -> bool {
    d.severity() != "note"
}

/// `2 errors`, `1 note`; what there is none of is left out.
fn counts(diags: &[Diag]) -> Vec<(Style, String)> {
    let errors = diags.iter().filter(|d| is_error(d)).count();
    let notes = diags.len() - errors;
    let mut facts = Vec::new();
    if errors > 0 {
        facts.push((Style::Bad, count(errors, "error")));
    }
    if notes > 0 {
        facts.push(plain(count(notes, "note")));
    }
    facts
}

/// The last line for the diagnostics of one start file.
fn close_check(diags: &[Diag], file: &str) {
    let has_errors = diags.iter().any(is_error);
    let mut facts = counts(diags);
    if !has_errors {
        facts.insert(0, plain("no errors"));
        facts.insert(0, (Style::Strong, file.to_string()));
    }
    // `dif fix` leaves the other files of the program alone
    let is_fixable = |d: &&Diag| d.fix.is_some() && *d.file == *file;
    let fixable = diags.iter().filter(is_fixable).count();
    if fixable > 0 {
        let hints = if has_errors { "" } else { "--hints " };
        let file = term::shell_word(file);
        facts.push(plain(format!(
            "{fixable} can be fixed with dif fix {hints}{file}"
        )));
    }
    term::closing(!has_errors, &facts);
}

fn check(args: &[String]) -> Result<ExitCode, ExitCode> {
    let o = opts(args, true, false)?;
    status_line::step("checking", &o.file);
    let bytes = read(&o.file)?;
    let start = dif::Start::single(&o.file, &bytes);
    let diags = dif::check_program(&start, &dif::Disk, o.hints).diags;
    report(&diags, o.json, &start);
    close_check(&diags, &o.file);
    // hints are notes: they do not fail the check
    Ok(if diags.iter().any(is_error) {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

/// `dif fix [--hints] <file | dir>`: applies the fixes of the diagnostics (spec §0.3a).
/// Every file is written before the first diagnostic of the end state is reported.
fn fix(args: &[String]) -> Result<ExitCode, ExitCode> {
    let (mut hints, mut paths) = (false, Vec::new());
    for a in args {
        match a.as_str() {
            "--hints" => hints = true,
            s if s.starts_with('-') => return Err(usage(&format!("unknown option {s}"))),
            _ => paths.push(a),
        }
    }
    let [path] = paths.as_slice() else {
        return Err(usage(""));
    };
    let mut files = Vec::new();
    dif_test::collect(Path::new(path), &mut files).map_err(|e| {
        failure(&format!("cannot read {path}: {e}"));
        ExitCode::from(2)
    })?;
    files.sort();
    let base = dif_test::folder_base(path);
    let mut files: Vec<FixFile> = files.into_iter().map(FixFile::new).collect();
    // 2 beats 1 beats 0; notes do not fail, as in `dif check`
    let mut code = fix_all(&mut files, base.as_deref(), hints);
    let mut reported = dif::Reported::default();
    // the last line says it for a single file
    let is_named = files.len() > 1 || !term::shows_both_streams();
    for f in files.iter().filter(|f| f.fixed > 0) {
        show_fixed(f, is_named);
    }
    let mut left = Vec::new();
    for f in files.iter().filter(|f| !f.failed) {
        let diags = match std::fs::read(&f.path) {
            Ok(bytes) => {
                let start = f.start(&bytes, base.as_deref());
                status_line::step("checking", &f.name);
                let checked = dif::check_program(&start, &dif::Disk, hints);
                let diags = reported.news(checked);
                report(&diags, false, &start);
                diags
            }
            Err(e) => {
                failure(&format!("cannot read {}: {e}", f.name));
                code = 2;
                continue;
            }
        };
        if diags.iter().any(is_error) {
            code = code.max(1);
        }
        left.extend(diags);
    }
    close_fix(files.iter().map(|f| f.fixed).sum(), &left, code);
    Ok(ExitCode::from(code))
}

fn close_fix(fixed: usize, left: &[Diag], code: u8) {
    let mut facts = vec![match fixed {
        0 => plain("nothing to fix"),
        n => plain(format!("{n} fixed")),
    }];
    if code == 0 {
        facts.push(plain(if fixed > 0 {
            "no errors left"
        } else {
            "no errors"
        }));
    }
    for (style, count) in counts(left) {
        facts.push((style, format!("{count} left")));
    }
    term::closing(code == 0, &facts);
}

struct FixFile {
    path: PathBuf,
    /// As messages name it, without a leading `./`.
    name: String,
    fixed: usize,
    failed: bool,
    /// The content before the first write and after the last one.
    written: Option<(Vec<u8>, String)>,
}

impl FixFile {
    fn new(path: PathBuf) -> Self {
        let name = path.strip_prefix("./").unwrap_or(&path);
        FixFile {
            name: name.display().to_string(),
            path,
            fixed: 0,
            failed: false,
            written: None,
        }
    }

    fn start<'a>(&'a self, bytes: &'a [u8], base: Option<&'a str>) -> dif::Start<'a> {
        dif::Start {
            path: &self.name,
            bytes,
            base,
        }
    }
}

/// The changed lines of a written file and its `fixed` line, on stdout.
fn show_fixed(f: &FixFile, is_named: bool) {
    use std::io::Write;
    if let Some(look) = Stream::Out.look() {
        let mut text = Text::new(look);
        if let Some((before, after)) = &f.written {
            fix_diff::put(&mut text, &f.name, before, after.as_bytes());
            text.end_line();
        }
        if is_named {
            text.put(Style::Plain, &format!("fixed {} in {}", f.fixed, f.name));
            text.end_line();
        }
        return term::print(Stream::Out, text);
    }
    let mut out = Vec::new();
    if let Some((before, after)) = &f.written {
        out = fix_diff::shown(&f.name, before, after.as_bytes());
    }
    out.extend(format!("fixed {} in {}\n", f.fixed, f.name).into_bytes());
    // a reader that stops early must not end the run before the diagnostics
    status_line::make_way(|| {
        let _ = std::io::stdout().write_all(&out);
    });
}

/// Passes over all files until none changes: a module that still has syntax errors holds back
/// the fixes of the files that use it. The public second names of a folder go last, when no file
/// uses them any more. Returns 2 if a file could not be read or written.
fn fix_all(files: &mut [FixFile], base: Option<&str>, hints: bool) -> u8 {
    let code = fix_until_still(files, base, hints, false);
    let is_used = |f: &FixFile| match std::fs::read(&f.path) {
        Ok(bytes) => dif::may_use_second_names(&f.start(&bytes, base), &dif::Disk),
        Err(_) => true,
    };
    if files.len() < 2 || files.iter().any(is_used) {
        return code;
    }
    code.max(fix_until_still(files, base, hints, true))
}

fn fix_until_still(
    files: &mut [FixFile],
    base: Option<&str>,
    hints: bool,
    users_are_fixed: bool,
) -> u8 {
    let mut code = 0;
    for _ in 0..files.len().min(10) + 1 {
        let mut changed = false;
        for f in files.iter_mut().filter(|f| !f.failed) {
            status_line::step("fixing", &f.name);
            match fix_file(f, base, hints, users_are_fixed) {
                Ok(n) => {
                    f.fixed += n;
                    changed |= n > 0;
                }
                Err(e) => {
                    failure(&e);
                    f.failed = true;
                    code = 2;
                }
            }
        }
        if !changed {
            break;
        }
    }
    code
}

/// Fixes one file and returns the number of fixes; writes it only if it changed (see
/// `replace_file`).
fn fix_file(
    f: &mut FixFile,
    base: Option<&str>,
    hints: bool,
    users_are_fixed: bool,
) -> Result<usize, String> {
    let file = &f.name;
    let bytes = std::fs::read(&f.path).map_err(|e| format!("cannot read {file}: {e}"))?;
    let (fixed, _, n) =
        dif::fix_file_of(&f.start(&bytes, base), &dif::Disk, hints, users_are_fixed);
    if n > 0 && fixed.as_bytes() != bytes {
        replace_file(&f.path, &fixed).map_err(|e| format!("cannot write {file}: {e}"))?;
        let before = f.written.take().map_or(bytes, |(before, _)| before);
        f.written = Some((before, fixed));
        return Ok(n);
    }
    Ok(0)
}

/// Replaces the content of `path` with `text`: written to a new file next to it, flushed to
/// disk, given the mode of the old file, then renamed over it. A file that cannot be opened for
/// writing is not written.
/// A symbolic link is followed: the file it points to is replaced and the link stays.
/// A file that exists under the temp name is never touched.
fn replace_file(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind, Write};
    let target = std::fs::canonicalize(path)?;
    let perms = std::fs::metadata(&target)?.permissions();
    // ask the system: the mode alone misses the owner's bits, foreign files and ACLs
    if std::fs::OpenOptions::new()
        .write(true)
        .open(&target)
        .is_err()
    {
        return Err(Error::new(ErrorKind::PermissionDenied, "file is read-only"));
    }
    let mut n = 0;
    let (mut tmp, tmp_path) = loop {
        let mut name = target.clone().into_os_string();
        name.push(".fix-tmp");
        if n > 0 {
            name.push(format!(".{n}"));
        }
        let name = PathBuf::from(name);
        let opened = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&name);
        match opened {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => n += 1,
            other => break (other?, name),
        }
    };
    let done = tmp
        .write_all(text.as_bytes())
        .and_then(|()| tmp.set_permissions(perms))
        .and_then(|()| tmp.sync_all())
        .and_then(|()| std::fs::rename(&tmp_path, &target));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp_path);
    }
    done
}

fn build(args: &[String]) -> Result<ExitCode, ExitCode> {
    let started = Instant::now();
    let o = opts(args, false, true)?;
    let out = o.out.clone().unwrap_or_else(|| {
        Path::new(&o.file)
            .file_stem()
            .map_or("a.out".into(), |s| s.to_string_lossy().into_owned())
    });
    let built = checked_code(&o.file).and_then(|code| {
        let cc = find_cc()?;
        compile(&code, &cc, &o.file, Path::new(&out), Build::Optimised)
    });
    work::remove_dir();
    built?;
    let mut facts = vec![(Style::Strong, out.clone())];
    facts.extend(std::fs::metadata(&out).map(|file| plain(size(file.len()))));
    facts.push(plain(status_line::seconds(started.elapsed(), 2)));
    term::closing(true, &facts);
    Ok(ExitCode::SUCCESS)
}

/// `84 KB`, `1.2 MB`: powers of 1000.
fn size(bytes: u64) -> String {
    match bytes {
        0..=999 => format!("{bytes} B"),
        1000..=999_499 => format!("{:.0} KB", bytes as f64 / 1e3),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

fn run(args: &[String], program: &[OsString]) -> Result<ExitCode, ExitCode> {
    let o = opts(args, false, false)?;
    let dir = work_dir()?;
    let exe = dir.join("program");
    let status = make_program(&o.file, &exe).and_then(|new| {
        // the terminal is the program's from here on
        status_line::end();
        // the program calls itself by this name in its help (`std.cli`)
        let name = Path::new(&o.file).file_stem().unwrap_or_default();
        let started = Command::new(&exe).arg0(name).args(program).spawn();
        // only now: the user waits for the program, not for the store
        new.inspect(NewEntry::save);
        started.and_then(|mut child| child.wait()).map_err(|e| {
            failure(&format!("cannot start the program: {e}"));
            ExitCode::from(2)
        })
    });
    work::remove_dir();
    let status = status?;
    // a program ended by a signal has no exit code; 2 like a panic
    if let Some(sig) = std::os::unix::process::ExitStatusExt::signal(&status) {
        failure(&format!("program ended by signal {sig}"));
    }
    Ok(ExitCode::from(status.code().unwrap_or(2) as u8))
}

fn work_dir() -> Result<PathBuf, ExitCode> {
    work::dir().map_err(|e| {
        failure(&format!("cannot create a temporary folder: {e}"));
        ExitCode::from(2)
    })
}

/// A program that is not in the store yet.
struct NewEntry {
    cache: cache::Cache,
    key: Vec<u8>,
    files: cache::FileStates,
    parts: Option<StoredParts>,
    program: Vec<u8>,
}

impl NewEntry {
    fn save(&self) {
        if let Some(parts) = &self.parts {
            parts.save(&self.cache, &self.files);
        }
        self.cache.save(&self.key, &self.files, &self.program);
    }
}

/// Puts the program for `file` at `exe`: from the store, else compiled.
fn make_program(file: &str, exe: &Path) -> Result<Option<NewEntry>, ExitCode> {
    let code = checked_code(file)?;
    let Some(Place {
        cc,
        identity,
        cache,
    }) = place_in_cache()
    else {
        compile(&code, &find_cc()?, file, exe, Build::Quick(None))?;
        return Ok(None);
    };
    let key = c_compiler::key(&identity, c_compiler::QUICK, LINK_FLAGS, &code);
    let stored = cache.load(&key);
    if stored.is_some_and(|program| work::write_program(exe, &program).is_ok()) {
        return Ok(None);
    }
    let parts = StoredParts::load(&code, &cache, &cc, &identity);
    let known = parts.as_ref().and_then(StoredParts::known_files);
    let compiler_files = known.unwrap_or_else(|| {
        let mut questions = cc_identity::QUESTIONS.iter();
        let answer = questions.find_map(|question| answer_of(&cc, question));
        cc_identity::files_behind(&answer.unwrap_or_default())
    });
    if compiler_files.is_empty() {
        compile(&code, &find_cc()?, file, exe, Build::Quick(None))?;
        return Ok(None);
    }
    let headers = code.has_externs().then(Headers::new);
    let store = Store {
        parts: parts.as_ref(),
        headers: headers.as_ref(),
    };
    compile(&code, &cc, file, exe, Build::Quick(Some(store)))?;
    let files = match headers {
        Some(headers) => (headers.states(&code.headers())).map(|h| compiler_files.and(&h)),
        None => Some(compiler_files),
    };
    // before the start: the program could change its own file
    let program = std::fs::read(exe).ok();
    Ok(files.zip(program).map(|(files, program)| NewEntry {
        cache,
        key,
        files,
        parts,
        program,
    }))
}

/// The C compiler that `dif run` tries first, what is known about it, and the store.
struct Place {
    cc: String,
    identity: String,
    cache: cache::Cache,
}

fn place_in_cache() -> Option<Place> {
    let mut known = cc_candidates().into_iter();
    let (cc, identity) =
        known.find_map(|cc| Some((cc.clone(), cc_identity::known_before(&cc)?)))?;
    Some(Place {
        cc,
        identity,
        cache: cache::Cache::open()?,
    })
}

/// Reads and checks `file` and writes its C.
fn checked_code(file: &str) -> Result<dif::Code, ExitCode> {
    status_line::step("checking", file);
    let bytes = read(file)?;
    let start = dif::Start::single(file, &bytes);
    dif::program_code(&start, &dif::Disk).map_err(|checked| {
        report(&checked.diags, false, &start);
        close_check(&checked.diags, file);
        ExitCode::FAILURE
    })
}

const LINK_FLAGS: &[&str] = &["-s"];

/// What `dif run` keeps for the next time.
#[derive(Clone, Copy, Default)]
struct Store<'a> {
    parts: Option<&'a StoredParts>,
    headers: Option<&'a Headers>,
}

enum Build<'a> {
    /// Soon there, a large program in parts, perhaps with the store.
    Quick(Option<Store<'a>>),
    /// Fast to run and in one piece.
    Optimised,
}

/// C → native program at `out`.
fn compile(
    code: &dif::Code,
    cc: &str,
    file: &str,
    out: &Path,
    build: Build,
) -> Result<(), ExitCode> {
    let dir = work_dir()?;
    let (flags, runtime, store) = match build {
        Build::Quick(store) => (c_compiler::QUICK, c_compiler::write_runtime(&dir), store),
        Build::Optimised => (&["-O2"][..], None, None),
    };
    let store = store.unwrap_or_default();
    let compiler = c_compiler::Compiler {
        cc,
        flags,
        link_flags: LINK_FLAGS,
        dir: &dir,
        runtime: runtime.as_deref(),
        stored: store.parts,
        total: code.size(),
        shown_as: Some(file),
        headers: store.headers,
    };
    // a folder of their own: the C files go before the program starts, it may run for days
    let c_files = dir.join("c");
    let _ = std::fs::create_dir(&c_files);
    let built = compiler.compile(code, &c_files.join("main"), out);
    work::remove(&c_files);
    built.map_err(|failure| {
        status_line::end();
        if failure.diags.is_empty() {
            term::failure(&failure.message);
        } else {
            let bytes = std::fs::read(file).unwrap_or_default();
            report(&failure.diags, false, &dif::Start::single(file, &bytes));
            close_check(&failure.diags, file);
        }
        ExitCode::from(failure.code)
    })
}

fn cc_candidates() -> Vec<String> {
    match std::env::var("CC") {
        Ok(cc) if !cc.is_empty() => vec![cc],
        _ => ["cc", "gcc", "clang"].map(String::from).to_vec(),
    }
}

/// What `cc` prints for `args`; `None` if it is missing or fails.
fn answer_of(cc: &str, args: &[&str]) -> Option<String> {
    let said = Command::new(cc).args(args).output().ok()?;
    let text = [said.stdout, said.stderr].concat();
    let text = String::from_utf8_lossy(&text).into_owned();
    said.status.success().then_some(text)
}

const GET_ONE: &str = "\
\x20 difficulty turns a program into C, so it needs a C compiler; install gcc or clang:
    Debian, Ubuntu  sudo apt install gcc libc6-dev
    Fedora          sudo dnf install gcc
    Arch            sudo pacman -S gcc
    Nix             nix shell nixpkgs#gcc";

/// `$CC`, else the first of cc, gcc, clang that answers `--version`.
fn find_cc() -> Result<String, ExitCode> {
    let candidates = cc_candidates();
    let mut answering = candidates.iter();
    if let Some(cc) = answering.find(|cc| answer_of(cc, &["--version"]).is_some()) {
        return Ok(cc.clone());
    }
    status_line::end();
    failure(&match candidates.as_slice() {
        [chosen] => format!(
            "no C compiler found: the variable CC names `{chosen}`, which does not start\n  \
             correct CC, or unset it to use cc, gcc or clang"
        ),
        all => format!("no C compiler found (tried {})\n{GET_ONE}", all.join(", ")),
    });
    Err(ExitCode::from(2))
}
