//! `dif doc` and `dif llms`.

use std::collections::BTreeSet;

use dif::doc::{Entry, Page};

mod dif_command;

/// stdout, stderr and the exit code of `dif`.
fn dif(args: &[&str]) -> (String, String, i32) {
    let run = dif_command::dif().args(args).output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (
        text(run.stdout),
        text(run.stderr),
        run.status.code().unwrap(),
    )
}

fn doc(name: &str) -> String {
    let (out, err, code) = dif(&["doc", name]);
    assert_eq!((err.as_str(), code), ("", 0), "{name}");
    out
}

/// The names of a page, methods with their type.
fn names(page: &Page) -> Vec<String> {
    let full = |e: &Entry| match &e.of {
        Some(of) => format!("{of}.{}", e.name),
        None => e.name.clone(),
    };
    page.entries().map(full).collect()
}

fn page(name: &str) -> Page {
    let page = dif::doc::pages().into_iter().find(|p| p.name == name);
    page.unwrap_or_else(|| panic!("no page {name}"))
}

#[test]
fn a_name_gives_its_signature_and_comment() {
    assert_eq!(
        doc("str.split_once"),
        "?[]str str.split_once(str separator)
    The two parts before and behind the first separator; `none` if it is not there. An empty
    separator aborts.
"
    );
    assert_eq!(
        doc("print"),
        "void print[T](T value)\n    Writes the value and a line end to stdout.\n"
    );
    let decode = "T!Err decode[T](str text)
    Reads the text into the type of the place: `User user = try json.decode(text)`.
";
    assert_eq!(doc("json.decode"), decode);
    assert_eq!(doc("std.json.decode"), decode);
    assert_eq!(doc("map.add"), doc("map[K]V.add"));
    assert_eq!(doc("list.push"), doc("[]T.push"));
}

#[test]
fn a_type_of_a_module_comes_whole_with_its_methods() {
    assert_eq!(
        doc("process.Output"),
        "struct Output {\n\tstr stdout\n\tstr stderr\n}\n    What the program wrote.\n"
    );
    let source = doc("random.Source");
    let heads = [
        "struct Source {",
        "int Source.between(",
        "f64 Source.fraction(",
    ];
    for head in heads {
        assert!(source.lines().any(|l| l.starts_with(head)), "{source}");
    }
    assert!(!source.contains("shuffle"), "{source}");
}

#[test]
fn constants_under_one_comment_stay_together() {
    let text = doc("time.DAY");
    assert!(text.starts_with("const int MILLISECOND = 1_000_000\n"));
    assert!(text.contains("\nconst int DAY = 24 * HOUR\n    Spans in nanoseconds"));
    assert!(!text.contains("DAY_SECONDS"), "{text}");
}

#[test]
fn a_page_of_a_whole_number_type_names_that_type() {
    assert!(doc("u8").contains("\nu8 u8.min(u8 other)\n"));
    assert!(doc("int").contains("\n?u8 int.to_u8()\n"));
}

#[test]
fn a_module_shows_what_is_public_and_nothing_else() {
    let of = |name| names(&page(name));
    let json = "Value Err Err.text parse decode encode write Value.at Value.set";
    assert_eq!(of("json").join(" "), json);
    assert_eq!(of("cli").join(" "), "Err options parse Err.text");
    let process = "Command Output Err run Command.run Err.text";
    assert_eq!(of("process").join(" "), process);
    let fs = "Kind Info list info make_dir remove rename join";
    assert_eq!(of("fs").join(" "), fs);
    assert_eq!(of("math"), ["PI"]);
    assert!(!doc("fs").contains("pub "));
    assert!(!doc("fs").contains("os.fs_list"));
}

#[test]
fn the_overview_names_every_type_and_module() {
    let (out, _, code) = dif(&["doc"]);
    assert_eq!(code, 0);
    for page in dif::doc::pages() {
        let line = format!("  {} ", page.name);
        assert!(out.lines().any(|l| l.starts_with(&line)), "{}", page.name);
    }
}

#[test]
fn an_unknown_name_ends_with_a_suggestion_and_exit_code_2() {
    for (name, message) in [
        ("jsonn", "there is no `jsonn`; did you mean `json`?"),
        (
            "jsn.decode",
            "there is no `jsn.decode`; did you mean `json.decode`?",
        ),
        (
            "json.decod",
            "`json` has no `decod`; did you mean `json.decode`?",
        ),
        ("jsn", "there is no `jsn`; did you mean `json`?"),
        ("tiem", "there is no `tiem`; did you mean `time`?"),
        ("proces", "there is no `proces`; did you mean `process`?"),
        ("strr", "there is no `strr`; did you mean `str`?"),
        ("mep", "there is no `mep`; did you mean `map`?"),
        ("lizt", "there is no `lizt`; did you mean `list`?"),
        ("str.splt", "`str` has no `splt`; did you mean `str.split`?"),
        ("list.psh", "`list` has no `psh`; did you mean `list.push`?"),
        ("split", "there is no `split`; did you mean `str.split`?"),
        (
            "parse",
            "there is no `parse`; did you mean `cli.parse` or `csv.parse` or `json.parse`?",
        ),
        (
            "json.whatever",
            "`json` has no `whatever`; `dif doc json` shows all of it",
        ),
        (
            "whatever",
            "there is no `whatever`; `dif doc` lists what there is",
        ),
        ("xyz", "there is no `xyz`; `dif doc` lists what there is"),
        // two letters away from `json`: changed, missing
        ("jzzn", "there is no `jzzn`; `dif doc` lists what there is"),
        ("jn", "there is no `jn`; `dif doc` lists what there is"),
        // a helper that is not public
        (
            "fs.kind_of",
            "`fs` has no `kind_of`; `dif doc fs` shows all of it",
        ),
    ] {
        let want = (String::new(), format!("dif: {message}\n"), 2);
        assert_eq!(dif(&["doc", name]), want);
    }
    assert_eq!(dif(&["doc", "json", "decode"]).2, 2);
    assert_eq!(dif(&["doc", "--all"]).2, 2);
}

#[test]
fn llms_gives_the_file_byte_for_byte() {
    let run = dif_command::dif().arg("llms").output().unwrap();
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/llms.txt");
    assert!(run.stdout == std::fs::read(file).unwrap());
    assert_eq!((run.stderr.len(), run.status.code()), (0, Some(0)));
    assert_eq!(dif(&["llms", "json"]).2, 2);
}

#[test]
fn a_line_has_at_most_100_columns() {
    let mut texts = vec![dif(&["doc"]).0];
    texts.extend(dif::doc::pages().iter().map(|p| doc(&p.name)));
    for line in texts.iter().flat_map(|t| t.lines()) {
        let columns = line.replace('\t', "    ").chars().count();
        assert!(columns <= 100, "{columns}: {line}");
    }
}

#[test]
fn everything_has_a_comment() {
    for page in dif::doc::pages() {
        assert!(!page.about.is_empty(), "{}", page.name);
        assert_eq!(page.example.is_empty(), !page.is_module, "{}", page.name);
        for group in &page.groups {
            assert!(!group.about.is_empty(), "{}", group.entries[0].signature);
        }
    }
}

/// The values that the `print` lines of an example promise in their comment.
fn promised(example: &[String]) -> String {
    let prints = example
        .iter()
        .filter(|l| l.trim_start().starts_with("print("));
    let value = |l: &String| {
        let (_, value) = l.split_once(" // ").unwrap_or_else(|| panic!("{l}"));
        format!("{}\n", value)
    };
    prints.map(value).collect()
}

#[test]
fn the_example_of_every_module_prints_what_it_says() {
    let mut modules = Vec::new();
    let mut layouts = Vec::new();
    for page in dif::doc::pages().into_iter().filter(|p| p.is_module) {
        let folder =
            std::env::temp_dir().join(format!("dif-doc-{}-{}", std::process::id(), page.name));
        std::fs::create_dir_all(&folder).unwrap();
        let text = page.example.join("\n") + "\n";
        let start = dif::Start::single("main.dif", text.as_bytes());
        let laid_out = dif::format_program(&start, &dif::Memory::default());
        std::fs::write(folder.join("main.dif"), &text).unwrap();
        let run = dif_command::dif()
            .current_dir(&folder)
            .args(["run", "main.dif"])
            .output()
            .unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        layouts.push((text, laid_out.unwrap()));
        assert_eq!(String::from_utf8_lossy(&run.stderr), "", "{}", page.name);
        let out = String::from_utf8_lossy(&run.stdout);
        assert_eq!(out, promised(&page.example), "{}", page.name);
        modules.push(page.name);
    }
    assert_eq!(modules, dif::checker::STD_MODULES);
    for (text, laid_out) in layouts {
        assert_eq!(laid_out, text, "not as `dif fmt` writes it:\n{laid_out}");
    }
}

// ---- the list of what the compiler provides, against the compiler ----

#[test]
fn the_list_has_the_names_of_the_compiler_and_no_others() {
    for (of, known) in dif::checker::built_in_names() {
        let page = page(of);
        // `int(x)` is a conversion, `IoErr` and `read_lines` are no function of the compiler
        let other = |e: &&Entry| {
            e.signature.starts_with(&format!("{0} {0}(", e.name))
                || e.name == "IoErr"
                || e.of.as_deref() == Some("IoErr")
                || (of == "io" && e.name == "read_lines")
        };
        let listed: BTreeSet<&str> = (page.entries())
            .filter(|e| !other(e))
            .map(|e| e.name.as_str())
            .collect();
        let known: BTreeSet<&str> = known.iter().copied().collect();
        assert_eq!(listed, known, "{of}");
    }
    let c_types = dif::checker::Num::ALL.iter().filter_map(|n| n.in_c());
    assert_eq!(names(&page("c")).len(), c_types.clone().count());
    for name in c_types {
        assert!(doc(&format!("c.{name}")).starts_with(&format!("c.{name} ")));
    }
}

fn replaced(text: &str, types: &[(&str, &str)]) -> String {
    let is_name = |c: char| c.is_alphanumeric() || c == '_';
    let mut words: Vec<String> = Vec::new();
    for c in text.chars() {
        match words.last_mut() {
            Some(word) if is_name(c) && word.ends_with(is_name) => word.push(c),
            _ => words.push(c.to_string()),
        }
    }
    for word in &mut words {
        if let Some((_, new)) = types.iter().find(|(old, _)| old == word) {
            *word = new.to_string();
        }
    }
    words.concat()
}

/// The parts of `R T.name(P a, Q b)`: the result, what stands before `(`, the parameters.
fn parts(signature: &str) -> (&str, &str, Vec<&str>) {
    let result_end = signature
        .find(") ")
        .filter(|_| signature.starts_with("[]("));
    let (from, _) = signature
        .match_indices('(')
        .find(|(k, _)| result_end.is_none_or(|end| *k > end))
        .unwrap();
    let (head, rest) = (&signature[..from], &signature[from + 1..]);
    let (result, called) = head.rsplit_once(' ').unwrap();
    let inner = rest.strip_suffix(')').unwrap();
    let mut depth = 0;
    let params = inner.split(|c| {
        depth += i32::from(c == '(') - i32::from(c == ')');
        c == ',' && depth == 0
    });
    let params = params.map(str::trim).filter(|p| !p.is_empty());
    (result, called, params.collect())
}

/// A function that calls what the signature describes with values of its types and puts the result
/// where a `Probe` belongs: the message names the real type.
fn probe(page: &str, signature: &str) -> String {
    let (result, called, mut params) = parts(signature);
    let (of, name) = called.rsplit_once('.').unwrap_or(("", called));
    let changes = params.first() == Some(&"mut self");
    params.retain(|p| *p != "mut self");
    let values: Vec<&str> = params
        .iter()
        .map(|p| p.rsplit_once(' ').unwrap().1)
        .collect();
    let receiver = match (of, changes) {
        ("" | "c", _) => None,
        (of, true) => Some(format!("mut {of} subject")),
        (of, false) => Some(format!("{of} subject")),
    };
    let place = match (&receiver, page) {
        (Some(_), _) => "subject.",
        (None, "io" | "os" | "c") => &format!("{page}."),
        _ => "",
    };
    let name = name.split('[').next().unwrap();
    let call = format!("{place}{name}({})", values.join(", "));
    // `expect_panic` takes only a text that is written out
    let call = call.replace("expect_panic(text", "expect_panic(\"a\"");
    let all: Vec<&str> = receiver.as_deref().into_iter().chain(params).collect();
    let call = match (page, name, result) {
        ("io", "lines", _) => format!("for Probe line in {call}: print(line)"),
        (_, _, "void") => call,
        _ => format!("Probe found = {call}"),
    };
    // `expect_panic` is for tests only, and there are no parameters in one
    if name.starts_with("expect") {
        return format!("test \"probe\" {{\n\tstr text = \"a\"\n\tbool condition = text == \"a\"\n\tvoid() action = (): print(1)\n\t{call}\n\tprint(text)\n\taction()\n\tprint(condition)\n}}\n");
    }
    format!("void probe({}) {{\n\t{call}\n}}\n", all.join(", "))
}

/// The messages of the compiler about a call with this signature.
fn messages(page: &str, signature: &str) -> Vec<String> {
    let modules = "use std.c\nuse std.io\nuse std.os\n\nstruct Probe {\n\tint n\n}\n\n";
    let program = format!("{modules}{}\nvoid main() {{\n}}\n", probe(page, signature));
    let found = dif::check_source(&program);
    let rest = |d: &dif::diag::Diag| format!("{}: {}", d.id, d.msg);
    found.iter().map(rest).collect()
}

/// The result of the signature as the message about a `Probe` names it.
fn expected(page: &str, signature: &str) -> Vec<String> {
    let (result, called, _) = parts(signature);
    let result = match (page, called) {
        ("io", "lines") => result.trim_start_matches("[](").trim_end_matches(')'),
        _ => result,
    };
    match result {
        "void" => Vec::new(),
        _ => vec![format!("R8.type_mismatch: expected Probe, found {result}")],
    }
}

/// What stands for the type parameters: each signature is tried with every line that fits it.
const TYPES: [[(&str, &str); 5]; 2] = [
    [
        ("T", "str"),
        ("K", "str"),
        ("V", "int"),
        ("R", "bool"),
        ("N", "int"),
    ],
    [
        ("T", "int"),
        ("K", "int"),
        ("V", "f64"),
        ("R", "str"),
        ("N", "i16"),
    ],
];

#[test]
fn the_compiler_takes_every_signature_of_the_list() {
    let mut tried = 0;
    for page in dif::doc::pages() {
        if !dif::checker::built_in_names()
            .iter()
            .any(|k| k.0 == page.name)
            && page.name != "c"
        {
            continue;
        }
        for entry in page.entries() {
            let is_type = entry.signature.starts_with("enum ");
            let is_written_in_dif = entry.name == "read_lines";
            if is_type || is_written_in_dif {
                continue;
            }
            for types in &TYPES {
                let signature = replaced(&entry.signature, types);
                let signature = signature.replace(" IoErr.", " io.IoErr.");
                // `join` is a method of a list of texts alone
                if entry.name == "join" && signature.contains("[]int") {
                    continue;
                }
                let want = expected(&page.name, &signature);
                assert_eq!(messages(&page.name, &signature), want, "{signature}");
                tried += 1;
            }
        }
    }
    assert!(tried > 200, "{tried}");
}

#[test]
fn the_probe_finds_a_wrong_signature() {
    for wrong in [
        "int str.trim()",
        "?int str.len()",
        "str str.split(str separator)",
        "str str.trim(int n)",
        "str str.repeat(str count)",
        "void []int.push(int value)",
        "int []int.len(mut self)",
        "void []int.pop(mut self)",
        "str str.cut()",
    ] {
        assert_ne!(messages("", wrong), expected("", wrong), "{wrong}");
    }
}
