//! `std.csv` (spec §4.6h): which texts are a table and which are not, with the line and column of
//! every error, how columns find their fields, when a cell gets quotes, and the messages for rows
//! that no table can hold.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// Each command takes its texts as arguments and prints one answer.
const PROGRAM: &str = r#"use std.csv
use std.os

typedef int Cents

enum Color {
	Red
	DarkBlue
}

enum Only {
	One
}

struct Sale {
	str first_name
	Cents price
	int count = 7
	?str note
	?int size = 42
}

struct Loose {
	?str note
	int count = 1
}

struct Single[T] {
	T value
}

struct Row {
	str text
	?str note
	rune letter
	int count
	u64 large
	?f64 share
	Color color
	?Color other
	bool on
	i8 small
}

str sales(str text, rune separator) {
	[]Sale!csv.Err read = csv.decode(text, separator: separator)
	return shown(read)
}

str shown[T]([]T!csv.Err read) {
	switch read {
	case ok rows: return "{rows}"
	case err e: return e.text()
	}
}

// The cell as a field of the type of `kind`.
str cell[T](str text, T kind) {
	T value = kind
	[]Single[T]!csv.Err read = csv.decode("value,end\n{text},\n")
	switch read {
	case ok rows: value = rows[0].value
	case err e: return e.reason
	}
	return "{value}"
}

str cell_of(str kind, str text) {
	?int nothing = none
	switch kind {
	case "i8": return cell(text, i8(0))
	case "u8": return cell(text, u8(0))
	case "i16": return cell(text, i16(0))
	case "u16": return cell(text, u16(0))
	case "i32": return cell(text, i32(0))
	case "u32": return cell(text, u32(0))
	case "int": return cell(text, 0)
	case "u64": return cell(text, u64(0))
	case "f64": return cell(text, 0.0)
	case "bool": return cell(text, true)
	case "rune": return cell(text, 'x')
	case "str": return cell(text, "x")
	case "color": return cell(text, Color.Red)
	case "only": return cell(text, Only.One)
	case "?int": return cell(text, nothing)
	default: return "no kind {kind}"
	}
}

struct Dice {
	int state
}

int Dice.below(mut self, int limit) {
	self.state = self.state * 48_271 % 2_147_483_647
	return self.state / 7 % limit
}

const []str PIECES = ["\"", ",", ";", "\n", "\r", "\r\n", " ", "ü", "a", "Z", "7", "\u{FEFF}", "😀", "\t"]

str Dice.text(mut self) {
	str text = ""
	for int _ in range(self.below(6)): text += PIECES[self.below(PIECES.len())]
	return text
}

rune Dice.separator(mut self): [',', ';', '\t', '§'][self.below(4)]

[][]str Dice.table(mut self) {
	[][]str rows = []
	int width = 1 + self.below(4)
	for int row_index in range(self.below(6)) {
		[]str row = []
		for int _ in range(width): row.push(self.text())
		rows.push(row)
	}
	return rows
}

int tables() {
	Dice dice = Dice{state: 20_270_101}
	int quoted = 0
	for int round in range(4000) {
		[][]str rows = dice.table()
		rune separator = dice.separator()
		str text = csv.write(rows, separator: separator)
		if text.contains("\""): quoted += 1
		[][]str again = csv.parse(text, separator: separator) ?? [["an error"]]
		assert(again == rows)
	}
	return quoted
}

Row Dice.row(mut self) {
	str note = self.text()
	return Row{
		text: self.text(),
		note: if note == "": none else: some(note),
		letter: PIECES[self.below(5)][0],
		count: self.below(2_000_000) - 1_000_000,
		large: 18_446_744_073_709_551_615 - u64(self.below(9)),
		share: if self.below(3) == 0: none else: some(f64(self.below(1000)) / 7.0),
		color: if self.below(2) == 0: Color.Red else: Color.DarkBlue,
		other: if self.below(2) == 0: none else: some(Color.DarkBlue),
		on: self.below(2) == 0,
		small: i8(self.below(256) - 128),
	}
}

int structs() {
	Dice dice = Dice{state: 7}
	int count = 0
	for int round in range(1000) {
		[]Row rows = []
		for int _ in range(dice.below(6)): rows.push(dice.row())
		rune separator = dice.separator()
		[]Row again = csv.decode(csv.encode(rows, separator: separator), separator: separator) ?? []
		assert(again == rows)
		count += again.len()
	}
	return count
}

void main() {
	[]str args = os.args()
	str text = if args.len() > 1: args[1] else: ""
	rune separator = if args.len() > 2 && args[2] != "": args[2][0] else: ','
	switch args[0] {
	case "parse": print(shown(csv.parse(text, separator: separator)))
	case "again": print(csv.write(csv.parse(text, separator: separator) ?? [], separator: separator))
	case "sales": print(sales(text, separator))
	case "loose":
		[]Loose!csv.Err read = csv.decode(text)
		print(shown(read))
	case "encoded": print(csv.encode([Sale{first_name: text, price: 3, note: some("")}], separator: separator))
	case "singles":
		
		[]Single[?str] rows = [Single{value: none}, Single{value: some("x")}]
		print(csv.encode(rows))
	case "nothing":
		[]Single[int] rows = []
		print(csv.encode(rows) + csv.write([]))
	case "numbers":
		[]Single[f64] rows = [Single{value: -1.5e-9}, Single{value: 0.0 / 0.0}]
		print(csv.encode(rows))
	case "mark": print(csv.write([["\u{FEFF}a", "\u{FEFF}b"]]).len())
	case "cell": print(cell_of(text, args[2]))
	case "error": print(csv.parse("a,b\n1"))
	case "uneven": print(csv.write([["a", "b"], ["c"]]))
	case "no_cells": print(csv.write([[]]))
	case "tables": print(tables())
	case "structs": print(structs())
	default: print("unknown command")
	}
}
"#;

/// With `DIF_SAN=1` under AddressSanitizer and UBSan, a leak included.
fn built() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("csv-module-program");
        std::fs::create_dir_all(&dir).unwrap();
        let c = dif::compile("main.dif", PROGRAM.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}"));
        std::fs::write(dir.join("t.c"), c).unwrap();
        let san: &[&str] = match std::env::var_os("DIF_SAN") {
            Some(_) => &[
                "-fno-wrapv",
                "-fsanitize=address,undefined",
                "-fno-sanitize-recover=undefined",
            ],
            None => &["-Werror"],
        };
        let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
        let mut cc = Command::new(cc);
        cc.args(["-std=c11", "-O2", "-Wall", "-Wextra"]).args(san);
        let out = cc.args(["-o", "t", "t.c", "-lm"]).current_dir(&dir);
        let out = out.output().unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        dir.join("t")
    })
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn answer(args: &[&str]) -> (String, String, Option<i32>) {
    let out = Command::new(built()).args(args).output().unwrap();
    (text(&out.stdout), text(&out.stderr), out.status.code())
}

/// What the program prints for a command that works.
fn printed(args: &[&str]) -> String {
    let (out, err, code) = answer(args);
    assert_eq!((err.as_str(), code), ("", Some(0)), "{args:?}");
    out.strip_suffix('\n').unwrap().to_string()
}

fn parsed(text: &str) -> String {
    printed(&["parse", text])
}

fn sales(text: &str) -> String {
    printed(&["sales", text])
}

// ---- which text is which table ----

#[test]
fn cells_end_at_a_separator_or_line_end_and_keep_everything_else() {
    for (text, rows) in [
        ("", "[]"),
        ("a", r#"[["a"]]"#),
        ("a,b\nc,d\n", r#"[["a", "b"], ["c", "d"]]"#),
        ("a,b\r\nc,d\r\n", r#"[["a", "b"], ["c", "d"]]"#),
        (",\n,", r#"[["", ""], ["", ""]]"#),
        (" a , 00123 ,ü😀", r#"[[" a ", " 00123 ", "ü😀"]]"#),
        ("\u{feff}a,b", r#"[["a", "b"]]"#),
        ("a\n\nb", r#"[["a"], [""], ["b"]]"#),
    ] {
        assert_eq!(parsed(text), rows, "{text:?}");
    }
}

#[test]
fn quotes_hold_separators_line_ends_and_doubled_quotes() {
    for (text, rows) in [
        ("\"a,b\",c", r#"[["a,b", "c"]]"#),
        ("\"a\nb\r\nc\"\nd", r#"[["a\nb\r\nc"], ["d"]]"#),
        (
            r#""say ""hi""","""","""""""#,
            r#"[["say \"hi\"", "\"", "\"\""]]"#,
        ),
        ("\"\"\n\"\"\n", r#"[[""], [""]]"#),
        ("\u{feff}\"a\",b", r#"[["a", "b"]]"#),
        ("\"ends\n\n\"\n\n", r#"[["ends\n\n"]]"#),
    ] {
        assert_eq!(parsed(text), rows, "{text:?}");
    }
}

#[test]
fn empty_lines_at_the_end_do_not_count() {
    for end in ["\n", "\r\n", "\n\n\n", "\r\n\r\n"] {
        assert_eq!(parsed(&format!("a,b{end}")), r#"[["a", "b"]]"#, "{end:?}");
    }
    assert_eq!(parsed("\n\n"), "[]");
}

#[test]
fn another_separator_leaves_commas_alone() {
    for (separator, text) in [(";", "a;1,5"), ("\t", "a\t1,5"), ("§", "a§1,5")] {
        assert_eq!(
            printed(&["parse", text, separator]),
            r#"[["a", "1,5"]]"#,
            "{separator:?}"
        );
    }
}

#[test]
fn what_is_no_table_is_an_error_with_its_line_and_column() {
    for (text, error) in [
        (
            "a,b\nc,d\"e",
            "line 2, column 2: a quote in a cell without quotes around it: write `\"a \"\"b\"\"\"` \
             for `a \"b\"`",
        ),
        (
            "a\n\"b\nc\" d",
            "line 3, column 1: text behind the closing quote: write a quote inside of the cell twice",
        ),
        (
            "a,b\n1,\"c\nd\ne",
            "line 2, column 2: the quote in front of this cell is never closed",
        ),
        (
            "a,\"b\"\"",
            "line 1, column 2: the quote in front of this cell is never closed",
        ),
        (
            "a,b\rc",
            "line 1, column 2: a carriage return without a line feed: end the lines with `\\n` or \
             `\\r\\n`",
        ),
        (
            "\"a\"\rb",
            "line 1, column 1: a carriage return without a line feed: end the lines with `\\n` or \
             `\\r\\n`",
        ),
        (
            "a,b\n\"1\n2\",3\n4",
            "line 4, column 2: the row has 1 cell, the first one has 2",
        ),
        (
            "a,b\n1,2,3,4",
            "line 2, column 3: the row has 4 cells, the first one has 2",
        ),
        (
            "a,b\n\n1,2",
            "line 2, column 2: an empty line between the rows",
        ),
        (
            "a,b\r\n\r\n1,2",
            "line 2, column 2: an empty line between the rows",
        ),
        (
            "name;price\nTea;2,5",
            "line 2, column 2: the row has 2 cells, the first one has 1; the first row contains \
             ';', if that is the separator: `csv.parse(text, separator: ';')`",
        ),
    ] {
        assert_eq!(parsed(text), error, "{text:?}");
    }
    assert_eq!(
        printed(&["error"]),
        "err(Err{line: 2, column: 2, name: none, reason: \"the row has 1 cell, the first one has 2\"})"
    );
}

#[test]
fn each_function_takes_the_separator_as_an_option() {
    let table = "first_name;price\n\"A;B\";3\n";
    assert_eq!(
        printed(&["parse", table, ";"]),
        r#"[["first_name", "price"], ["A;B", "3"]]"#
    );
    assert_eq!(printed(&["again", table, ";"]), table);
    assert_eq!(
        printed(&["sales", table, ";"]),
        r#"[Sale{first_name: "A;B", price: 3, count: 7, note: none, size: some(42)}]"#
    );
    assert_eq!(
        printed(&["encoded", "A;B", ";"]),
        "first_name;price;count;note;size\n\"A;B\";3;7;;42\n"
    );
}

// ---- columns and fields ----

#[test]
fn a_column_finds_its_field_by_letters_and_digits() {
    for name in [
        "first_name",
        "First Name",
        "FIRST-NAME",
        " first  name ",
        "(First) Name!",
        "\"First\nName\"",
    ] {
        assert_eq!(
            sales(&format!("Price,{name}\n3,Ada")),
            r#"[Sale{first_name: "Ada", price: 3, count: 7, note: none, size: some(42)}]"#,
            "{name:?}"
        );
    }
}

#[test]
fn unknown_columns_are_skipped_and_empty_cells_are_none_or_an_empty_text() {
    assert_eq!(
        sales("%,size,note,first_name,count,price,Größe\nx,,,,1,2,y\n,5,\" \",b,3,4,\"\"\n"),
        "[Sale{first_name: \"\", price: 2, count: 1, note: none, size: none}, \
         Sale{first_name: \"b\", price: 4, count: 3, note: some(\" \"), size: some(5)}]"
    );
    assert_eq!(sales("first_name,price\n"), "[]");
}

#[test]
fn a_first_row_that_does_not_fit_is_an_error_in_line_1() {
    for (text, error) in [
        (
            "",
            "line 1: the text is empty, but its first row has to name the columns",
        ),
        (
            "\n\n",
            "line 1: the text is empty, but its first row has to name the columns",
        ),
        (
            "first_name,cost\nAda,3",
            "line 1: the first row has no column for the field `price`",
        ),
        (
            "first_name;price\nAda;3",
            "line 1: the first row has no column for the field `first_name`; the first row contains \
             ';', if that is the separator: `csv.decode(text, separator: ';')`",
        ),
        (
            "first_name\tprice\nAda\t3",
            "line 1: the first row has no column for the field `first_name`; the first row contains \
             '\\t', if that is the separator: `csv.decode(text, separator: '\\t')`",
        ),
        (
            "\"a\nb\",First Name,price,first_name\n",
            "line 2, column 4 \"first_name\": the field `first_name` has the column 2 already",
        ),
    ] {
        assert_eq!(sales(text), error, "{text:?}");
    }
    assert_eq!(
        printed(&["sales", "first_name,price\nAda,3", ";"]),
        "line 1: the first row has no column for the field `first_name`; the first row contains \
         ',', if that is the separator: `csv.decode(text, separator: ',')`"
    );
    assert_eq!(
        printed(&["sales", "\"first_name;price\";x\nAda;3", ";"]),
        "line 1: the first row has no column for the field `first_name`"
    );
    assert_eq!(
        printed(&["loose", "a;b\n1;2"]),
        "line 1: the first row has no column for any field; the first row contains ';', if that is \
         the separator: `csv.decode(text, separator: ';')`"
    );
}

#[test]
fn a_cell_that_does_not_fit_its_field_is_named_with_its_line_and_column() {
    for (text, error) in [
        (
            "first_name,Price\n\"Ada\nB\",3\n\"C\nD\",x",
            "line 5, column 2 \"Price\": expected a whole number, found \"x\"",
        ),
        // the first one in the row, not in the struct
        (
            "count,price,first_name\nsecret,y,z",
            "line 2, column 1 \"count\": expected a whole number, found \"secret\"",
        ),
        (
            "price,count,first_name\nsecret,y,z",
            "line 2, column 1 \"price\": expected a whole number, found \"secret\"",
        ),
        // a wrong number of cells is the cause, not the cell that moved
        (
            "first_name,price\nLovelace,Ada,3",
            "line 2, column 3: the row has 3 cells, the first one has 2",
        ),
        (
            "first_name,price\nAda",
            "line 2, column 2 \"price\": the row has 1 cell, the first one has 2",
        ),
        (
            "first_name,price,count\nAda,3,",
            "line 2, column 3 \"count\": expected a whole number, found an empty cell",
        ),
    ] {
        assert_eq!(sales(text), error, "{text:?}");
    }
}

#[test]
fn every_type_reads_its_own_cells_and_no_others() {
    let value = |kind: &str, cell: &str| printed(&["cell", kind, cell]);
    for (kind, cells) in [
        (
            "i8",
            &[("-128", "-128"), ("127", "127"), ("+5", "5"), ("007", "7")][..],
        ),
        ("u8", &[("0", "0"), ("255", "255"), ("-0", "0")]),
        ("i16", &[("-32768", "-32768"), ("32767", "32767")]),
        ("u16", &[("65535", "65535")]),
        ("i32", &[("-2147483648", "-2147483648")]),
        ("u32", &[("4294967295", "4294967295")]),
        ("int", &[("-9223372036854775808", "-9223372036854775808")]),
        ("int", &[("9223372036854775807", "9223372036854775807")]),
        ("u64", &[("18446744073709551615", "18446744073709551615")]),
        ("u64", &[("-0", "0"), ("+1", "1"), ("\"12\"", "12")]),
        ("f64", &[("1", "1"), ("-1.5e2", "-150"), ("007.5", "7.5")]),
        ("f64", &[("inf", "inf"), ("NaN", "NaN")]),
        ("bool", &[("true", "true"), ("false", "false")]),
        (
            "rune",
            &[("a", "a"), ("😀", "😀"), (" ", " "), ("\",\"", ",")],
        ),
        ("str", &[("", ""), (" x ", " x "), ("00123", "00123")]),
        (
            "color",
            &[("Red", "Color.Red"), ("DarkBlue", "Color.DarkBlue")],
        ),
        ("only", &[("One", "Only.One")]),
        ("?int", &[("5", "some(5)"), ("", "none"), ("\"\"", "none")]),
    ] {
        for (cell, expected) in cells {
            assert_eq!(value(kind, cell), *expected, "{kind} {cell:?}");
        }
    }
    let comma = "a number has no comma, its decimal point is `.`";
    for (kind, cell, reason) in [
        (
            "i8",
            "128",
            "a whole number from -128 to 127, found \"128\"",
        ),
        ("u8", "-1", "a whole number from 0 to 255, found \"-1\""),
        (
            "int",
            "9223372036854775808",
            "a whole number from -9223372036854775808 to 9223372036854775807, found \
             \"9223372036854775808\"",
        ),
        (
            "u64",
            "18446744073709551616",
            "a whole number from 0 to 18446744073709551615, found \"18446744073709551616\"",
        ),
        (
            "u64",
            "-1",
            "a whole number from 0 to 18446744073709551615, found \"-1\"",
        ),
        ("u64", "x", "a whole number, found \"x\""),
        ("int", "1.0", "a whole number, found \"1.0\""),
        (
            "int",
            " 7",
            "a whole number, found \" 7\", and blanks belong to the cell",
        ),
        ("?int", "x", "a whole number, found \"x\""),
        (
            "int",
            "\"1,234\"",
            &format!("a whole number, found \"1,234\": {comma}"),
        ),
        (
            "f64",
            "\"1,5\"",
            &format!("a number, found \"1,5\": {comma}"),
        ),
        ("f64", ".5", "a number, found \".5\""),
        ("f64", "", "a number, found an empty cell"),
        ("bool", "TRUE", "true or false, found \"TRUE\""),
        ("bool", "1", "true or false, found \"1\""),
        ("rune", "", "one character, found an empty cell"),
        ("rune", "ab", "one character, found \"ab\""),
        ("color", "red", "one of `Red`, `DarkBlue`, found \"red\""),
        ("only", "Two", "`One`, found \"Two\""),
        (
            "int",
            "\u{1b}1234567890123456789012345678901234567890",
            "a whole number, found \"\\u{1b}12345678901234567890123456789…\"",
        ),
    ] {
        assert_eq!(
            value(kind, cell),
            format!("expected {reason}"),
            "{kind} {cell:?}"
        );
    }
}

// ---- writing ----

#[test]
fn only_cells_that_need_quotes_get_them() {
    for (text, written) in [
        ("\"a\",\" b \",\"=1\",'c'", "a, b ,=1,'c'\n"),
        ("\"a,b\",\"c\nd\",\"e\rf\"", "\"a,b\",\"c\nd\",\"e\rf\"\n"),
        ("\"\"\"\",\"\"", "\"\"\"\",\n"),
        ("\"\"\r\nx", "\"\"\nx\n"),
        ("\"a;b\"", "a;b\n"),
    ] {
        assert_eq!(printed(&["again", text]), written, "{text:?}");
    }
    assert_eq!(printed(&["again", "a,b;\"c;d\"", ";"]), "a,b;\"c;d\"\n");
    // one mark of 3 bytes in front of the text would be taken for a byte order mark
    assert_eq!(printed(&["mark"]), format!("{}", 2 + 4 + 1 + 4 + 1));
}

#[test]
fn a_struct_is_written_below_the_names_of_its_fields() {
    assert_eq!(
        printed(&["encoded", "a;b"]),
        "first_name,price,count,note,size\na;b,3,7,,42\n"
    );
    assert_eq!(
        printed(&["encoded", "a;b", ";"]),
        "first_name;price;count;note;size\n\"a;b\";3;7;;42\n"
    );
    assert_eq!(printed(&["singles"]), "value\n\"\"\nx\n");
    assert_eq!(printed(&["nothing"]), "value\n");
    assert_eq!(printed(&["numbers"]), "value\n-1.5e-9\nNaN\n");
}

#[test]
fn what_no_table_can_be_ends_the_program() {
    for (args, message) in [
        (&["uneven"][..], "write: rows[1] has 1 cell, rows[0] has 2"),
        (&["no_cells"], "write: rows[0] has no cells"),
        (&["parse", "a", "\""], "csv: '\"' cannot be the separator"),
        (&["parse", "a", "\n"], "csv: '\\n' cannot be the separator"),
        (&["parse", "a", "7"], "csv: '7' cannot be the separator"),
        (&["parse", "a", "A"], "csv: 'A' cannot be the separator"),
        (&["encoded", "a", "_"], "csv: '_' cannot be the separator"),
    ] {
        let (out, err, code) = answer(args);
        assert_eq!((out.as_str(), code), ("", Some(2)), "{args:?} {err}");
        assert!(err.contains(message), "{err}");
    }
}

#[test]
fn random_tables_and_structs_come_back_as_they_were() {
    let quoted: usize = printed(&["tables"]).parse().unwrap();
    assert!((1000..4000).contains(&quoted), "{quoted}");
    let structs: usize = printed(&["structs"]).parse().unwrap();
    assert!(structs > 2000, "{structs}");
}

// ---- what the compiler refuses ----

fn refused(declarations: &str, row: &str, hint: &str) -> String {
    let uses = [
        format!("[]{row}!csv.Err read = csv.decode(\"\")\n\tprint(read)"),
        format!("[]{row} rows = []\n\tprint(csv.encode(rows))"),
    ];
    let messages = uses.map(|main| {
        let src = format!("use std.csv\n\n{declarations}\n\nvoid main() {{\n\t{main}\n}}\n");
        let diags = dif::check_source(&src);
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].id, "R28.no_csv_form");
        assert_eq!(diags[0].hint.as_deref(), Some(hint));
        diags[0].msg.clone()
    });
    assert_eq!(messages[0], messages[1]);
    messages[0].clone()
}

#[test]
fn a_row_that_no_table_can_hold_is_an_error_at_the_call() {
    const TYPES: &str =
        "use str, rune, bool, a whole number, f64, an enum without values, or `?T` of one of them";
    for ty in ["[]str", "map[str]int", "Inner", "void(int)", "?[]int"] {
        let src = format!("struct Inner {{\n\tint x\n}}\n\nstruct S {{\n\tint a\n\t{ty} b\n}}");
        // a function has no text form, so the program does not print it
        assert_eq!(
            refused_silently(&src, "S", TYPES),
            format!("`S` cannot be a row: its field `b` is `{ty}`, and a cell holds one value")
        );
    }
    assert_eq!(
        refused(
            "enum E {\n\tA\n\tB(int side)\n}\n\nstruct S {\n\t?E e\n}",
            "S",
            "use an enum whose variants hold no values"
        ),
        "`S` cannot be a row: its field `e` is `?E`, and its variant `B` holds values"
    );
    assert_eq!(
        refused(
            "struct S {\n\tint type_\n\tint b\n\tint type\n}",
            "S",
            "rename one of them"
        ),
        "`S` cannot be a row: its fields `type_` and `type` have the same column"
    );
    assert_eq!(
        refused("struct S {\n}", "S", "give it a field for each column"),
        "`S` cannot be a row: it has no fields"
    );
    assert_eq!(
        refused("", "int", "declare a struct with a field for each column"),
        "`int` cannot be a row: it is no struct"
    );
    assert_eq!(
        refused(
            "",
            "([]str)",
            "`csv.parse` and `csv.write` have rows of texts"
        ),
        "`[]str` cannot be a row: it is no struct"
    );
}

fn refused_silently(declarations: &str, row: &str, hint: &str) -> String {
    let src = format!(
        "use std.csv\n\n{declarations}\n\nint main() {{\n\t[]{row} rows = csv.decode(\"\") ?? []\n\treturn rows.len()\n}}\n"
    );
    let diags = dif::check_source(&src);
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].id, "R28.no_csv_form");
    assert_eq!(diags[0].hint.as_deref(), Some(hint));
    assert_eq!((diags[0].pos.line, diags[0].pos.col > 1), (13, true));
    diags[0].msg.clone()
}
