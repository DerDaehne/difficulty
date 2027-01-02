//! `const` stands only outside of functions (`R4.local_const`, spec R4).

use std::fs;

use dif::diag::Diag;

mod dif_command;

const LOCAL_CONST: &str = "R4.local_const";

fn local_consts(src: &str) -> Vec<Diag> {
    let diags = dif::check_source(src);
    assert!(diags.iter().all(|d| d.id == LOCAL_CONST), "{diags:#?}");
    diags
}

/// What a program prints, and its exit code.
fn run(src: &str) -> (String, Option<i32>) {
    let folder = dif_command::new_cache_folder();
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("main.dif"), src).unwrap();
    let mut dif = dif_command::dif();
    let out = dif.args(["run", "main.dif"]).current_dir(&folder);
    let out = out.output().unwrap();
    (String::from_utf8(out.stdout).unwrap(), out.status.code())
}

#[test]
fn the_fix_takes_the_word_away_in_functions_loops_literals_and_tests() {
    let old = "const int K = 2

T id[T](T x) {
	const T y = x
	return y
}

void main() {
	const int n = K // two
	for int i in range(n) {
		const  []int xs = [
			i, // first
			n,
		]
		if i == 1 { const int j = i }
		print(xs)
	}
	[]int ys = [1, 2].map(int x {
		const int d = x * n
		return d
	})
	print(\"{ys} {id(n)}\")
}

test \"t\" {
	const int n = 3
	assert(n == 3)
}
";
    assert_eq!(local_consts(old).len(), 6);
    let new = dif::fix_source("main.dif", old, false).0;
    let without = old
        .replace("\tconst  ", "\t")
        .replace("\tconst ", "\t")
        .replace("{ const ", "{ ");
    assert_eq!(new, without);
    assert_eq!(run(&new), ("[0, 2]\n[1, 2]\n[2, 4] 2\n".into(), Some(0)));
}

#[test]
fn the_message_says_where_the_const_stands_and_shows_the_variable() {
    let found = local_consts("void main() {\n\tconst int K = 3\n\tprint(K)\n}\n");
    assert_eq!(
        found[0].msg,
        "`K` is a const inside a function, but `const` stands only outside of functions"
    );
    assert_eq!((found[0].pos.line, found[0].pos.col), (2, 12));
    let hint = found[0].hint.as_deref();
    assert_eq!(hint, Some("make it a variable: int K = 3"));

    let found =
        local_consts("test \"t\" {\n\tconst []int xs = [\n\t\t1,\n\t]\n\tassert(xs == [1])\n}\n");
    assert!(found[0].msg.starts_with("`xs` is a const inside a test"));
    let hint = found[0].hint.as_deref();
    assert_eq!(hint, Some("make it a variable: []int xs = …"));
}

/// The compiler calculates `big + 1 - 1` without an overflow, a running program does not.
#[test]
fn a_const_that_calculates_beyond_its_type_gets_no_fix() {
    let max = "9223372036854775807";
    let bodies = [
        format!("const int a = {max}\n\tint x = a + 1 - 1"),
        format!("const int a = {max}\n\tint x = a * 2 / 2"),
        format!("const int a = -{max} - 1\n\tint x = -a - 1"),
        format!("const int a = -{max} - 1\n\tint x = -(-a)"),
        "const u8 a = 200\n\tu8 x = a + 100 - 100".to_string(),
        "const u8 a = 200\n\tu8 x = 1 - a + 200".to_string(),
    ];
    for body in bodies {
        let src = format!("void main() {{\n\t{body}\n\tprint(x)\n}}\n");
        let found = local_consts(&src);
        assert!(found.len() == 1 && found[0].fix.is_none(), "{found:#?}");
        let hint = found[0].hint.as_deref().unwrap();
        assert!(hint.starts_with("put it outside of the function"), "{hint}");
        let (_, decl) = hint.split_once("for a variable: ").unwrap();
        let moved = src.replacen(&format!("\t{decl}\n"), "", 1);
        assert_eq!(run(&format!("{decl}\n\n{moved}")).1, Some(0), "{src}");
    }
}

#[test]
fn a_const_whose_value_such_a_const_needs_stays_with_it() {
    let src = "void main() {
	const int big = 9223372036854775807
	const int same = big
	const int other = 3
	int x = same + 1 - 1 - other
	print(x)
}
";
    let found = local_consts(src);
    let fixed: Vec<bool> = found.iter().map(|d| d.fix.is_some()).collect();
    assert_eq!(fixed, [false, false, true]);
}

#[test]
fn another_error_is_reported_without_this_one() {
    let ids = |body: &str| -> Vec<&str> {
        let src = format!("void main() {{\n\t{body}\n\tprint(k)\n}}\n");
        dif::check_source(&src).iter().map(|d| d.id).collect()
    };
    assert_eq!(ids("const int k = 3\n\tk = 4"), ["R4.assign_const"]);
    assert_eq!(ids("const int k = true"), ["R8.type_mismatch"]);
}

#[test]
fn a_hint_for_another_slip_leaves_the_const_out() {
    let hint = |body: &str| {
        let src = format!("void main() {{\n\t{body}\n\tprint(k)\n}}\n");
        dif::check_source(&src)[0].hint.clone().unwrap()
    };
    assert_eq!(hint("const int k"), "give it a value: int k = 0");
    assert_eq!(hint("const int k[2] = {1, 2}"), "[]int k = [1, 2]");
}
