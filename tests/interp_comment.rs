//! Comments inside the expression of an interpolation (spec §1.2, §1.4): `//` is
//! `L2.interp_comment`, `/* */` stays `L2.block_comment` with its own hint, `///` stays
//! `L2.doc_comment`. The earliest of `//`, `/*` and `:` wins. None of them has a fix, and every
//! comment is reported exactly once.

use dif::check_source;
use std::path::PathBuf;

mod dif_command;

type Diag = (&'static str, &'static str, &'static str, &'static str);

const IC: &str = "L2.interp_comment";
const IC_MSG: &str = "this comment is inside the `{…}` of a string, which takes only a value";
const IC_HINT: &str = "remove the comment; write it on its own line outside the string";
const BC: &str = "L2.block_comment";
const BC_MSG: &str = "block comments `/* … */` do not exist";
const BC_HINT: &str = "the `{…}` of a string takes only a value; remove the comment";
const DOC: &str = "L2.doc_comment";
const DOC_HINT: &str = "the `{…}` of a string takes only a value; remove the slashes";

const fn ic(pos: &'static str) -> Diag {
    (IC, pos, IC_MSG, IC_HINT)
}

const fn bc(pos: &'static str) -> Diag {
    (BC, pos, BC_MSG, BC_HINT)
}

/// The usual file; the string content is on line 3 after one tab.
fn program(content: &str) -> String {
    format!("void main() {{\n\tint x = 1\n\tprint(\"{content}\")\n}}\n")
}

fn got(src: &str) -> Vec<(String, String, String, String)> {
    check_source(src)
        .into_iter()
        .map(|d| {
            (
                d.id.to_string(),
                format!("{}:{}", d.pos.line, d.pos.col),
                d.msg,
                d.hint.unwrap_or_default(),
            )
        })
        .collect()
}

fn want(list: &[Diag]) -> Vec<(String, String, String, String)> {
    list.iter()
        .map(|&(a, b, c, d)| (a.into(), b.into(), c.into(), d.into()))
        .collect()
}

struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!("dif-interpcomment-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    fn dif(&self, args: &[&str]) -> (String, i32) {
        let r = dif_command::dif()
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        (
            String::from_utf8_lossy(&r.stdout).into_owned(),
            r.status.code().unwrap_or(-1),
        )
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The content of the string gives exactly `diags`, none with a fix; `dif fix` leaves the file
/// alone and exits 1, `dif check --json` has no `fix` key.
#[track_caller]
fn rejected(content: &str, diags: &[Diag]) {
    let src = program(content);
    assert_eq!(got(&src), want(diags), "{content:?}");
    assert!(
        check_source(&src).iter().all(|d| d.fix.is_none()),
        "{content:?}"
    );
    let (out, left, n) = dif::fix_source("main.dif", &src, false);
    assert_eq!(
        (out.as_str(), left.len(), n),
        (src.as_str(), diags.len(), 0),
        "{content:?}"
    );
    let d = Dir::new();
    let file = d.0.join("main.dif");
    std::fs::write(&file, &src).unwrap();
    assert_eq!(d.dif(&["fix", "main.dif"]).1, 1, "{content:?}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), src, "{content:?}");
    let (json, code) = d.dif(&["check", "--json", "main.dif"]);
    assert_eq!(code, 1, "{content:?}");
    assert_eq!(json.lines().count(), diags.len(), "{json}");
    assert!(!json.contains("\"fix\""), "{json}");
}

// ---- `//` ----

#[test]
fn line_comment_at_start_middle_and_end() {
    rejected("a{// c}b", &[ic("3:11")]);
    rejected("a{x // 2}b", &[ic("3:13")]);
    rejected("a{x //}b", &[ic("3:13")]);
}

#[test]
fn line_comment_with_a_colon_in_its_text_is_one_comment() {
    // the colon belongs to the comment, it is no format: no `S1`, whatever follows it
    rejected("a{x // note: hi}b", &[ic("3:13")]);
    rejected("a{x // c:>8}b", &[ic("3:13")]);
    rejected("a{x // 2:5}b", &[ic("3:13")]);
    rejected("a{// c: d}b", &[ic("3:11")]);
    rejected("a{x //: d}b", &[ic("3:13")]);
}

#[test]
fn four_slashes_are_an_ordinary_comment_here_too() {
    rejected("a{x //// 2}b", &[ic("3:13")]);
    rejected("a{x ///// 2}b", &[ic("3:13")]);
}

#[test]
fn every_interpolation_is_checked() {
    rejected("{x // 2}{x}", &[ic("3:12")]);
    rejected("{x}{x // 2}{x}", &[ic("3:15")]);
    // no follow-up from the dropped expression: `y` does not exist and is not reported
    rejected("{x // 2}{y // 3}", &[ic("3:12"), ic("3:20")]);
    rejected("{x // 2}{x /* 3 */}", &[ic("3:12"), bc("3:20")]);
}

// ---- `/* */` ----

#[test]
fn block_comment_at_start_middle_end_and_unclosed() {
    rejected("a{/* c */ x}b", &[bc("3:11")]);
    rejected("a{x /* c */ + 2}b", &[bc("3:13")]);
    rejected("a{x /* c */}b", &[bc("3:13")]);
    rejected("a{x /* c}b", &[bc("3:13")]);
}

#[test]
fn block_comment_with_a_colon_gives_no_format_error() {
    rejected("a{x /* a: b */}b", &[bc("3:13")]);
    rejected("a{x /* :>8 */}b", &[bc("3:13")]);
}

// ---- mixed ----

#[test]
fn block_then_line_comment_is_two_messages() {
    rejected("a{x /* c */ // d}b", &[bc("3:13"), ic("3:21")]);
}

#[test]
fn comment_start_inside_a_comment_is_text() {
    rejected("a{x // 2 /* c */}b", &[ic("3:13")]);
    rejected("a{x /* // */}b", &[bc("3:13")]);
}

// ---- unchanged ----

#[test]
fn a_colon_before_the_comment_is_still_a_format() {
    let src = program("a{x:5 // 2}b");
    assert_eq!(
        got(&src),
        want(&[(
            "S1.format_spec",
            "3:12",
            "`{x:5 // 2}` has a format after the `:`, which does not exist",
            "format with methods: x.fixed(2), n.pad(3, '0'), s.pad_left(8); put other values in a str variable first",
        )])
    );
}

#[test]
fn nested_braces_are_reported_before_the_comment() {
    let src = program("a{x // {y}}b");
    let all = got(&src);
    assert_eq!(
        all[0],
        (
            "S1.interp_forbidden".to_string(),
            "3:16".to_string(),
            "`{` cannot be used inside the `{…}` of a string".to_string(),
            "compute the value in a variable first".to_string()
        )
    );
    assert!(all.iter().all(|d| d.0 != IC), "{all:?}");
}

#[test]
fn doc_comment_in_an_interpolation_is_unchanged() {
    rejected(
        "a{x /// 2}b",
        &[(
            DOC,
            "3:13",
            "`///` does not exist: every comment starts with `//`",
            DOC_HINT,
        )],
    );
}

#[test]
fn a_block_comment_outside_keeps_its_old_hint() {
    let src = "/* c */\nvoid main() {\n}\n";
    assert_eq!(
        got(src),
        want(&[(BC, "1:1", BC_MSG, "use // for comments")])
    );
}

#[test]
fn slashes_in_text_and_raw_strings_are_no_error() {
    let src = "void main() {\n\tint x = 1\n\tprint(\"a{x}b // t /* t */\") // outside\n\tprint(`\n\t\ta // b /* c */ {x}\n\t\t`)\n}\n";
    assert_eq!(got(src), vec![]);
    let d = Dir::new();
    std::fs::write(d.0.join("main.dif"), src).unwrap();
    assert_eq!(
        d.dif(&["run", "main.dif"]),
        ("a1b // t /* t */\na // b /* c */ {x}\n\n".into(), 0)
    );
}
