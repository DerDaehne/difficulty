//! `xs.slice(a)` and the note `H2.slice_to_end`, which suggests it for `xs.slice(a, xs.len())`.

const TYPES: &str = "struct Bag {\n\t[]int items\n\t[]int more\n}\n\nint grow(mut []int xs) {\n\txs.push(1)\n\treturn 0\n}\n\n";

fn program(expression: &str) -> String {
    format!("{TYPES}void main() {{\n\tBag b = Bag{{items: [1, 2], more: []}}\n\t[][]int rows = [b.items]\n\t[]int xs = [1, 2]\n\tstr s = \"ab\"\n\tprint({expression})\n\tprint(\"{{b}}{{rows}}{{xs}}{{s}}\")\n}}\n")
}

fn notes(src: &str) -> Vec<dif::diag::Diag> {
    assert_eq!(dif::check_source(src), [], "{src}");
    dif::check_hints("main.dif", src.as_bytes())
}

#[test]
fn a_slice_up_to_the_own_length_gets_the_short_form() {
    for (long, short) in [
        ("xs.slice(1, xs.len())", "xs.slice(1)"),
        ("s.slice(1, s.len())", "s.slice(1)"),
        ("b.items.slice(1, b.items.len())", "b.items.slice(1)"),
        ("xs.slice(xs.len() - 1, xs.len())", "xs.slice(xs.len() - 1)"),
        ("\"{xs.slice(1, xs.len())}\"", "\"{xs.slice(1)}\""),
    ] {
        let (long_program, short_program) = (program(long), program(short));
        let found = notes(&long_program);
        let [note] = found.as_slice() else {
            panic!("{long}: {found:#?}")
        };
        assert_eq!((note.id, note.severity()), ("H2.slice_to_end", "note"));
        let wanted = short.trim_matches(['"', '{', '}']);
        let length = long
            .rsplit([' ', ')'])
            .find(|t| t.contains(".len("))
            .unwrap();
        let said = format!("`{length})` is the end, where `slice` goes by itself");
        assert_eq!(note.msg, said);
        assert_eq!(
            note.hint.as_deref(),
            Some(format!("write {wanted}").as_str())
        );
        let (fixed, left, n) = dif::fix_source("main.dif", &long_program, true);
        assert_eq!((fixed, left, n), (short_program, vec![], 1));
        let (same, _, n) = dif::fix_source("main.dif", &long_program, false);
        assert_eq!((same, n), (long_program, 0), "only with --hints");
    }
}

#[test]
fn another_end_or_a_start_that_changes_the_list_gets_no_note() {
    for other in [
        "xs.slice(1, 2)",
        "xs.slice(0, xs.len() - 1)",
        "xs.slice(0, b.items.len())",
        "b.items.slice(0, b.more.len())",
        "rows[0].slice(0, rows[0].len())",
        "xs.slice(grow(mut xs), xs.len())",
        "xs.slice(xs.pop() ?? 0, xs.len())",
    ] {
        assert_eq!(notes(&program(other)), [], "{other}");
    }
}

#[test]
fn a_comment_between_the_arguments_keeps_the_text() {
    let src = program("xs.slice(\n\t\t1, // the first is known\n\t\txs.len(),\n\t)");
    let found = notes(&src);
    assert_eq!((found.len(), &found[0].fix), (1, &None));
}

#[test]
fn a_generic_function_gets_one_note() {
    let src = "[]T tail[T]([]T xs): xs.slice(1, xs.len())\n\nvoid main() {\n\tprint(tail([1]))\n\tprint(tail([\"a\"]))\n}\n";
    let found = notes(src);
    let places: Vec<_> = found
        .iter()
        .map(|d| (d.id, d.pos.line, d.pos.col))
        .collect();
    assert_eq!(places, [("H2.slice_to_end", 1, 34)]);
}

#[test]
fn a_loop_over_the_rest_copies_no_list() {
    let c = |source: &str| {
        let src =
            format!("void main() {{\n\t[]int xs = [1, 2]\n\tfor int x in {source}: print(x)\n}}\n");
        let c = dif::compile("main.dif", src.as_bytes()).unwrap();
        c[c.rfind("dif_print_int(").unwrap() - 900..].to_string()
    };
    assert!(!c("xs.slice(1)").contains("dif_list_slice"));
    assert!(c("xs.slice(1).slice(0)").contains("dif_list_slice_from"));
}
