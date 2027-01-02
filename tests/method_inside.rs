//! A method written inside its struct or enum, as in Java, C#, C++, Python or Rust (R7): one
//! message per method with the finished head, and `dif fix` moves it where that is certain.

use dif::{check_source, fix_source};

mod dif_command;

/// `id line: hint`, one line per message.
fn told(src: &str) -> String {
    let lines = check_source(src).into_iter().map(|d| {
        let hint = d.hint.unwrap_or_default();
        format!("{} {}: {hint}\n", d.id, d.pos.line)
    });
    lines.collect()
}

fn inside(line: u32, rest: &str) -> String {
    format!("R7.method_inside {line}: move it behind the `}}` of `C`: {rest}\n")
}

/// The result of `dif fix`; a second run changes nothing.
fn fixed(src: &str) -> String {
    let (out, _, _) = fix_source("main.dif", src, false);
    assert_eq!(fix_source("main.dif", &out, false).0, out);
    out
}

/// `dif fix` gives exactly `want`, a program without errors.
fn becomes(src: &str, want: &str) {
    assert_eq!(fixed(src), want);
    assert_eq!(check_source(want), [], "{want}");
}

/// The method stays where it is, and `hint` is the one message.
fn stays(src: &str, hint: &str) {
    assert_eq!(told(src), hint);
    assert!(check_source(src).iter().all(|d| d.fix.is_none()), "{src}");
}

const MAIN: &str = "\nvoid main() {\n\tC c = C{n: 3}\n\tprint(c.twice())\n}\n";
const TWICE: &str = "\nint C.twice() {\n\treturn self.n * 2\n}\n";

fn with_main(decls: &str) -> String {
    format!("{decls}{MAIN}")
}

#[test]
fn a_method_moves_behind_its_struct() {
    let src = with_main("struct C {\n\tint n\n\n\tint twice() {\n\t\treturn self.n * 2\n\t}\n}\n");
    assert_eq!(told(&src), inside(4, "int C.twice()"));
    let d = &check_source(&src)[0];
    assert_eq!((d.pos.line, d.pos.col), (4, 6));
    assert_eq!(
        d.msg,
        "the method `twice` is inside the struct `C`, but belongs behind it"
    );
    becomes(
        &src,
        &with_main(&format!("struct C {{\n\tint n\n}}\n{TWICE}")),
    );
}

#[test]
fn the_short_form_moves_too() {
    let src = with_main("struct C {\n\tint n\n\tint twice(): self.n * 2 // doubled\n}\n");
    assert_eq!(told(&src), inside(3, "int C.twice()"));
    let want = "struct C {\n\tint n\n}\n\nint C.twice(): self.n * 2 // doubled\n";
    becomes(&src, &with_main(want));
}

#[test]
fn comments_go_with_their_method_and_fields_stay() {
    let src = "struct C {
	int n // how many

	// Twice as many.
	// Never negative.
	int twice() {
		return self.n * 2 // the double
	}

	// three times
	int thrice(): self.n * 3

	// its name
	str name = \"c\"
}
";
    let want = "struct C {
	int n // how many

	// its name
	str name = \"c\"
}

// Twice as many.
// Never negative.
int C.twice() {
	return self.n * 2 // the double
}

// three times
int C.thrice(): self.n * 3
";
    let src = with_main(src);
    let hints = inside(6, "int C.twice()") + &inside(11, "int C.thrice()");
    assert_eq!(told(&src), hints);
    becomes(&src, &with_main(want));
}

#[test]
fn self_as_a_plain_parameter_goes_away() {
    for list in ["self", "&self", "C self", "self: C", "self,", "this"] {
        let src = format!(
            "struct C {{\n\tint n\n\tint twice({list}) {{\n\t\treturn self.n * 2\n\t}}\n}}\n"
        );
        let src = with_main(&src);
        assert_eq!(told(&src), inside(3, "int C.twice()"), "{list}");
        becomes(
            &src,
            &with_main(&format!("struct C {{\n\tint n\n}}\n{TWICE}")),
        );
    }
    let src = "struct C {\n\tint n\n\tint plus(self, int k) {\n\t\treturn self.n + k\n\t}\n}\n";
    let want = "struct C {\n\tint n\n}\n\nint C.plus(int k) {\n\treturn self.n + k\n}\n";
    becomes(src, want);
}

/// A method in `C` with this body, and the head it gets; `None` if nobody can tell whether it
/// changes `self`.
fn head_for(body: &str, head: Option<&str>) {
    let fields = "\tint n\n\t[]int xs = []\n\tD d = D{k: 1}\n";
    let other = "struct D {\n\tint k\n}\n\nvoid D.grow(mut self) {\n\tself.k += 1\n}\n\nint D.size(): self.k\n";
    let src = format!("{other}\nstruct C {{\n{fields}\tvoid act() {{\n\t\t{body}\n\t}}\n}}\n");
    match head {
        Some(head) => {
            assert_eq!(told(&src), inside(15, head), "{body}");
            let moved = format!("{other}\nstruct C {{\n{fields}}}\n\n{head} {{\n\t{body}\n}}\n");
            assert_eq!(fixed(&src), moved);
        }
        None => {
            let hint = "void C.act(), with mut self as first parameter if it changes self";
            stays(&src, &inside(15, hint));
        }
    }
}

#[test]
fn mut_self_is_added_where_the_body_changes_self() {
    let changes = Some("void C.act(mut self)");
    head_for("self.n = 1", changes);
    head_for("self.n += 1", changes);
    head_for("self.xs[0] = 1", changes);
    head_for("self.xs.push(1)", changes);
    head_for("print(\"{self.xs.pop() ?? 0}\")", changes);
    head_for("self.d.grow()", changes);
    let reads = Some("void C.act()");
    head_for("print(self.n == 1)", reads);
    head_for("print(self.xs.len())", reads);
    head_for("print(self.d.size())", reads);
    let src = "struct C {\n\tint n\n\tvoid set(mut self, int n) {\n\t\tself.n = n\n\t}\n}\n";
    let want = "struct C {\n\tint n\n}\n\nvoid C.set(mut self, int n) {\n\tself.n = n\n}\n";
    becomes(src, want);
    becomes(&src.replace("mut self, ", ""), want);
    becomes(&src.replace("mut self", "&mut self"), want);
}

#[test]
fn a_call_that_may_change_self_gets_no_fix() {
    head_for("self.d.later()", None);
    head_for("self.xs.append(1)", None);
    head_for("self.later()", None);
}

#[test]
fn a_method_that_calls_a_changing_one_changes_self_too() {
    let src = "struct C {
	int n
	void twice() {
		self.inc()
		self.inc()
	}
	void inc() {
		self.n += 1
	}
}
";
    let want = "struct C {
	int n
}

void C.twice(mut self) {
	self.inc()
	self.inc()
}

void C.inc(mut self) {
	self.n += 1
}
";
    becomes(src, want);
}

#[test]
fn a_body_that_uses_a_field_without_self_gets_no_fix() {
    let body = |text: &str| {
        format!("const int n = 7\n\nstruct C {{\n\tint n\n\tint twice() {{\n\t\t{text}\n\t}}\n}}\n")
    };
    let bare = inside(5, "int C.twice(); in its body write self.n, not n");
    let this = inside(5, "int C.twice(); in its body write self.n, not this.n");
    stays(&body("return n * 2"), &bare);
    stays(&body("return this.n * 2"), &this);
    stays(&body("return \"{n}\".len()"), &bare);
    stays(
        &body("for int n in range(3) {\n\t\t\tprint(n)\n\t\t}\n\t\treturn n"),
        &bare,
    );
    stays(&body("print([1].map(int n: n + 1))\n\t\treturn n"), &bare);
    let sibling = "struct C {\n\tint n\n\tint one(): self.n\n\tint two(): one() * 2\n}\n";
    let (out, left, _) = fix_source("main.dif", sibling, false);
    assert_eq!(
        out,
        "struct C {\n\tint n\n\tint two(): one() * 2\n}\n\nint C.one(): self.n\n"
    );
    assert_eq!(left.len(), 1, "{left:?}");
}

#[test]
fn a_variable_with_the_name_of_a_field_is_no_field() {
    for body in [
        "int n = self.n\n\treturn n * 2",
        "for int n in range(3) {\n\t\tprint(n)\n\t}\n\treturn self.n",
        "return [1].map(int n: n + 1)[0]",
        "return C{n: 4}.n",
        "switch [1].first() {\n\tcase some n:\n\t\treturn n\n\tcase none:\n\t\treturn self.n\n\t}",
    ] {
        let inner = body.replace('\n', "\n\t");
        let src = format!("struct C {{\n\tint n\n\tint twice() {{\n\t\t{inner}\n\t}}\n}}\n");
        let want = format!("struct C {{\n\tint n\n}}\n\nint C.twice() {{\n\t{body}\n}}\n");
        becomes(&src, &want);
    }
}

#[test]
fn words_of_other_languages_in_front_of_a_method_go_away() {
    for word in ["public", "private", "pub", "virtual", "override"] {
        let src = format!(
            "struct C {{\n\tint n\n\t{word} int twice() {{\n\t\treturn self.n * 2\n\t}}\n}}\n"
        );
        let src = with_main(&src);
        assert_eq!(told(&src), inside(3, "int C.twice()"), "{word}");
        becomes(
            &src,
            &with_main(&format!("struct C {{\n\tint n\n}}\n{TWICE}")),
        );
    }
    let cpp =
        with_main("struct C {\n\tint n\n\tint twice() const {\n\t\treturn self.n * 2\n\t}\n}\n");
    becomes(
        &cpp,
        &with_main(&format!("struct C {{\n\tint n\n}}\n{TWICE}")),
    );
}

#[test]
fn a_static_method_is_a_function() {
    let hint = "R7.static_method 3: move it behind the `}` of `C` as a function and call it without `C.`: int make(int k)\n";
    let body = "{\n\t\treturn k\n\t}\n}\n";
    stays(
        &format!("struct C {{\n\tint n\n\tpublic static int make(int k) {body}"),
        hint,
    );
    stays(
        &format!("struct C {{\n\tint n\n\tpub fn make(k: int) -> int {body}"),
        hint,
    );
}

#[test]
fn a_constructor_points_to_the_literal() {
    let src = "struct C {\n\tint n\n\tstr s\n\tC(int n) {\n\t\tthis.n = n\n\t}\n}\n";
    let hint = "R7.constructor 4: write the value where you need it: C{n: …, s: …}\n";
    stays(src, hint);
    stays(&src.replace("\tC(", "\tpublic C("), hint);
}

#[test]
fn a_method_with_a_word_for_functions_gets_its_head_in_order() {
    let rust =
        "struct C {\n\tint n\n\tpub fn plus(&self, k: int) -> int {\n\t\tself.n + k\n\t}\n}\n";
    stays(rust, &inside(3, "int C.plus(int k)"));
    let rust = "struct C {\n\tint n\n\tfn inc(&mut self) {\n\t\tself.n += 1\n\t}\n}\n";
    stays(rust, &inside(3, "void C.inc(mut self)"));
    let python =
        "struct C {\n\tint n\n\tdef twice(self):\n\t\tx = 2\n\t\treturn self.n * x\n\tstr s\n}\n";
    stays(python, &inside(3, "T C.twice() with its return type for T"));
    let script = "struct C {\n\tint n\n\ttwice() {\n\t\treturn self.n * 2\n\t}\n}\n";
    stays(script, &inside(3, "T C.twice() with its return type for T"));
}

#[test]
fn a_method_of_an_enum_moves_too() {
    let src = "enum Light {\n\tRed, Green\n\n\tbool go() {\n\t\treturn self == Light.Green\n\t}\n}\n\nvoid main() {\n\tprint(Light.Red.go())\n}\n";
    let got = check_source(src);
    assert_eq!(
        got[0].msg,
        "the method `go` is inside the enum `Light`, but belongs behind it"
    );
    let want = "enum Light {\n\tRed, Green\n}\n\nbool Light.go() {\n\treturn self == Light.Green\n}\n\nvoid main() {\n\tprint(Light.Red.go())\n}\n";
    becomes(src, want);
}

#[test]
fn a_variant_in_a_case_is_no_bare_name_of_the_enum() {
    let src = "enum Shape {\n\tDot\n\tSquare(int side)\n\n\tint area(self) {\n\t\treturn switch self {\n\t\t\tcase Dot: 0\n\t\t\tcase Square(s): s * s\n\t\t}\n\t}\n}\n\nvoid main() {\n\tprint(Shape.Square(3).area())\n}\n";
    let want = "enum Shape {\n\tDot\n\tSquare(int side)\n}\n\nint Shape.area() {\n\treturn switch self {\n\t\tcase Dot: 0\n\t\tcase Square(s): s * s\n\t}\n}\n\nvoid main() {\n\tprint(Shape.Square(3).area())\n}\n";
    becomes(src, want);
}

#[test]
fn a_method_of_a_generic_struct_keeps_the_type_parameters() {
    let src = "struct Box[T] {\n\tT v\n\tT get() {\n\t\treturn self.v\n\t}\n}\n";
    let want = "struct Box[T] {\n\tT v\n}\n\nT Box[T].get() {\n\treturn self.v\n}\n";
    becomes(src, want);
}

#[test]
fn a_struct_keeps_a_blank_line_to_its_neighbours() {
    let src = "struct C {\n\n\tint one(): 1\n\n\tint n\n\n\tint two(): 2\n\n} // end\nstruct D {\n\tint k\n}\n";
    let want = "struct C {\n\tint n\n} // end\n\nint C.one(): 1\n\nint C.two(): 2\n\nstruct D {\n\tint k\n}\n";
    becomes(src, want);
}

#[test]
fn code_on_the_line_of_a_brace_gets_no_fix() {
    stays(
        "struct C { int one() { return 1 } }\n",
        &inside(1, "int C.one()"),
    );
    stays("struct C {\n\tint one(): 1 }\n", &inside(2, "int C.one()"));
}

#[test]
fn a_finished_head_in_the_struct_only_moves() {
    let src = with_main("struct C {\n\tint n\n\tint C.twice() {\n\t\treturn self.n * 2\n\t}\n}\n");
    becomes(
        &src,
        &with_main(&format!("struct C {{\n\tint n\n}}\n{TWICE}")),
    );
}

#[test]
fn errors_in_the_body_wait_until_the_method_has_moved() {
    let src =
        "struct C {\n\tint n\n\tint twice() {\n\t\treturn self.n 2 )\n\t\tlet x = ;\n\t}\n}\n";
    assert_eq!(told(src).lines().count(), 1);
}

#[test]
fn semicolons_go_away_in_the_same_run() {
    let src = with_main("struct C {\n\tint n;\n\tint twice() {\n\t\treturn self.n * 2;\n\t}\n};\n");
    becomes(
        &src,
        &with_main(&format!("struct C {{\n\tint n\n}}\n{TWICE}")),
    );
}

#[test]
fn text_over_several_lines_keeps_its_content() {
    let src = "struct C {\n\tint n\n\tstr say() {\n\t\treturn `\n\t\t\tone\n\t\t\t\ttwo\n\t\t\t`\n\t}\n}\n\nvoid main() {\n\tprint(C{n: 1}.say())\n}\n";
    let want = "struct C {\n\tint n\n}\n\nstr C.say() {\n\treturn `\n\t\tone\n\t\t\ttwo\n\t\t`\n}\n\nvoid main() {\n\tprint(C{n: 1}.say())\n}\n";
    becomes(src, want);
}

#[test]
fn a_struct_without_its_closing_brace_is_one_message() {
    let src = "struct C {\n\tint n\n\nint twice(C c) {\n\treturn c.n * 2\n}\n";
    stays(src, "S1.block_unclosed 1: add `}` before line 4\n");
    let inner =
        "struct C {\n\tint n\n\tint twice() {\n\t\treturn self.n * 2\n}\n\nvoid main() {\n}\n";
    stays(inner, "S1.block_unclosed 3: add `}`\n");
}

#[test]
fn fields_of_a_function_type_are_fields() {
    let src = "struct C {
	int(int) f
	int() g = (): 1
	[]int(int, int) h
	C(int) make = int n: C{f: int k: k}
	int(int) twice = int n { return n * 2 }
}
";
    assert_eq!(
        told(&src.replace("\tC(int) make = int n: C{f: int k: k}\n", "")),
        ""
    );
    assert!(!told(src).contains("R7"), "{}", told(src));
}

#[test]
fn the_program_runs_after_dif_fix() {
    let dir = std::env::temp_dir().join(format!("dif-method-inside-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let wrong = include_str!("err/method_in_struct.dif");
    std::fs::write(dir.join("main.dif"), wrong).unwrap();
    let run = |args: &[&str]| dif_command::dif().current_dir(&dir).args(args).output();
    let fixed = run(&["fix", "main.dif"]).unwrap();
    let ran = run(&["run", "main.dif"]).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(fixed.status.code(), Some(0));
    assert_eq!(String::from_utf8(ran.stdout).unwrap(), "Ada: 7\n");
}

#[test]
fn a_method_of_another_type_is_not_taken_for_one_of_this() {
    let other = "struct D {\n\tint n\n\tint C.twice(): 1\n}\n";
    assert_eq!(fixed(other), other);
    assert!(!told(other).contains("R7"), "{}", told(other));
}

#[test]
fn a_missing_bracket_near_a_struct_keeps_its_own_message() {
    let src = "struct C {\n\tint n\n\tint twice() {\n\t\treturn (self.n * 2\n\t}\n}\n\nstruct D {\n\tint k\n}\n";
    stays(src, &inside(3, "int C.twice()"));
    let list = "struct C {\n\t[int ns\n}\n\nint f() {\n\treturn 1\n}\n";
    assert!(!told(list).contains("block_unclosed"), "{}", told(list));
    let next = "struct C {\n\tint n\n\nstruct D {\n\tint k\n}\n\nT first[T]([]T xs) {\n\treturn xs[0]\n}\n";
    stays(next, "S1.block_unclosed 1: add `}` before line 4\n");
}
