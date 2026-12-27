use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

mod c_compiler;
mod dif_test;
mod fix_diff;
mod fmt_files;

const USAGE: &str = "usage: dif check [--json] [--hints] <file.dif>
       dif fix [--hints] <file.dif | dir>
       dif fmt [--check] <file.dif | dir | ->
       dif run <file.dif> [args]
       dif build <file.dif> [-o <output>]
       dif test [path] [filter] [--all] [--json]
       dif version";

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
        Some("version" | "--version" | "-v") => {
            println!("dif {}", env!("CARGO_PKG_VERSION"));
            Ok(ExitCode::SUCCESS)
        }
        _ => Err(usage("")),
    };
    result.unwrap_or_else(|code| code)
}

fn usage(msg: &str) -> ExitCode {
    if !msg.is_empty() {
        eprintln!("dif: {msg}");
    }
    eprintln!("{USAGE}");
    ExitCode::from(2)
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
    Ok(o)
}

fn read(file: &str) -> Result<Vec<u8>, ExitCode> {
    std::fs::read(file).map_err(|e| {
        eprintln!("dif: cannot read {file}: {e}");
        ExitCode::from(2)
    })
}

fn report(diags: &[dif::diag::Diag], json: bool) {
    for d in diags {
        if json {
            println!("{}", d.json());
        } else {
            eprintln!("{}", d.render());
        }
    }
}

fn check(args: &[String]) -> Result<ExitCode, ExitCode> {
    let o = opts(args, true, false)?;
    let bytes = read(&o.file)?;
    let start = dif::Start::single(&o.file, &bytes);
    let diags = dif::check_program(&start, &dif::Disk, o.hints).diags;
    report(&diags, o.json);
    // hints are notes: they do not fail the check
    Ok(if diags.iter().all(|d| d.severity() == "note") {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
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
        eprintln!("dif: cannot read {path}: {e}");
        ExitCode::from(2)
    })?;
    files.sort();
    let base = dif_test::folder_base(path);
    let mut files: Vec<FixFile> = files.into_iter().map(FixFile::new).collect();
    // 2 beats 1 beats 0; notes do not fail, as in `dif check`
    let mut code = fix_all(&mut files, base.as_deref(), hints);
    let mut reported = dif::Reported::default();
    for f in files.iter().filter(|f| f.fixed > 0) {
        show_fixed(f);
    }
    for f in files.iter().filter(|f| !f.failed) {
        let checked = match std::fs::read(&f.path) {
            Ok(bytes) => {
                let start = f.start(&bytes, base.as_deref());
                dif::check_program(&start, &dif::Disk, hints)
            }
            Err(e) => {
                eprintln!("dif: cannot read {}: {e}", f.name);
                code = 2;
                continue;
            }
        };
        let diags = reported.news(checked);
        report(&diags, false);
        if diags.iter().any(|d| d.severity() != "note") {
            code = code.max(1);
        }
    }
    Ok(ExitCode::from(code))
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
fn show_fixed(f: &FixFile) {
    use std::io::Write;
    let mut out = Vec::new();
    if let Some((before, after)) = &f.written {
        out = fix_diff::shown(&f.name, before, after.as_bytes());
    }
    out.extend(format!("fixed {} in {}\n", f.fixed, f.name).into_bytes());
    // a reader that stops early must not end the run before the diagnostics
    let _ = std::io::stdout().write_all(&out);
}

/// Passes over all files until none changes: a module that still has syntax errors holds back
/// the fixes of the files that use it. Returns 2 if a file could not be read or written.
fn fix_all(files: &mut [FixFile], base: Option<&str>, hints: bool) -> u8 {
    let mut code = 0;
    for _ in 0..files.len().min(10) + 1 {
        let mut changed = false;
        for f in files.iter_mut().filter(|f| !f.failed) {
            match fix_file(f, base, hints) {
                Ok(n) => {
                    f.fixed += n;
                    changed |= n > 0;
                }
                Err(e) => {
                    eprintln!("dif: {e}");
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
fn fix_file(f: &mut FixFile, base: Option<&str>, hints: bool) -> Result<usize, String> {
    let file = &f.name;
    let bytes = std::fs::read(&f.path).map_err(|e| format!("cannot read {file}: {e}"))?;
    let (fixed, _, n) = dif::fix_program(&f.start(&bytes, base), &dif::Disk, hints);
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
    let o = opts(args, false, true)?;
    let out = o.out.clone().unwrap_or_else(|| {
        Path::new(&o.file)
            .file_stem()
            .map_or("a.out".into(), |s| s.to_string_lossy().into_owned())
    });
    let built = compile(&o.file, Path::new(&out), false);
    let _ = std::fs::remove_dir_all(work_dir()?);
    built?;
    Ok(ExitCode::SUCCESS)
}

fn run(args: &[String], program: &[OsString]) -> Result<ExitCode, ExitCode> {
    let o = opts(args, false, false)?;
    let dir = work_dir()?;
    let exe = dir.join("program");
    let built = compile(&o.file, &exe, true);
    let status = built.and_then(|()| {
        Command::new(&exe).args(program).status().map_err(|e| {
            eprintln!("dif: cannot start the program: {e}");
            ExitCode::from(2)
        })
    });
    let _ = std::fs::remove_dir_all(&dir);
    let status = status?;
    // a program ended by a signal has no exit code; 2 like a panic
    if let Some(sig) = std::os::unix::process::ExitStatusExt::signal(&status) {
        eprintln!("dif: program ended by signal {sig}");
    }
    Ok(ExitCode::from(status.code().unwrap_or(2) as u8))
}

fn work_dir() -> Result<PathBuf, ExitCode> {
    let dir = std::env::temp_dir().join(format!("dif-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| {
        eprintln!("dif: cannot create {}: {e}", dir.display());
        ExitCode::from(2)
    })?;
    Ok(dir)
}

/// `.dif` → C → native program at `out`: built `quick`, or fast to run and in one piece.
fn compile(file: &str, out: &Path, quick: bool) -> Result<(), ExitCode> {
    let bytes = read(file)?;
    let start = dif::Start::single(file, &bytes);
    let c = dif::compile_program(&start, &dif::Disk).map_err(|checked| {
        report(&checked.diags, false);
        ExitCode::FAILURE
    })?;
    let cc = find_cc()?;
    let dir = work_dir()?;
    let c_file = dir.join("main.c");
    std::fs::write(&c_file, c).map_err(|e| {
        eprintln!("dif: cannot write {}: {e}", c_file.display());
        ExitCode::from(2)
    })?;
    let result = if quick {
        let runtime = c_compiler::write_runtime(&dir);
        let flags = [c_compiler::QUICK, &["-s"]].concat();
        c_compiler::compile(&cc, &flags, &c_file, out, runtime.as_deref())
    } else {
        c_compiler::compile(&cc, &["-O2", "-s"], &c_file, out, None)
    };
    let _ = std::fs::remove_file(&c_file);
    match result {
        Ok(r) if r.status.success() => Ok(()),
        Ok(r) => {
            eprintln!("dif: internal error: the C compiler `{cc}` rejected the generated code");
            eprintln!("{}", String::from_utf8_lossy(&r.stderr));
            Err(ExitCode::from(3))
        }
        Err(e) => {
            eprintln!("dif: cannot run the C compiler `{cc}`: {e}");
            Err(ExitCode::from(2))
        }
    }
}

/// `$CC`, else the first of cc, gcc, clang that answers `--version`.
fn find_cc() -> Result<String, ExitCode> {
    let candidates: Vec<String> = match std::env::var("CC") {
        Ok(cc) if !cc.is_empty() => vec![cc],
        _ => ["cc", "gcc", "clang"].map(String::from).to_vec(),
    };
    for cc in &candidates {
        let ok = Command::new(cc)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success());
        if ok {
            return Ok(cc.clone());
        }
    }
    eprintln!(
        "dif: no C compiler found (tried {}); install gcc or clang, or set CC",
        candidates.join(", ")
    );
    Err(ExitCode::from(2))
}
