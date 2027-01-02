//! Raw strings exist only over several lines (`L10.raw_single_line`) and `///` does not exist
//! (`L2.doc_comment`), spec §1.2 and §1.4: every context in which a removed form can stand, with
//! the diagnostic, its position and hint, the exact result of `dif fix` and a second run that
//! changes nothing.

use dif::check_source;
use std::path::PathBuf;

mod dif_command;

const RAW: &str = "L10.raw_single_line";
const RAW_MSG: &str = "this raw string is on one line, but a raw string starts with a line break";
const DOC: &str = "L2.doc_comment";
const DOC_MSG: &str = "`///` does not exist: every comment starts with `//`";
const DOC_HINT: &str = "documentation is the // block directly above the declaration";
const DOC_HINT_INTERP: &str = "the `{…}` of a string takes only a value; remove the slashes";

/// (id, line:col, message, hint) of every diagnostic.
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

fn want(list: &[(&str, &str, &str, &str)]) -> Vec<(String, String, String, String)> {
    list.iter()
        .map(|&(a, b, c, d)| (a.into(), b.into(), c.into(), d.into()))
        .collect()
}

/// `src` gives exactly `diags`; `dif fix` turns it into `fixed` in one go, and `fixed` is clean
/// and a fixed point.
#[track_caller]
fn case(src: &str, diags: &[(&str, &str, &str, &str)], fixed: &str) {
    assert_eq!(got(src), want(diags), "{src:?}");
    let (out, left, n) = dif::fix_source("main.dif", src, false);
    assert_eq!(out, fixed, "{src:?}");
    assert_eq!((left.len(), n), (0, diags.len()), "{src:?}: {left:?}");
    assert_eq!(check_source(&out), vec![], "{out:?}");
    assert_eq!(dif::fix_source("main.dif", &out, false), (out, vec![], 0));
}

/// `src` gives exactly `diags`, none with a fix: `dif fix` leaves it alone.
#[track_caller]
fn no_fix(src: &str, diags: &[(&str, &str, &str, &str)]) {
    assert_eq!(got(src), want(diags), "{src:?}");
    assert!(check_source(src).iter().all(|d| d.fix.is_none()), "{src:?}");
    let (out, left, n) = dif::fix_source("main.dif", src, false);
    assert_eq!(
        (out.as_str(), left.len(), n),
        (src, diags.len(), 0),
        "{src:?}"
    );
}

/// The first diagnostic of `src` is `diag`, without a fix; follow-up messages of the parser
/// about the lost closing backtick do not matter here.
#[track_caller]
fn first_without_fix(src: &str, diag: (&str, &str, &str, &str)) {
    let all = got(src);
    assert_eq!(
        all.iter().find(|d| d.0 == diag.0),
        want(&[diag]).first(),
        "{all:?}"
    );
    assert!(check_source(src).iter().all(|d| d.fix.is_none()), "{src:?}");
    assert_eq!(dif::fix_source("main.dif", src, false).0, src);
}

/// No diagnostic at all.
#[track_caller]
fn clean(src: &str) {
    assert_eq!(got(src), vec![], "{src:?}");
}

// ---- single-line raw strings ----

#[test]
fn raw_at_statement_level() {
    case(
        "void main() {\n\tstr a = `{\"n\": 3}`\n\tprint(a)\n}\n",
        &[(RAW, "2:10", RAW_MSG, "\"\\{\\\"n\\\": 3\\}\"")],
        "void main() {\n\tstr a = \"\\{\\\"n\\\": 3\\}\"\n\tprint(a)\n}\n",
    );
}

#[test]
fn raw_needs_no_special_character_to_be_refused() {
    // the old rule only refused text without `\ " { }`; now every one-line raw string is refused
    case(
        "void main() {\n\tstr a = `abc`\n\tprint(a)\n}\n",
        &[(RAW, "2:10", RAW_MSG, "\"abc\"")],
        "void main() {\n\tstr a = \"abc\"\n\tprint(a)\n}\n",
    );
}

#[test]
fn raw_in_an_argument() {
    case(
        "void main() {\n\tprint(`C:\\temp`)\n}\n",
        &[(RAW, "2:8", RAW_MSG, "\"C:\\\\temp\"")],
        "void main() {\n\tprint(\"C:\\\\temp\")\n}\n",
    );
}

#[test]
fn raw_with_all_four_escapes() {
    case(
        "void main() {\n\tprint(`a\\b\"c{d}e`)\n}\n",
        &[(RAW, "2:8", RAW_MSG, "\"a\\\\b\\\"c\\{d\\}e\"")],
        "void main() {\n\tprint(\"a\\\\b\\\"c\\{d\\}e\")\n}\n",
    );
}

#[test]
fn empty_raw_becomes_the_empty_string() {
    case(
        "void main() {\n\tprint(``)\n}\n",
        &[(RAW, "2:8", RAW_MSG, "\"\"")],
        "void main() {\n\tprint(\"\")\n}\n",
    );
}

#[test]
fn the_fix_covers_the_literal_and_nothing_after_it() {
    case(
        "void main() {\n\tprint(`a\\b`.len())\n}\n",
        &[(RAW, "2:8", RAW_MSG, "\"a\\\\b\"")],
        "void main() {\n\tprint(\"a\\\\b\".len())\n}\n",
    );
}

#[test]
fn two_raws_on_one_line_are_fixed_together() {
    case(
        "void main() {\n\tprint(`a\\b` + `c\"d`)\n}\n",
        &[
            (RAW, "2:8", RAW_MSG, "\"a\\\\b\""),
            (RAW, "2:16", RAW_MSG, "\"c\\\"d\""),
        ],
        "void main() {\n\tprint(\"a\\\\b\" + \"c\\\"d\")\n}\n",
    );
}

#[test]
fn columns_count_characters_and_fixes_bytes() {
    case(
        "void main() {\n\tprint(\"é\" + `ü\"`)\n}\n",
        &[(RAW, "2:14", RAW_MSG, "\"ü\\\"\"")],
        "void main() {\n\tprint(\"é\" + \"ü\\\"\")\n}\n",
    );
}

#[test]
fn raw_before_a_crlf_line_end() {
    case(
        "void main() {\r\n\tprint(`a\\b`)\r\n}\r\n",
        &[(RAW, "2:8", RAW_MSG, "\"a\\\\b\"")],
        "void main() {\r\n\tprint(\"a\\\\b\")\r\n}\r\n",
    );
}

#[test]
fn raw_at_the_end_of_the_file() {
    // the closing backtick is the last byte: no line end follows
    case(
        "void main() {\n}\nconst str A = `x\\y`",
        &[(RAW, "3:15", RAW_MSG, "\"x\\\\y\"")],
        "void main() {\n}\nconst str A = \"x\\\\y\"",
    );
}

#[test]
fn raw_not_closed_on_its_line_stays_unclosed() {
    const UNCLOSED_HINT: &str = "add a backtick at the end of the string";
    let un = "raw string is not closed on this line";
    no_fix(
        "void main() {\n\tstr a = `{\"n\": 1}\n\tprint(a)\n}\n",
        &[("L10.raw_unclosed", "2:10", un, UNCLOSED_HINT)],
    );
    // at the end of the file, without a line end
    no_fix(
        "void main() {\n}\nconst str A = `x",
        &[("L10.raw_unclosed", "3:15", un, UNCLOSED_HINT)],
    );
    // a backtick and blanks, then the line ends: not a block, so not closed
    first_without_fix(
        "void main() {\n\tstr a = ` \n\t\tx\n\t\t`\n}\n",
        ("L10.raw_unclosed", "2:10", un, UNCLOSED_HINT),
    );
}

#[test]
fn block_not_closed_stays_unclosed() {
    first_without_fix(
        "void main() {\n\tstr a = `\n\t\tabc\n}\n",
        (
            "L10.raw_unclosed",
            "2:10",
            "raw string is not closed",
            "put a closing backtick alone on its own line",
        ),
    );
}

#[test]
fn raw_next_to_blocks() {
    case(
        "void main() {\n\tstr a = `x\\y`\n\tstr b = `\n\t\tone {1}\n\t\t`\n\tstr c = `\"q\"`\n\tprint(a + b + c)\n}\n",
        &[
            (RAW, "2:10", RAW_MSG, "\"x\\\\y\""),
            (RAW, "6:10", RAW_MSG, "\"\\\"q\\\"\""),
        ],
        "void main() {\n\tstr a = \"x\\\\y\"\n\tstr b = `\n\t\tone {1}\n\t\t`\n\tstr c = \"\\\"q\\\"\"\n\tprint(a + b + c)\n}\n",
    );
    // on one line: the block opens where the one-line raw string closes
    case(
        "void main() {\n\tprint(`a\\b` + `\n\t\tm\n\t\t`)\n}\n",
        &[(RAW, "2:8", RAW_MSG, "\"a\\\\b\"")],
        "void main() {\n\tprint(\"a\\\\b\" + `\n\t\tm\n\t\t`)\n}\n",
    );
    // and the other way round: a `,` may follow the closing backtick of the block
    const JOIN: &str = "str join(str a, str b) {\n\treturn a + b\n}\n\n";
    case(
        &format!("{JOIN}void main() {{\n\tprint(join(`\n\t\tm\n\t\t`, `a\\b`))\n}}\n"),
        &[(RAW, "8:6", RAW_MSG, "\"a\\\\b\"")],
        &format!("{JOIN}void main() {{\n\tprint(join(`\n\t\tm\n\t\t`, \"a\\\\b\"))\n}}\n"),
    );
}

#[test]
fn lines_inside_a_block_are_text() {
    // a line that looks like a one-line raw string, a `///` line and a lone backtick-free line
    clean(
        "void main() {\n\tstr a = `\n\t\t`one line`\n\t\t/// not a comment\n\t\tx\\y \"{z}\"\n\t\t`\n\tprint(a)\n}\n",
    );
    // the closing backtick may be followed by `.`, `)` or `,`
    clean("void main() {\n\tprint(`\n\t\tabc\n\t\t`.len())\n}\n");
}

#[test]
fn raw_in_an_interpolation_is_still_s1() {
    // it begins with a line break, and a `{…}` stands on one line: one message, no fix
    no_fix(
        "void main() {\n\tprint(\"v={`x\\y`}\")\n}\n",
        &[(
            "S1.interp_forbidden",
            "2:12",
            "a raw string cannot stand inside the `{…}` of a string",
            "write it with \"…\", or put it into a variable first",
        )],
    );
}

// ---- `///` ----

#[test]
fn doc_block_above_a_declaration() {
    case(
        "/// Adds.\n/// ```dif\n/// assert(add(2, 3) == 5)\n/// ```\nint add(int a, int b) {\n\treturn a + b\n}\n\nvoid main() {\n\tprint(add(1, 2))\n}\n",
        &[
            (DOC, "1:1", DOC_MSG, DOC_HINT),
            (DOC, "2:1", DOC_MSG, DOC_HINT),
            (DOC, "3:1", DOC_MSG, DOC_HINT),
            (DOC, "4:1", DOC_MSG, DOC_HINT),
        ],
        "// Adds.\n// ```dif\n// assert(add(2, 3) == 5)\n// ```\nint add(int a, int b) {\n\treturn a + b\n}\n\nvoid main() {\n\tprint(add(1, 2))\n}\n",
    );
}

#[test]
fn doc_comment_at_line_start_indented_and_after_code() {
    case(
        "void main() {\n\t/// one\n\tint x = 1 /// two\n\tprint(x) ///\n}\n",
        &[
            (DOC, "2:2", DOC_MSG, DOC_HINT),
            (DOC, "3:12", DOC_MSG, DOC_HINT),
            (DOC, "4:11", DOC_MSG, DOC_HINT),
        ],
        "void main() {\n\t// one\n\tint x = 1 // two\n\tprint(x) //\n}\n",
    );
}

#[test]
fn doc_comment_without_a_blank_and_after_an_opening_brace() {
    case(
        "void main() { ///x\n}\n",
        &[(DOC, "1:15", DOC_MSG, DOC_HINT)],
        "void main() { //x\n}\n",
    );
}

#[test]
fn doc_comment_at_the_end_of_the_file_and_before_crlf() {
    case(
        "void main() {\n}\n///",
        &[(DOC, "3:1", DOC_MSG, DOC_HINT)],
        "void main() {\n}\n//",
    );
    case(
        "///\r\nvoid main() {\r\n}\r\n",
        &[(DOC, "1:1", DOC_MSG, DOC_HINT)],
        "//\r\nvoid main() {\r\n}\r\n",
    );
}

#[test]
fn doc_comment_columns_count_characters_and_fixes_bytes() {
    case(
        "void main() {\n\tprint(\"é\") /// n\n}\n",
        &[(DOC, "2:13", DOC_MSG, DOC_HINT)],
        "void main() {\n\tprint(\"é\") // n\n}\n",
    );
}

#[test]
fn four_slashes_and_more_stay_comments() {
    clean("//// x\n//////\n////\n// /// x\n//\nvoid main() {\n\t//// y\n}\n");
    // `//` and a blank after `///` inside a comment is no new comment
    clean("// a /// b\nvoid main() {\n}\n");
    // a `////` after code
    clean("void main() {\n\tint x = 1 //// x\n\tprint(x)\n}\n");
}

#[test]
fn slashes_inside_strings_are_text() {
    clean(
        "void main() {\n\tprint(\"a /// b\")\n\tprint(\"http:///x\")\n\tprint(\"\\\" ///\")\n}\n",
    );
    // in the text part around an interpolation too
    clean("void main() {\n\tint x = 1\n\tprint(\"{x}///{x}\")\n}\n");
}

#[test]
fn slashes_inside_an_interpolation_are_reported_without_a_fix() {
    // the expression of an interpolation is code, so `///` is reported there too; `//` would
    // swallow the rest of the expression, so there is no fix
    let src = "void main() {\n\tint x = 1\n\tprint(\"a{x /// 2}b\")\n}\n";
    no_fix(src, &[(DOC, "3:13", DOC_MSG, DOC_HINT_INTERP)]);
    let d = Dir::new();
    let file = d.0.join("main.dif");
    std::fs::write(&file, src).unwrap();
    assert_eq!(d.dif(&["fix", "main.dif"]).2, 1);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), src);
}

#[test]
fn slashes_inside_a_raw_block_are_text() {
    clean("void main() {\n\tstr a = `\n\t\t/// not a comment\n\t\t`\n\tprint(a)\n}\n");
    // and a raw string does not hide the `///` after it
    case(
        "void main() {\n\tint n = `\n\t\t///\n\t\t`.len() /// c\n\tprint(n)\n}\n",
        &[(DOC, "4:11", DOC_MSG, DOC_HINT)],
        "void main() {\n\tint n = `\n\t\t///\n\t\t`.len() // c\n\tprint(n)\n}\n",
    );
}

#[test]
fn slashes_inside_a_block_comment_are_text() {
    // one message for the block comment, none for the `///` in it
    no_fix(
        "/* /// */\nvoid main() {\n}\n",
        &[(
            "L2.block_comment",
            "1:1",
            "block comments `/* … */` do not exist",
            "use // for comments",
        )],
    );
}

#[test]
fn a_doc_comment_between_chained_calls_is_still_one_message() {
    case(
        "void main() {\n\tstr s = \"a\"\n\t\t/// c\n\t\t.trim()\n\tprint(s)\n}\n",
        &[(DOC, "3:3", DOC_MSG, DOC_HINT)],
        "void main() {\n\tstr s = \"a\"\n\t\t// c\n\t\t.trim()\n\tprint(s)\n}\n",
    );
}

#[test]
fn both_removed_forms_in_one_file() {
    case(
        "/// Shows it.\nvoid main() {\n\tprint(`a\\b`) /// raw\n}\n",
        &[
            (DOC, "1:1", DOC_MSG, DOC_HINT),
            (RAW, "3:8", RAW_MSG, "\"a\\\\b\""),
            (DOC, "3:15", DOC_MSG, DOC_HINT),
        ],
        "// Shows it.\nvoid main() {\n\tprint(\"a\\\\b\") // raw\n}\n",
    );
}

#[test]
fn comments_and_blocks_keep_working() {
    clean("// Sums.\n// Two lines.\nint add(int a, int b) {\n\treturn a + b // inline\n}\n\nvoid main() {\n\tprint(`\n\t\t// text\n\t\t`)\n\tprint(add(1, 2))\n}\n");
}

// ---- the command, end to end ----

struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!("dif-rawdoc-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    fn dif(&self, args: &[&str]) -> (String, String, i32) {
        let r = dif_command::dif()
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        (
            text(&r.stdout),
            text(&r.stderr),
            r.status.code().unwrap_or(-1),
        )
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The program prints the same after `dif fix` as the fixed text would: the one-line raw string
/// and the `///` block are replaced, not reinterpreted.
#[test]
fn dif_fix_keeps_the_output() {
    let old = "/// Sums two numbers.\nint add(int a, int b) {\n\treturn a + b\n}\n\nvoid main() {\n\tstr one = `{\"n\": 3}`\n\tprint(one)\n\tprint(`C:\\temp`.len()) /// 7\n\tprint(add(1, 2))\n}\n";
    let new = "// Sums two numbers.\nint add(int a, int b) {\n\treturn a + b\n}\n\nvoid main() {\n\tstr one = \"\\{\\\"n\\\": 3\\}\"\n\tprint(one)\n\tprint(\"C:\\\\temp\".len()) // 7\n\tprint(add(1, 2))\n}\n";
    let d = Dir::new();
    let file = d.0.join("main.dif");
    std::fs::write(&file, old).unwrap();
    let (out, err, code) = d.dif(&["run", "main.dif"]);
    assert_eq!((out.as_str(), code), ("", 1));
    assert!(
        err.contains("error[L10]") && err.contains("error[L2]"),
        "{err}"
    );
    let shown = "main.dif:1
  - /// Sums two numbers.
  + // Sums two numbers.
main.dif:7
  - \tstr one = `{\"n\": 3}`
  + \tstr one = \"\\{\\\"n\\\": 3\\}\"
main.dif:9
  - \tprint(`C:\\temp`.len()) /// 7
  + \tprint(\"C:\\\\temp\".len()) // 7
fixed 4 in main.dif
";
    assert_eq!(
        d.dif(&["fix", "main.dif"]),
        (shown.into(), String::new(), 0)
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), new);
    assert_eq!(
        d.dif(&["run", "main.dif"]),
        ("{\"n\": 3}\n7\n3\n".into(), String::new(), 0)
    );
    // the second run changes nothing
    assert_eq!(
        d.dif(&["fix", "main.dif"]),
        (String::new(), String::new(), 0)
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), new);
}
