//! The hint of `R12.try_error_mismatch` names an `or` that compiles (R12).

use dif::check_source;

/// `int|F form` passes on what `int|AgeErr check` gives; `F` is `types`.
fn program(types: &str) -> String {
    format!(
        "enum AgeErr {{ Negative }}\n{types}\n\n\
         int|AgeErr check(int n) {{\n\treturn n\n}}\n\n\
         int|F form(int n) {{\n\treturn try check(n)\n}}\n\nvoid main() {{\n}}\n"
    )
}

fn hint(src: &str) -> String {
    let ds = check_source(src);
    assert_eq!(ds.len(), 1, "{src}\n{ds:#?}");
    assert_eq!(ds[0].code, "R12", "{src}");
    ds[0].hint.clone().unwrap()
}

/// The program with the `try … or …` of the hint in place of the `try` compiles.
fn assert_compiles_with(src: &str, hint: &str) {
    let line = &hint[hint.rfind("try check(n) or ").unwrap()..];
    let fixed = src.replace("try check(n)", line);
    assert_eq!(check_source(&fixed), vec![], "{fixed}");
}

#[test]
fn the_hint_prefers_the_variant_that_keeps_the_cause() {
    let src = program("enum F { Bad, Msg(str text), Wrapped(AgeErr cause) }");
    let h = hint(&src);
    assert_eq!(h, "translate it with try check(n) or F.Wrapped");
    assert_compiles_with(&src, &h);
}

#[test]
fn without_a_variant_for_the_cause_the_hint_names_one_without_values() {
    let src = program("enum F { Msg(str text), BadAge }");
    let h = hint(&src);
    assert_eq!(h, "translate it with try check(n) or F.BadAge");
    assert_compiles_with(&src, &h);
}

#[test]
fn several_fitting_variants_are_a_choice_and_the_first_is_the_example() {
    let src = program("enum F { Young, Old }");
    let h = hint(&src);
    assert_eq!(
        h,
        "translate it with a variant of F that fits, for example try check(n) or F.Young"
    );
    assert_compiles_with(&src, &h);
}

#[test]
fn without_a_fitting_variant_the_hint_gives_the_line_to_add() {
    for (variants, added) in [("Msg(str text)", "Cause"), ("Cause(str text)", "Cause2")] {
        let src = program(&format!("enum F {{ {variants} }}"));
        let h = hint(&src);
        assert_eq!(
            h,
            format!(
                "`F` has no variant for it: add `{added}(AgeErr cause)` to enum F, then try check(n) or F.{added}"
            )
        );
        let grown = src.replace(variants, &format!("{variants}, {added}(AgeErr cause)"));
        assert_compiles_with(&grown, &h);
    }
}

#[test]
fn a_missing_value_asks_for_a_variant_without_values() {
    let src = "enum F { Msg(str text) }\n\n?int check(int n) {\n\treturn n\n}\n\n\
               int|F form(int n) {\n\treturn try check(n)\n}\n\nvoid main() {\n}\n";
    let h = hint(src);
    assert_eq!(
        h,
        "`F` has no variant for it: add `Missing` to enum F, then try check(n) or F.Missing"
    );
    let grown = src.replace("Msg(str text)", "Msg(str text), Missing");
    assert_compiles_with(&grown, &h);
}

#[test]
fn a_str_error_type_gets_a_str() {
    let src = program("").replace("int|F form", "int|str form");
    let h = hint(&src);
    assert_eq!(h, "translate it with try check(n) or \"what went wrong\"");
    assert_compiles_with(&src, &h);
}

#[test]
fn a_struct_error_type_asks_for_a_value_of_it() {
    let src = program("struct F {\n\tint code\n}");
    let h = hint(&src);
    assert_eq!(h, "translate it with a value of F: try check(n) or …");
    let fixed = src.replace("try check(n)", "try check(n) or F{code: 1}");
    assert_eq!(check_source(&fixed), vec![], "{fixed}");
}

#[test]
fn a_loop_over_results_gets_the_same_line() {
    let src = "enum E { Bad }\nenum F { Far(E cause) }\n\n\
               int|F sum([](int|E) xs) {\n\tfor int x in try xs {\n\t\tprint(x)\n\t}\n\treturn 0\n}\n\n\
               void main() {\n}\n";
    let h = hint(src);
    assert_eq!(h, "translate it with try xs or F.Far");
    let fixed = src.replace("try xs", "try xs or F.Far");
    assert_eq!(check_source(&fixed), vec![], "{fixed}");
}

#[test]
fn a_standard_error_type_without_a_fitting_variant_gets_no_new_one() {
    let src = program("")
        .replace("enum AgeErr", "use std.io\n\nenum AgeErr")
        .replace("int|F form", "int|io.IoErr form");
    assert_eq!(
        hint(&src),
        "`io.IoErr` has no variant for it: return an error type of your own"
    );
}

#[test]
fn a_generic_error_type_is_named_without_its_arguments() {
    let src = program("enum F[T] { Bad, Keep(T value) }").replace("int|F form", "int|F[int] form");
    let h = hint(&src);
    assert_eq!(h, "translate it with try check(n) or F.Bad");
    assert_compiles_with(&src, &h);
}
