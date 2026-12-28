//! The C of a program: one file, or parts that the C compiler can translate at the same time.
//! A part holds its share of the functions and declares only what these use. The name of a
//! function decides which part it goes to, so a changed function leaves the text of most parts as it
//! was.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use super::names::{hash, Constant};
use super::{Emitter, PRELUDE, RT, RT_INCLUDE, TEST_RUNTIME, UNICODE};

/// A constant or an equality up to this many bytes of C is copied into every part that uses it:
/// a call into another part cannot be inlined.
const SHORT: usize = 300;

/// The runtime functions that know the files of the program: the first part has them for all.
const OWN_FUNCTIONS: &str = "#define DIF_OWN_FN(T, name, args) __attribute__((weak)) T name args
#define DIF_OWN_COLD(T, name, args) __attribute__((weak, cold)) T name args
";
const FOREIGN_FUNCTIONS: &str = "#define DIF_OWN_FN DIF_ELSEWHERE
#define DIF_OWN_COLD __attribute__((cold)) DIF_ELSEWHERE
";

pub(super) struct Helper {
    pub name: String,
    pub header: String,
    pub def: String,
}

/// Lengths of the texts written so far: functions, declarations and definitions of literals.
#[derive(Clone, Copy)]
pub(super) struct Mark {
    code: usize,
    protos: usize,
    defs: usize,
}

/// A function of the program and the text that belongs to it.
pub(super) struct Item {
    name: String,
    start: Mark,
    end: Mark,
}

/// The text of a wrapper, which lies within that of the first function that uses it.
pub(super) struct Shared {
    protos: Range<usize>,
    defs: Range<usize>,
}

/// The C of a program, in the order of the single file.
pub struct Code {
    shows_values: bool,
    settings: String,
    runtime: String,
    tests: bool,
    type_names: Vec<String>,
    types: Vec<(String, String)>,
    fn_types: Vec<(String, String)>,
    helpers: Vec<Helper>,
    protos: String,
    lit_protos: String,
    code: String,
    lit_defs: String,
    items: Vec<Item>,
    shared: BTreeMap<String, Shared>,
    constants: BTreeMap<String, Constant>,
}

/// Something with a name at the top level of the C.
struct Piece {
    name: String,
    decl: String,
    def: String,
    /// Defined in every part that uses it, not in one part for all.
    copied: bool,
}

/// The pieces that the declaration and the definition of a piece name.
struct Uses {
    decl: Vec<usize>,
    def: Vec<usize>,
}

impl Emitter<'_> {
    pub(super) fn mark(&self, code: &str) -> Mark {
        Mark {
            code: code.len(),
            protos: self.lit_protos.len(),
            defs: self.lit_defs.len(),
        }
    }

    /// The function `name` was written since `start`.
    pub(super) fn item(&mut self, name: String, start: Mark, code: &str) {
        let end = self.mark(code);
        self.items.push(Item { name, start, end });
    }

    /// The wrapper `name` was written since `start`.
    pub(super) fn share(&mut self, name: &str, start: Mark) {
        let shared = Shared {
            protos: start.protos..self.lit_protos.len(),
            defs: start.defs..self.lit_defs.len(),
        };
        self.shared.insert(name.to_string(), shared);
    }

    /// The finished program: what `code` needs is known only now.
    pub(super) fn finish(&mut self, tests: bool, protos: String, code: String) -> Code {
        Code {
            shows_values: self.shows_values,
            settings: self.settings(tests),
            runtime: self.runtime(),
            tests,
            type_names: self.type_names(),
            types: self.type_defs(),
            fn_types: self.fn_type_defs(),
            helpers: self.helpers(self.uses.take()),
            protos,
            lit_protos: std::mem::take(&mut self.lit_protos),
            code,
            lit_defs: std::mem::take(&mut self.lit_defs),
            items: std::mem::take(&mut self.items),
            shared: std::mem::take(&mut self.shared),
            constants: self.places.take(),
        }
    }
}

impl Code {
    /// The program as one file.
    pub fn whole(&self) -> String {
        let names = self.type_names.iter();
        let names: String = names.map(|n| type_name(n)).collect();
        let helper_protos = self.helpers.iter().map(|h| h.header.clone() + ";\n");
        let helper_protos: String = helper_protos.collect();
        let mut c = String::new();
        if self.shows_values {
            c.push_str("#define DIF_ASSERT_VALUES\n");
        }
        c.extend([&self.settings, &self.runtime, PRELUDE, &names]);
        c.extend(self.fn_types.iter().map(|t| t.1.as_str()));
        c.extend(self.types.iter().map(|t| t.1.as_str()));
        c.extend([helper_protos.as_str(), &self.protos]);
        c.extend(self.helpers.iter().map(|h| h.def.as_str()));
        c.extend(self.constants.iter().map(|(name, k)| k.inside(name)));
        c.push_str(&self.lit_protos);
        if self.tests {
            c.push_str(TEST_RUNTIME);
        }
        c.extend([self.code.as_str(), &self.lit_defs]);
        c
    }

    /// Bytes of C that belong to the program itself, without the runtime.
    pub fn size(&self) -> usize {
        let helpers: usize = self.helpers.iter().map(|h| h.def.len()).sum();
        self.code.len() + self.lit_defs.len() + helpers
    }

    /// The program as at most `count` files, which need the compiled runtime (DIF_RT_SHARED).
    pub fn parts(&self, count: usize) -> Vec<String> {
        let pieces = self.pieces();
        let uses = uses(&pieces);
        let owned = shares(&pieces, count);
        let used = owned.iter().enumerate().filter(|(_, own)| !own.is_empty());
        used.map(|(k, own)| {
            let constants = if k == 0 {
                self.constant_definitions()
            } else {
                String::new()
            };
            self.head(k == 0) + &part(&pieces, &uses, own) + &constants
        })
        .collect()
    }

    /// What changes with every line of the program: only one part has it.
    fn constant_definitions(&self) -> String {
        let constants = self.constants.iter();
        constants.map(|(name, k)| k.definition(name)).collect()
    }

    fn head(&self, first: bool) -> String {
        let runtime = if first {
            self.runtime.clone()
        } else {
            let rt = RT.replace(RT_INCLUDE, UNICODE);
            rt.replace(OWN_FUNCTIONS, FOREIGN_FUNCTIONS)
        };
        let tests = if self.tests { TEST_RUNTIME } else { "" };
        [&self.settings, &runtime, PRELUDE, tests].concat()
    }

    /// Every type before the types that contain it, all types before the rest.
    fn pieces(&self) -> Vec<Piece> {
        let types = self.types.iter().map(|(name, def)| Piece {
            name: name.clone(),
            decl: type_name(name),
            def: def.clone(),
            copied: true,
        });
        let fn_types = self.fn_types.iter().map(|(name, def)| Piece {
            name: name.clone(),
            decl: def.clone(),
            def: String::new(),
            copied: true,
        });
        let constants = self.constants.iter().map(|(name, k)| Piece {
            name: name.clone(),
            decl: k.declaration(name),
            def: String::new(),
            copied: true,
        });
        types
            .chain(fn_types)
            .chain(constants)
            .chain(self.helpers.iter().flat_map(helper_pieces))
            .chain(self.shared.iter().map(|(name, s)| self.wrapper(name, s)))
            .chain(self.items.iter().map(|i| self.function(i)))
            .collect()
    }

    /// A wrapper and its environment, one for all parts.
    fn wrapper(&self, name: &str, s: &Shared) -> Piece {
        let mut decl = String::new();
        let mut def = String::new();
        for line in self.lit_protos[s.protos.clone()].lines() {
            let line = external(line);
            match line.split_once(" = ") {
                Some((variable, _)) => {
                    decl.push_str(&format!("extern {variable};\n"));
                    def.push_str(&format!("{line}\n"));
                }
                None => decl.push_str(&format!("{line}\n")),
            }
        }
        def.push_str(external(&self.lit_defs[s.defs.clone()]));
        Piece {
            name: name.into(),
            decl,
            def,
            copied: false,
        }
    }

    /// A function of the program with its literals, which no other function names.
    fn function(&self, item: &Item) -> Piece {
        let (start, end) = (item.start, item.end);
        let shared = || self.shared.values();
        let protos = without(
            &self.lit_protos,
            start.protos..end.protos,
            shared().map(|s| &s.protos),
        );
        let defs = without(
            &self.lit_defs,
            start.defs..end.defs,
            shared().map(|s| &s.defs),
        );
        let code = without_line_marks(&self.code[start.code..end.code]);
        if protos.is_empty() && is_short(&code) {
            return function(&item.name, &code, true);
        }
        let mut piece = function(&item.name, &code, false);
        piece.def = [&protos, piece.def.as_str(), &without_line_marks(&defs)].concat();
        piece
    }
}

/// Parts are for `dif run` and `dif test`, where no debugger reads the `#line` of a statement.
fn without_line_marks(code: &str) -> String {
    let lines = code.split_inclusive('\n');
    lines.filter(|l| !l.starts_with("#line ")).collect()
}

fn type_name(name: &str) -> String {
    format!("typedef struct {name} {name};\n")
}

/// `def` is one function; if it is not `copied`, other parts can call it.
fn function(name: &str, def: &str, copied: bool) -> Piece {
    let def = if copied { def } else { external(def) };
    let header = def.split(" {").next().unwrap_or_default();
    Piece {
        name: name.into(),
        decl: format!("{header};\n"),
        def: def.into(),
        copied,
    }
}

/// The declaration or definition at the start of `text`, visible to other files.
fn external(text: &str) -> &str {
    let text = text.strip_prefix("static ").unwrap_or(text);
    text.strip_prefix("inline ").unwrap_or(text)
}

fn is_short(def: &str) -> bool {
    def.starts_with("static inline ") && def.len() <= SHORT
}

/// A descriptor is copied, so that the C compiler knows its values; its functions are not.
fn helper_pieces(h: &Helper) -> Vec<Piece> {
    if !h.header.starts_with("DIF_CONST ") {
        return vec![function(&h.name, &h.def, is_short(&h.def))];
    }
    let (functions, value) = h.def.split_at(h.def.find(&h.header).unwrap_or(0));
    let mut pieces = vec![Piece {
        name: h.name.clone(),
        decl: format!("{};\n", h.header),
        def: value.into(),
        copied: true,
    }];
    for text in functions.split_inclusive("\n}\n") {
        let before = text.split('(').next().unwrap_or_default();
        let name = before.rsplit(' ').next().unwrap_or_default();
        pieces.push(function(name, text, false));
    }
    pieces
}

/// `text[range]` without the ranges `inner`.
fn without<'r>(
    text: &str,
    range: Range<usize>,
    inner: impl Iterator<Item = &'r Range<usize>>,
) -> String {
    let mut inner: Vec<_> = inner
        .filter(|r| range.start <= r.start && r.end <= range.end)
        .collect();
    inner.sort_by_key(|r| r.start);
    let mut kept = String::new();
    let mut from = range.start;
    for r in inner {
        kept.push_str(&text[from..r.start]);
        from = r.end;
    }
    kept + &text[from..range.end]
}

/// The functions of each part: the name picks it, and a full part passes the function on to the
/// next. Sizes are rounded, so that a small change of one function hardly ever moves another.
fn shares(pieces: &[Piece], count: usize) -> Vec<Vec<usize>> {
    let size = |i: usize| pieces[i].def.len().next_multiple_of(256);
    let mut order: Vec<(u64, usize)> = pieces
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.copied)
        .map(|(i, p)| (rank(&p.name), i))
        .collect();
    order.sort_unstable();
    let total: usize = order.iter().map(|&(_, i)| size(i)).sum();
    let room = (total / count * 9 / 8).next_multiple_of(4096);
    let mut filled = vec![0; count];
    let mut shares = vec![Vec::new(); count];
    for (rank, i) in order {
        let home = (rank % count as u64) as usize;
        let mut candidates = (home..count).chain(0..home);
        let part = candidates
            .find(|&k| filled[k] == 0 || filled[k] + size(i) <= room)
            .unwrap_or(home);
        filled[part] += size(i);
        shares[part].push(i);
    }
    shares.iter_mut().for_each(|share| share.sort_unstable());
    shares
}

/// `main` comes first: it is always in the first part.
fn rank(name: &str) -> u64 {
    if name == "main" {
        return 0;
    }
    hash(name)
}

/// Found in the text itself, so nothing a part names can be missing. A local variable called like
/// a function counts, which costs one declaration.
fn uses(pieces: &[Piece]) -> Vec<Uses> {
    let named = pieces.iter().enumerate();
    let known: HashMap<&str, usize> = named.map(|(i, p)| (p.name.as_str(), i)).collect();
    let uses = |text: &str| -> Vec<usize> {
        let words = text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'));
        words.filter_map(|w| known.get(w).copied()).collect()
    };
    let of = |p: &Piece| Uses {
        decl: uses(&p.decl),
        def: uses(&p.def),
    };
    pieces.iter().map(of).collect()
}

/// The functions `own` and before them all they need, everything in the order of `pieces`.
fn part(pieces: &[Piece], uses: &[Uses], own: &[usize]) -> String {
    let mut needed = vec![false; pieces.len()];
    let mut todo = own.to_vec();
    for &i in own {
        todo.extend(&uses[i].def);
    }
    while let Some(i) = todo.pop() {
        if std::mem::replace(&mut needed[i], true) {
            continue;
        }
        todo.extend(&uses[i].decl);
        if pieces[i].copied {
            todo.extend(&uses[i].def);
        }
    }
    let needed = || pieces.iter().zip(&needed).filter(|(_, n)| **n);
    let mut c: String = needed().map(|(p, _)| p.decl.as_str()).collect();
    c.extend(
        needed()
            .filter(|(p, _)| p.copied)
            .map(|(p, _)| p.def.as_str()),
    );
    c.extend(own.iter().map(|&i| pieces[i].def.as_str()));
    c
}
