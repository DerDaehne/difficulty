//! What `dif check` says about `extern` blocks and the types of `std.c` (R17), without a C compiler.

/// `line:column id message | hint` of every message for `src`.
fn check(src: &str) -> Vec<String> {
    let diags = dif::check_source(src);
    let lines = diags.iter().map(|d| {
        let hint = d.hint.as_deref().unwrap_or_default();
        format!("{}:{} {} {} | {hint}", d.pos.line, d.pos.col, d.id, d.msg)
    });
    lines.collect()
}

/// Checks `line` as the only line of a block, at line 4.
fn check_line(line: &str) -> Vec<String> {
    let main = "void main() {\n\tprint(1)\n}\n";
    check(&format!(
        "use std.c\n\nextern \"x.h\" {{\n\t{line}\n}}\n\n{main}"
    ))
}

const VALUES: &str = "use bool, f64, int, i8, i16, i32, u8, u16, u32, u64, c.int, c.long or c.size";

#[test]
fn a_type_that_cannot_go_to_c_is_reported_at_the_type() {
    let pointer = "is a pointer, which cannot go to C or come back yet";
    let cases = [
        ("*void malloc(c.size n)", format!("4:2 R17.extern_type `*void` {pointer} | {VALUES}")),
        ("void *malloc(c.size n)", format!("4:2 R17.extern_type `void *` {pointer} | {VALUES}")),
        ("c.int atoi(const char *s)", format!("4:13 R17.extern_type `const char *` {pointer} | {VALUES}")),
        ("c.int puts(str s)", format!("4:13 R17.extern_type `s` is `str`, which cannot go to C | {VALUES}")),
        ("void f([]int xs)", format!("4:9 R17.extern_type `xs` is `[]int`, which cannot go to C | {VALUES}")),
        ("void f(?int x)", format!("4:9 R17.extern_type `x` is `?int`, which cannot go to C | {VALUES}")),
        ("str f()", format!("4:2 R17.extern_type `f` returns `str`, which C cannot give | {VALUES}; void if it returns nothing")),
        ("c.int printf(c.int n, ...)", "4:24 R17.extern_type `printf` takes any number of arguments (`...`), which cannot be declared yet | only C functions with a fixed number of parameters can be called".into()),
        ("f64 frexp(f64 x, mut c.int e)", "4:19 R17.extern_type `mut` makes `e` a pointer in C, which cannot go to C yet | remove mut, if the C function takes the value itself".into()),
        ("double cbrt(f64 x)", "4:2 R17.extern_type `double` is a type of C; here it is called `f64` | f64 cbrt".into()),
        ("unsigned int sleep(u32 s)", "4:2 R17.extern_type `unsigned int` is a type of C; here it is called `u32` | u32 sleep".into()),
        ("void f(unsigned int)", "4:9 R17.extern_type `unsigned int` is a type of C; here it is called `u32` | u32 x".into()),
        ("long labs(c.long n)", "4:2 R17.extern_type `long` is a type of C; here it is called `c.long` | c.long labs".into()),
        ("struct tm now()", format!("4:2 R17.extern_type `struct tm` is neither a number nor `bool`, so it cannot go to C | {VALUES}")),
    ];
    for (line, want) in cases {
        assert_eq!(check_line(line), [want], "{line}");
    }
}

#[test]
fn a_line_that_declares_no_function_says_what_is_missing() {
    let cases = [
        ("void f([]\n\tint)", "5:5 R17.extern_form the parameter `[] int` of `f` has no name | write a name behind the type: [] int x"),
        ("float sinf(f64 x)", "4:2 R17.extern_type `float` is a type of C that has no partner in difficulty yet | use bool, f64, int, i8, i16, i32, u8, u16, u32, u64, c.int, c.long or c.size"),
        ("c.int f(c.short n)", "4:10 R4.unknown_type unknown type `c.short` | `std.c` has c.int, c.long and c.size"),
        ("c.int f(c.int n, c.int n)", "4:25 R4.already_declared `n` is already declared at main.dif:4:16 | names are not redeclared inside their block; choose another name"),
        ("c.int f(const int n)", "4:10 R17.extern_type `const` is a word of C, which says nothing about a call | remove const"),
        ("c.int errno[int](int n)", "4:8 R17.extern_form `errno` is not followed by its parameters in `( )` | an `extern` block declares C functions only, like f64 cbrt(f64 x)"),
        ("f64 sin(f64)", "4:13 R17.extern_form the parameter `f64` of `sin` has no name | write a name behind the type: f64 x"),
        ("c.int errno", "4:8 R17.extern_form `errno` is not followed by its parameters in `( )` | an `extern` block declares C functions only, like f64 cbrt(f64 x)"),
        ("c.int f() { return 1 }", "4:12 R17.extern_form `f` has a body, but the function is written in C | end the line behind the `)`"),
        ("void main()", "4:7 R17.extern_form `main` is where a program starts, not a C function to call | remove it"),
        ("pub c.int f()", "4:2 R16.pub_inner this `pub` is inside an `extern` block, but only a declaration at the top level can be public | remove pub; a pub function of this file can call it for others"),
    ];
    for (line, want) in cases {
        assert_eq!(check_line(line)[0], want, "{line}");
    }
}

#[test]
fn a_block_names_its_header() {
    let cases = [
        ("extern \"C\" {\n}\n", "1:8 R17.header `C` is not the name of a C header | extern \"math.h\" {"),
        ("extern \"<math.h>\" {\n}\n", "1:8 R17.header `<math.h>` is not the name of a C header | extern \"math.h\" {"),
        ("extern \"math\" {\n}\n", "1:8 R17.header `math` is not the name of a C header | extern \"math.h\" {"),
        ("extern \"a\\nb\" {\n}\n", "1:8 R17.header `a b` is not the name of a C header | extern \"math.h\" {"),
        ("extern f64 cbrt(f64 x)\n", "1:8 R17.header `extern` does not say which C header declares the functions | name the header before the functions: extern \"math.h\" {"),
        ("extern \"math.h\" { f64 cbrt(f64 x) }\n", "1:19 R17.extern_form the line goes on behind the `{`, but each function of an `extern` block has its own line | put each C function on its own line"),
        ("pub extern \"math.h\" {\n}\n", "1:1 R16.pub_target `pub` cannot go before `extern`: only a struct, enum, function, const or typedef can be public | remove pub"),
    ];
    for (src, want) in cases {
        assert_eq!(check(src)[0], want, "{src}");
    }
}

/// The body of `main` behind a block with `abs`, which starts at line 8.
fn check_body(body: &str) -> Vec<String> {
    let block = "use std.c\n\nextern \"stdlib.h\" {\n\tc.int abs(c.int n)\n}\n\nvoid main() {\n";
    check(&format!("{block}\t{}\n}}\n", body.replace('\n', "\n\t")))
}

#[test]
fn the_types_of_c_convert_only_when_the_code_says_so() {
    let types = "it has the types c.int, c.long and c.size; a C function is declared in an `extern` block and called by its name alone";
    let cases = [
        (
            "int n = 5\nprint(abs(n))",
            "9:12 R8.type_mismatch expected c.int, found int | c.int(n)".into(),
        ),
        (
            "int m = abs(3)\nprint(m)",
            "8:10 R8.type_mismatch expected int, found c.int | int(abs(3))".into(),
        ),
        (
            "print(abs(1) + c.long(2))",
            "8:15 R8.binary_types cannot apply `+` to c.int and c.long | abs(1) + c.int(c.long(2))"
                .into(),
        ),
        (
            "print(c.int(3000000000))",
            "8:8 R14.conv_range 3000000000 does not fit in c.int | ".into(),
        ),
        (
            "print(c.abs(3))",
            format!("8:8 R4.no_function `c` has no function `abs` | {types}"),
        ),
        ("c.short s = 3\nprint(s)", "8:2 R4.unknown_type".into()),
    ];
    for (body, want) in cases {
        let got = check_body(body);
        assert!(
            got.len() == 1 && got[0].starts_with(&want),
            "{body}: {got:?}"
        );
    }
}

#[test]
fn the_types_of_c_need_the_import() {
    let got = check("void main() {\n\tc.int n = 3\n\tprint(n)\n}\n");
    let want = "2:2 R16.not_imported `c` is not imported | add use std.c at the top of the file";
    assert_eq!(got, [want]);
    // the name stays free for everything else
    let own = "struct Car {\n\tint size\n}\n\nvoid main() {\n\tCar c = Car{size: 3}\n\tint int_size = c.size\n\tprint(int_size)\n}\n";
    assert_eq!(check(own), [] as [&str; 0]);
}

#[test]
fn an_extern_function_is_no_constant_and_no_default() {
    let block = "use std.c\n\nextern \"stdlib.h\" {\n\tc.int rand()\n}\n\n";
    let main = "\nvoid main() {\n\tprint(1)\n}\n";
    let constant = check(&format!("{block}const c.int K = rand()\n{main}"));
    assert_eq!(constant.len(), 1, "{constant:?}");
    assert!(constant[0].starts_with("7:17 R4."), "{constant:?}");
    let default = check(&format!(
        "{block}struct S {{\n\tc.int n = rand()\n}}\n{main}"
    ));
    assert_eq!(default.len(), 1, "{default:?}");
    assert!(default[0].starts_with("8:12 R5."), "{default:?}");
}
