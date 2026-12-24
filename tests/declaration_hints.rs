//! A declaration without a value: the hint fits the type (R2), `int a[10]` is read as a list
//! (R5), and a variable at the top level is pointed to `main` or `const` (R4).

use dif::diag::Diag;
use dif::{Memory, Start};

const TYPES: &str = "struct Hall {\n\tint rows = 1\n}\n\nstruct Seat {\n\tint row\n\tint col = 0\n\
\tstr name\n}\n\nstruct Tree[T] {\n\t[]T items = []\n}\n\nenum Color {\n\tRed\n}\n\n\
typedef Hall Room\ntypedef Room Office\ntypedef ?int Maybe\ntypedef int(int) Op\n\
typedef Tree[int] Numbers\n\n";

/// `id line:col hint | fix`, the fix as the text it puts in.
fn line(d: &Diag) -> String {
    let hint = d.hint.as_deref().unwrap_or("");
    let fix = d.fix.as_ref().map_or("", |f| f.text.as_str());
    format!("{} {}:{} {hint} | {fix}", d.id, d.pos.line, d.pos.col)
}

fn lines(src: &str) -> Vec<String> {
    dif::check_source(src).iter().map(line).collect()
}

/// The messages of `main.dif` with the module `util.dif` next to it.
fn with_util(util: &str, src: &str) -> Vec<String> {
    let other = "pub struct Far {\n\tint a = 1\n}\n";
    let files = [("main.dif", src), ("util.dif", util), ("other.dif", other)];
    let owned = |(k, v): (&str, &str)| (k.to_string(), v.as_bytes().to_vec());
    let memory = Memory(files.into_iter().map(owned).collect());
    let start = Start::single("main.dif", src.as_bytes());
    let checked = dif::check_program(&start, &memory, false);
    checked.diags.iter().map(line).collect()
}

/// The one message for `decl`, the second line of `main`, with `TYPES` behind it.
fn in_main(decl: &str) -> String {
    let src = format!("void main() {{\n\t{decl}\n}}\n\n{TYPES}");
    let got = lines(&src);
    assert_eq!(got.len(), 1, "{decl}: {got:#?}");
    got[0].clone()
}

#[test]
fn test_hint_offers_a_value_of_the_declared_type() {
    let table = [
        ("int", "0"),
        ("i8", "0"),
        ("u64", "0"),
        ("f64", "0"),
        ("str", "\"\""),
        ("bool", "false"),
        ("rune", "' '"),
        ("[]int", "[]"),
        ("[](int!str)", "[]"),
        ("map[str]int", "{}"),
        ("?int", "none"),
        ("?(int(int))", "none"),
        ("[](int(int))", "[]"),
        ("[]int(int)", "…"),
        ("?int(int)", "…"),
        ("Hall", "Hall{}"),
        ("Seat", "Seat{row: …, name: …}"),
        ("Tree[int]", "Tree{}"),
        ("Color", "Color.…"),
        ("int!str", "…"),
        ("int(int)", "…"),
        ("Nope", "…"),
        ("float", "…"),
        ("Room", "Hall{}"),
        ("Office", "Hall{}"),
        ("Maybe", "none"),
        ("Op", "…"),
        ("Numbers", "Tree{}"),
    ];
    for (ty, value) in table {
        let got = in_main(&format!("{ty} v"));
        let want = format!("give it a value: {ty} v = {value}");
        assert!(got.starts_with("R2.needs_value 2:"), "{ty}: {got}");
        assert!(got.ends_with(&format!("{want} | ")), "{ty}: {got}");
    }
}

#[test]
fn test_hint_for_a_const_leaves_the_value_open() {
    for ty in ["int", "str", "Hall"] {
        let got = in_main(&format!("const {ty} N"));
        let want = format!("give it a value: const {ty} N = … | ");
        assert!(got.ends_with(&want), "{got}");
    }
}

#[test]
fn test_length_behind_the_name_is_the_list_declaration() {
    let table = [
        ("int a[10]", "[]int a = repeat(0, 10)", ""),
        ("int c[]", "[]int c = []", ""),
        ("int g[3][4]", "[][]int g = repeat(repeat(0, 4), 3)", ""),
        ("int g[][4]", "[][]int g = []", ""),
        ("int a[2 + 1]", "[]int a = repeat(0, 2 + 1)", ""),
        ("Hall h[2]", "[]Hall h = repeat(Hall{}, 2)", ""),
        ("Seat s[2]", "[]Seat s = []", ""),
        ("char s[10]", "str s = \"\"", ""),
        ("char s[] = \"abc\"", "str s = \"abc\"", ""),
        ("const int a[2]", "const []int a = …", ""),
        ("int b[3] = [1, 2, 3]", "[]int b = [1, 2, 3]", "[]int b"),
        ("int b[] = [1]", "[]int b = [1]", "[]int b"),
        ("int b[] = other", "[]int b = other", "[]int b"),
        ("const int b[1] = [1]", "const []int b = [1]", "[]int b"),
        ("int h[10] = [1, 2]", "[]int h = [1, 2]", ""),
        ("int g[1][1] = [[1]]", "[][]int g = [[1]]", ""),
        ("int b[2] = make()", "[]int b = make()", ""),
        ("int b[3] = 0", "[]int b = …", ""),
        ("int b[3] = {1, 2, 3}", "[]int b = [1, 2, 3]", ""),
        ("int b[] = {}", "[]int b = []", ""),
        (
            "int b[2][2] = {{1, 2}, {3, 4}}",
            "[][]int b = [[1, 2], [3, 4]]",
            "",
        ),
        (
            "int b[2] = {\n\t\t-1,\n\t\t2,\n\t}",
            "[]int b = [-1, 2]",
            "",
        ),
        ("int b[2][2] = {1, 2, 3, 4}", "[][]int b = …", ""),
        ("Hall h[1] = {{1}}", "[]Hall h = …", ""),
    ];
    for (decl, hint, fix) in table {
        let got = in_main(decl);
        assert!(got.starts_with("R5.list_form 2:"), "{decl}: {got}");
        assert!(got.ends_with(&format!(" {hint} | {fix}")), "{decl}: {got}");
    }
}

#[test]
fn test_length_behind_a_field_or_a_global_is_one_message() {
    let field = "struct S {\n\tint xs[4]\n}\n\nvoid main() {\n}\n";
    assert_eq!(
        lines(field),
        ["R5.list_form 2:8 []int xs = repeat(0, 4) | "]
    );
    let global = "int g[3]\n\nvoid main() {\n}\n";
    assert_eq!(lines(global), ["R5.list_form 1:6 const []int g = … | "]);
    let valued = "int g[1] = [1]\n\nvoid main() {\n}\n";
    assert_eq!(
        lines(valued),
        ["R5.list_form 1:6 const []int g = [1] | []int g"]
    );
}

#[test]
fn test_field_hint_never_builds_the_struct_it_stands_in() {
    let direct = "struct Node {\n\tNode kids[2]\n}\n\nvoid main() {\n}\n";
    assert_eq!(lines(direct), ["R5.list_form 2:11 []Node kids = [] | "]);
    let indirect = "struct A {\n\tB bs[2]\n}\n\nstruct B {\n\t[]A back = []\n}\n\n\
                    void main() {\n}\n";
    assert_eq!(lines(indirect), ["R5.list_form 2:6 []B bs = [] | "]);
}

#[test]
fn test_fix_of_a_sized_list_leaves_a_program_free_of_errors() {
    let src = "void main() {\n\tint b[3] = [1, 2, 3]\n\tprint(b)\n}\n";
    let (out, rest, _) = dif::fix_source("main.dif", src, false);
    assert_eq!(out, "void main() {\n\t[]int b = [1, 2, 3]\n\tprint(b)\n}\n");
    assert_eq!(rest, []);
}

#[test]
fn test_global_variable_is_pointed_to_const_or_main() {
    let hint = |c: &str| {
        format!("if it never changes: const {c}; else declare it in main and pass it with mut")
    };
    let table = [
        ("int counter = 0", "int counter = 0"),
        ("int counter", "int counter = …"),
        ("[]int xs = [1, -2]", "[]int xs = [1, -2]"),
        ("?int o = none", "?int o = none"),
        ("u8 small = u8(3)", "u8 small = u8(3)"),
        ("Hall hall = Hall{}", "Hall hall = …"),
        ("str s = \"{1}\"", "str s = …"),
        ("int n = seed()", "int n = …"),
        ("[]int xs = [\n\t1,\n]", "[]int xs = …"),
    ];
    for (decl, offered) in table {
        let src = format!("{decl}\n\nvoid main() {{\n}}\n");
        let got = lines(&src);
        assert_eq!(got.len(), 1, "{decl}: {got:#?}");
        assert!(got[0].starts_with("R4.var_outside_fn 1:"), "{got:#?}");
        assert!(
            got[0].ends_with(&format!("{} | ", hint(offered))),
            "{got:#?}"
        );
    }
}

#[test]
fn test_neighbouring_forms_are_unchanged() {
    let clean = [
        "struct S {\n\tint row\n}\n\nvoid main() {\n\tint x = 1\n\tprint(x)\n}\n",
        "const []int Z = []\n\nvoid main() {\n\t[]int xs = [0]\n\txs[0] = 1\n\tprint(xs)\n}\n",
    ];
    for src in clean {
        assert_eq!(lines(src), Vec::<String>::new(), "{src}");
    }
    let zero = "struct Hall {\n\tint rows = 1\n}\n\nvoid main() {\n\tHall hall = 0\n}\n";
    assert_eq!(dif::check_source(zero)[0].code, "R8");
    let parameter = "void f(int xs[]) {\n\tprint(xs)\n}\n\nvoid main() {\n}\n";
    assert_eq!(lines(parameter), ["R5.list_form 1:14 []int xs | []int xs"]);
    let nested =
        "void main() {\n\tvoid inner() {\n\t\tint x = 1\n\t\tprint(x)\n\t}\n\tint n = 0\n}\n";
    let got = lines(nested);
    assert_eq!(got.len(), 1, "{got:#?}");
    assert!(got[0].starts_with("S1.nested_function 2:"), "{got:#?}");
}

#[test]
fn test_hint_for_a_type_of_a_module_names_only_what_can_be_written() {
    let util =
        "use other\n\npub struct Hall {\n\tint rows = 1\n}\n\npub struct Seat {\n\tint row\n}\n\n\
                struct Hidden {\n\tint a = 1\n}\n\npub enum Color {\n\tRed\n}\n\n\
                pub typedef Hall Room\npub typedef []Hall Halls\npub typedef other.Far Far\n";
    let table = [
        ("util.Hall", "util.Hall{}"),
        ("util.Seat", "util.Seat{row: …}"),
        ("util.Hidden", "…"),
        ("util.Color", "util.Color.…"),
        ("util.Room", "util.Hall{}"),
        ("util.Halls", "[]"),
        ("util.Far", "…"),
        ("util.Nope", "…"),
    ];
    for (ty, value) in table {
        let src = format!("use util\n\nvoid main() {{\n\t{ty} v\n}}\n");
        let got = with_util(util, &src);
        assert_eq!(got.len(), 1, "{ty}: {got:#?}");
        let want = format!("give it a value: {ty} v = {value} | ");
        assert!(got[0].ends_with(&want), "{ty}: {got:#?}");
    }
}

#[test]
fn test_hint_stays_filled_where_a_file_with_use_is_read_twice() {
    let util = "pub struct Box[T] {\n\t[]T items = []\n}\n";
    let src = "use util as u\n\nvoid main() {\n\tu.Box[int] b\n}\n";
    assert_eq!(
        with_util(util, src),
        ["R2.needs_value 4:13 give it a value: u.Box[int] b = u.Box{} | "]
    );
}
