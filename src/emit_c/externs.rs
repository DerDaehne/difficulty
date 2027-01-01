//! `extern` blocks in C (R17). A C function gets a small wrapper with the name of a function of the
//! program, so calls and function values need nothing special. The headers and the wrappers stand
//! behind all other C: no macro of a header reaches it.
//!
//! `_Static_assert` compares every declaration with the header. If the C compiler rejects a
//! program, a second call reads the `Probe`, whose line numbers tell which declaration is wrong.

use std::collections::HashSet;
use std::fmt::Write;

use super::{Emitter, Unit};
use crate::ast::Func;
use crate::checker::Ty;
use crate::diag::{Diag, Pos};
use crate::emit_c::Code;

/// The types of `std.c` for the C compiler, for programs that use them.
const C_NUMBERS: &str = include_str!("../../rt/dif_c.h");

/// The file name that the C compiler gives in messages about the lines of a probe.
const PROBE: &str = "dif_extern.c";

/// The types a header can have in place of the declared one, as this language and as C write them.
const TYPES: &[(&str, &str)] = &[
    ("c.int", "int"),
    ("c.long", "long"),
    ("c.size", "size_t"),
    ("f64", "double"),
    ("bool", "bool"),
    ("i8", "int8_t"),
    ("i16", "int16_t"),
    ("u8", "uint8_t"),
    ("u16", "uint16_t"),
    ("u32", "uint32_t"),
    ("void", "void"),
];
const WIDTHS_OF_C: &str = "C's int is c.int, long is c.long, size_t is c.size";

#[derive(Default)]
pub struct Externs {
    blocks: Vec<Block>,
    functions: Vec<ExternFn>,
    uses_c_numbers: bool,
}

/// An `extern` block: its header and where that is written.
struct Block {
    header: String,
    at: Place,
}

/// A place in one of the files of the program.
#[derive(Clone)]
struct Place {
    file: String,
    pos: Pos,
}

pub(super) struct ExternFn {
    pub wrapper: String,
    name: String,
    header: String,
    at: Place,
    /// `double d_cbrt(double d_x)`.
    head: String,
    ret: CType,
    params: Vec<(CType, String)>,
}

/// A type as this language and as C write it.
#[derive(Clone, PartialEq)]
struct CType {
    shown: String,
    c: String,
}

/// What a line of the probe checks; the numbers are those of the block, the function and the entry
/// of `TYPES` or `ExternFn::other_params`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Check {
    HeaderFound(usize),
    HeaderCompiles(usize),
    NoMacro(usize),
    Declared(usize),
    IsFunction(usize),
    Signature(usize),
    ParamCount(usize),
    Returns(usize, usize),
    Takes(usize, usize),
    Wrapper(usize),
}

/// The program with one line for each check in place of the wrappers.
pub struct Probe {
    /// What stands before the lines.
    head: String,
    lines: Vec<(Option<Check>, String)>,
}

impl Emitter<'_> {
    pub(super) fn extern_headers(&mut self, unit: &Unit) {
        for &k in unit.order {
            for h in &unit.modules[k].headers {
                let at = self.written_at(h.pos);
                let header = h.name.clone();
                self.externs.blocks.push(Block { header, at });
            }
            let mut std = unit.modules[k].decls.iter().filter_map(|d| match d {
                crate::ast::Decl::Use(u) => u.std_module(),
                _ => None,
            });
            self.externs.uses_c_numbers |= std.any(|module| module == "c");
        }
    }

    /// Notes the function and returns the declaration of its wrapper.
    pub(super) fn extern_fn(&mut self, f: &Func) -> String {
        let types = |t: Ty| CType {
            shown: self.number_name(t),
            c: self.c_ty(t),
        };
        let params = f.params.iter();
        let function = ExternFn {
            wrapper: self.cname(f),
            name: f.name.clone(),
            header: f.header.clone().unwrap_or_default(),
            at: self.written_at(f.pos),
            head: self.header(f),
            ret: types(self.ty_of(&f.ret)),
            params: params
                .map(|p| (types(self.ty_of(&p.ty)), p.name.clone()))
                .collect(),
        };
        let declaration = function.declaration();
        self.externs.functions.push(function);
        declaration
    }

    fn number_name(&self, t: Ty) -> String {
        match t {
            Ty::Num(n) => n.name().into(),
            Ty::Bool => "bool".into(),
            Ty::Void => "void".into(),
            _ => "int".into(),
        }
    }

    fn written_at(&self, pos: Pos) -> Place {
        let mut d = Diag::new("R17.header", pos, "");
        self.files.localize(&mut d);
        Place {
            file: d.file.to_string(),
            pos: d.pos,
        }
    }
}

impl ExternFn {
    pub(super) fn declaration(&self) -> String {
        format!("static {};\n", self.head)
    }

    fn definition(&self) -> String {
        let arguments: Vec<String> = self.params.iter().map(|p| format!("d_{}", p.1)).collect();
        let result = if self.ret.c == "void" { "" } else { "return " };
        // in parentheses the name is no macro with parameters
        let call = format!("{result}({})({});", self.name, arguments.join(", "));
        format!("static {} {{ {call} }}\n", self.head)
    }

    fn has_type(&self, ret: &str, params: &[CType]) -> String {
        let params: Vec<&str> = params.iter().map(|p| p.c.as_str()).collect();
        let params = match params.is_empty() {
            true => "void".to_string(),
            false => params.join(", "),
        };
        let name = &self.name;
        format!(
            "_Static_assert(_Generic(&{name}, {ret} (*)({params}): 1, default: 0), \"{name}\");"
        )
    }

    fn same(&self, a: &str, b: &str) -> String {
        let name = &self.name;
        format!("_Static_assert(__builtin_types_compatible_p({a}, {b}), \"{name}\");")
    }

    fn param_types(&self) -> Vec<CType> {
        self.params.iter().map(|p| p.0.clone()).collect()
    }

    /// The declared parameters, then with another type for one of them or for every `int`.
    fn other_params(&self) -> Vec<Vec<CType>> {
        let declared = self.param_types();
        let others = || TYPES.iter().map(CType::from).filter(|t| t.c != "void");
        let mut all = vec![declared.clone()];
        for k in 0..declared.len() {
            for t in others() {
                let mut changed = declared.clone();
                changed[k] = t;
                all.push(changed);
            }
        }
        for t in others().take(2) {
            let of_int = |p: &CType| {
                if p.shown == "int" {
                    t.clone()
                } else {
                    p.clone()
                }
            };
            all.push(declared.iter().map(of_int).collect());
        }
        all
    }

    /// The call with zeros: its type is what the function returns.
    fn result(&self) -> String {
        let zeros = vec!["0"; self.params.len()];
        format!("__typeof__(({})({}))", self.name, zeros.join(", "))
    }

    fn checks(&self, f: usize) -> Vec<(Option<Check>, String)> {
        let name = &self.name;
        let mut lines = vec![
            (None, format!("#ifdef {name}")),
            (
                Some(Check::NoMacro(f)),
                "_Static_assert(0, \"macro\");".into(),
            ),
            (None, "#endif".into()),
            (
                Some(Check::Declared(f)),
                format!("typedef __typeof__(&{name}) dif_declared_{f};"),
            ),
            (
                Some(Check::IsFunction(f)),
                self.same(
                    &format!("__typeof__(&{name})"),
                    &format!("__typeof__(&*{name})"),
                ),
            ),
            (
                Some(Check::Signature(f)),
                self.has_type(&self.ret.c, &self.param_types()),
            ),
            (
                Some(Check::ParamCount(f)),
                format!("typedef {} dif_result_{f};", self.result()),
            ),
        ];
        lines.extend(self.searches(f));
        lines
    }

    /// Which types the header has in place of the declared ones.
    fn searches(&self, f: usize) -> Vec<(Option<Check>, String)> {
        let mut lines = Vec::new();
        for (k, t) in TYPES.iter().enumerate() {
            let line = self.same(&self.result(), t.1);
            lines.push((Some(Check::Returns(f, k)), line));
        }
        for (k, params) in self.other_params().iter().enumerate() {
            let line = self.has_type(&self.result(), params);
            lines.push((Some(Check::Takes(f, k)), line));
        }
        lines
    }

    /// The declaration that the header asks for, if the checks found it.
    fn found(&self, f: usize, failed: &HashSet<Check>) -> Option<String> {
        let holds = |c: Check| !failed.contains(&c);
        let params = self.other_params();
        let k = (0..params.len()).find(|&k| holds(Check::Takes(f, k)))?;
        let ret = (0..TYPES.len()).find(|&k| holds(Check::Returns(f, k)))?;
        let names = self.params.iter().map(|p| &p.1);
        let params = params[k].iter().zip(names);
        let params: Vec<String> = params.map(|(t, n)| format!("{} {n}", t.shown)).collect();
        Some(format!(
            "{} {}({})",
            TYPES[ret].0,
            self.name,
            params.join(", ")
        ))
    }

    fn diag(&self, f: usize, failed: &HashSet<Check>) -> Option<Diag> {
        let (name, header) = (&self.name, &self.header);
        let fails = |c: Check| failed.contains(&c);
        if fails(Check::Declared(f)) || fails(Check::IsFunction(f)) {
            return Some(self.no_function(fails(Check::NoMacro(f)), fails(Check::Declared(f))));
        }
        if !fails(Check::Signature(f)) {
            let msg = format!("`{name}` cannot be called: a macro in {header} changes the call");
            let hint = "a C function under another name, in a header of your own, can call it";
            return (fails(Check::Wrapper(f)))
                .then(|| self.at.diag("R17.header", msg, hint.into()));
        }
        let (there, hint) = if fails(Check::ParamCount(f)) {
            let there = match self.params.len() {
                0 => ": it has parameters there".into(),
                1 => ": it does not have 1 parameter there".into(),
                n => format!(": it does not have {n} parameters there"),
            };
            (there, WIDTHS_OF_C.to_string())
        } else if let Some(right) = self.found(f, failed) {
            let hint = format!("declare it so; {WIDTHS_OF_C}");
            (format!(": there it is {right}"), hint)
        } else {
            let hint = "float, pointers and `...` cannot be declared yet";
            (String::new(), format!("{WIDTHS_OF_C}; {hint}"))
        };
        let msg = format!("`{name}` is declared differently in {header}{there}");
        Some(self.at.diag("R17.signature", msg, hint))
    }

    /// The header has something else under the name, or nothing.
    fn no_function(&self, is_macro: bool, is_unknown: bool) -> Diag {
        let (name, header) = (&self.name, &self.header);
        let (msg, hint) = if is_macro {
            let msg = format!("`{name}` is a macro in {header}, not a function");
            (
                msg,
                "only functions can be called; write its value as a const",
            )
        } else if is_unknown {
            let msg = format!("{header} declares no function `{name}`");
            (
                msg,
                "check the spelling, or name the header that declares it",
            )
        } else {
            let msg = format!("`{name}` is a variable in {header}, not a function");
            (msg, "only functions can be called; remove the line")
        };
        self.at.diag("R17.not_in_header", msg, hint.into())
    }
}

impl From<&(&str, &str)> for CType {
    fn from(t: &(&str, &str)) -> CType {
        CType {
            shown: t.0.into(),
            c: t.1.into(),
        }
    }
}

impl Place {
    fn diag(&self, id: &'static str, msg: String, hint: String) -> Diag {
        let mut d = Diag::new(id, self.pos, msg).hint(hint);
        d.file = self.file.as_str().into();
        d
    }
}

impl Externs {
    pub(super) fn functions(&self) -> impl Iterator<Item = &ExternFn> {
        self.functions.iter()
    }

    pub(super) fn c_numbers(&self) -> &'static str {
        if self.uses_c_numbers {
            C_NUMBERS
        } else {
            ""
        }
    }

    /// The headers in the order of the program, each once.
    fn headers(&self) -> Vec<&str> {
        let mut seen = HashSet::new();
        let all = self.blocks.iter().map(|b| b.header.as_str());
        all.filter(|h| seen.insert(*h)).collect()
    }

    fn includes(&self) -> String {
        let headers = self.headers().into_iter();
        headers.map(|h| format!("#include <{h}>\n")).collect()
    }

    /// The end of the program as one file.
    pub(super) fn all(&self) -> String {
        self.end(true, |_| true)
    }

    /// The end of part `k`, whose C so far is `c`: the wrappers it calls. The first part compares
    /// all functions with the headers.
    pub(super) fn end_of_part(&self, k: usize, c: &str) -> String {
        self.end(k == 0, |f| c.contains(&f.declaration()))
    }

    fn end(&self, checks: bool, needs: impl Fn(&ExternFn) -> bool) -> String {
        let needed: Vec<&ExternFn> = self.functions.iter().filter(|f| needs(f)).collect();
        if self.blocks.is_empty() || !checks && needed.is_empty() {
            return String::new();
        }
        let mut c = format!("#line 1 \"{PROBE}\"\n{}", self.includes());
        for f in self.functions.iter().filter(|_| checks) {
            c.push_str(&f.has_type(&f.ret.c, &f.param_types()));
            c.push('\n');
        }
        c.extend(needed.iter().map(|f| f.definition()));
        c
    }

    fn probe_lines(&self) -> Vec<(Option<Check>, String)> {
        let mut lines = Vec::new();
        for (k, b) in self.blocks.iter().enumerate() {
            let header = &b.header;
            lines.extend([
                (None, format!("#if __has_include(<{header}>)")),
                (
                    Some(Check::HeaderCompiles(k)),
                    format!("#include <{header}>"),
                ),
                // an unfinished declaration goes on here
                (
                    Some(Check::HeaderCompiles(k)),
                    format!("typedef int dif_behind_{k};"),
                ),
                (None, "#else".into()),
                (
                    Some(Check::HeaderFound(k)),
                    "_Static_assert(0, \"header\");".into(),
                ),
                (None, "#endif".into()),
            ]);
        }
        let functions = self.functions.iter().enumerate();
        lines.extend(functions.flat_map(|(k, f)| f.checks(k)));
        for (k, f) in self.functions.iter().enumerate() {
            let line = f.definition().trim_end().to_string();
            lines.push((Some(Check::Wrapper(k)), line));
        }
        lines
    }

    /// One message for each header that is missing or does not compile, and for each function of
    /// the others that is wrong.
    fn diags(&self, said: &Said) -> Vec<Diag> {
        let mut diags = Vec::new();
        let mut bad_headers = HashSet::new();
        for (k, b) in self.blocks.iter().enumerate() {
            if let Some(diag) = said.header_diag(k, b) {
                bad_headers.insert(&b.header);
                diags.push(diag);
            }
        }
        let mut failed = said.failed.clone();
        // gcc reports a name that is not declared only once
        for (k, f) in self.functions.iter().enumerate() {
            let mut same = self.functions.iter().enumerate();
            if same.any(|(j, g)| f.name == g.name && said.failed.contains(&Check::Declared(j))) {
                failed.insert(Check::Declared(k));
            }
        }
        let functions = self.functions.iter().enumerate();
        let functions = functions.filter(|(_, f)| !bad_headers.contains(&f.header));
        diags.extend(functions.filter_map(|(k, f)| f.diag(k, &failed)));
        in_order(diags)
    }
}

/// The lines of the probe with an error.
struct Said {
    failed: HashSet<Check>,
    /// The first error inside of a header: the block and `file:line:column`.
    in_header: Option<(usize, String)>,
}

impl Said {
    fn header_diag(&self, k: usize, block: &Block) -> Option<Diag> {
        let header = &block.header;
        let (msg, hint) = if self.failed.contains(&Check::HeaderFound(k)) {
            let msg = format!("the C compiler finds no header `{header}`");
            let hint = "check the spelling, or install the package with the header; CPATH names more folders to search";
            (msg, hint)
        } else if self.failed.contains(&Check::HeaderCompiles(k)) {
            let at = self.in_header.as_ref().filter(|(j, _)| *j == k);
            let at = at.map_or(String::new(), |(_, at)| format!(", first at {at}"));
            let msg = format!("the C compiler finds an error in `{header}`{at}");
            let hint = "if it needs another header first, put an `extern` block with that header before this one";
            (msg, hint)
        } else {
            return None;
        };
        Some(block.at.diag("R17.header", msg, hint.into()))
    }
}

impl Probe {
    pub fn c(&self) -> String {
        self.c_with(|_| true)
    }

    /// The probe for a compiler that stops at the first error, without the lines that failed in
    /// `stderr`, the answers so far. A function
    /// that is right needs no search.
    // ponytail: one call for each wrong line; tcc takes a few ms, a function about 40 calls
    pub fn rest(&self, stderr: &str) -> String {
        let failed = self.read(stderr).failed;
        let is_searched = |f| {
            let fails = |check: Check| failed.contains(&check);
            let no_function = fails(Check::Declared(f)) || fails(Check::IsFunction(f));
            fails(Check::Signature(f)) && !no_function && !fails(Check::ParamCount(f))
        };
        let stays = |check: Check| match check {
            _ if failed.contains(&check) => false,
            Check::Returns(f, _) | Check::Takes(f, _) => is_searched(f),
            _ => true,
        };
        self.c_with(stays)
    }

    pub fn failures(&self, stderr: &str) -> usize {
        self.read(stderr).failed.len()
    }

    /// A line that is left out stays empty: the others keep their numbers.
    fn c_with(&self, stays: impl Fn(Check) -> bool) -> String {
        let mut c = format!("{}#line 1 \"{PROBE}\"\n", self.head);
        for (check, line) in &self.lines {
            if check.is_none_or(&stays) {
                c.push_str(line);
            }
            c.push('\n');
        }
        c
    }

    /// Did the C compiler read the lines of the probe? One of the checks fails for every function,
    /// because no function returns two types.
    pub fn is_read(&self, stderr: &str) -> bool {
        stderr.contains(PROBE)
    }

    /// Reads where the errors are. What the C compiler says in words is not needed, only the word
    /// `error`: it was started with the messages of the C locale.
    fn read(&self, stderr: &str) -> Said {
        let mut said = Said {
            failed: HashSet::new(),
            in_header: None,
        };
        // the line of the probe that includes the header of the next messages
        let mut included = None;
        for line in stderr.lines() {
            let is_error = line.contains(" error: ") || line.contains(" fatal error: ");
            let check = self.line_in(line);
            if !is_error && !line.contains(" note: ") && !line.contains(" warning: ") {
                included = check.or(included);
                continue;
            }
            let Some(check) = check.or(included).filter(|_| is_error) else {
                continue;
            };
            said.failed.insert(check);
            if let (Check::HeaderCompiles(k), None, true) =
                (check, &said.in_header, included.is_some())
            {
                let at = line.split(": ").next().unwrap_or_default();
                said.in_header = Some((k, at.to_string()));
            }
        }
        said
    }

    /// The check of the line that `text` names as `dif_extern.c:12`.
    fn line_in(&self, text: &str) -> Option<Check> {
        let rest = &text[text.find(PROBE)? + PROBE.len()..];
        let digits = rest.strip_prefix(':')?;
        let end = digits.find(|c: char| !c.is_ascii_digit());
        let number: usize = digits[..end.unwrap_or(digits.len())].parse().ok()?;
        self.lines.get(number.checked_sub(1)?)?.0
    }
}

/// `extern` declarations and what the C compiler says about them.
impl Code {
    pub fn has_externs(&self) -> bool {
        !self.externs.blocks.is_empty()
    }

    /// The names of the headers, as the `extern` blocks write them.
    pub fn headers(&self) -> Vec<&str> {
        self.externs.headers()
    }

    pub fn extern_probe(&self) -> Probe {
        let (head, lines) = (self.without_externs(), self.externs.probe_lines());
        Probe { head, lines }
    }

    /// The messages for what the C compiler said about `probe`; none: the declarations are right.
    pub fn extern_diags(&self, probe: &Probe, stderr: &str) -> Vec<Diag> {
        self.externs.diags(&probe.read(stderr))
    }

    pub fn extern_count(&self) -> usize {
        self.externs.functions.len()
    }

    /// A program that needs the `extern` functions `which` and nothing else.
    pub fn link_probe(&self, which: std::ops::Range<usize>) -> String {
        let mut c = format!(
            "#define _XOPEN_SOURCE 700\n#include <stdint.h>\n{}",
            self.externs.includes()
        );
        c.push_str("int main(void) {\n    void (*volatile f)(void);\n");
        for f in &self.externs.functions[which] {
            let _ = writeln!(c, "    f = (void (*)(void))&{};", f.name);
        }
        c + "    return f == 0;\n}\n"
    }

    /// The messages for the `extern` functions that the linker does not find.
    pub fn not_linked(&self, which: &[usize]) -> Vec<Diag> {
        let missing = which.iter().map(|&k| &self.externs.functions[k]);
        let diag = |f: &ExternFn| {
            let msg = format!(
                "`{}` is declared in {}, but the C library does not have it",
                f.name, f.header
            );
            let hint = "only the C library and its part for mathematics are linked; other libraries cannot be used yet";
            f.at.diag("R17.not_linked", msg, hint.into())
        };
        in_order(missing.map(diag).collect())
    }
}

/// By file and place, those of one file together.
fn in_order(mut diags: Vec<Diag>) -> Vec<Diag> {
    diags.sort_by_key(|d| (d.file.to_string(), d.pos.offset));
    diags
}
