//! `R26.literal_return_type`: a function literal names a return type. The fix takes it away, but
//! only where the program without the type is checked and means the same.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::checker::lit::LONG_LITERAL;
use crate::checker::{Info, Ty};
use crate::diag::Diag;
use crate::load::{Source, Start};
use crate::{front, Front};

/// How often the types that are left over in one statement are tried again.
// ponytail: from the fifth on they share a try, so one that depends on another may stay valid
const MORE_TRIES: usize = 4;

/// Takes the literals with a return type out of the hints of `program`. Where its type changes
/// the program, another place has to tell it, and there is no fix.
pub(crate) fn errors(program: &mut Front, start: &Start, source: &dyn Source) -> Vec<Diag> {
    let hints = std::mem::take(&mut program.hints);
    let (found, hints) = hints.into_iter().partition(|d| d.id == LONG_LITERAL);
    program.hints = hints;
    let found: Vec<Diag> = found;
    if found.is_empty() {
        return found;
    }
    let bases = bases(program);
    let mut trial = Trial {
        start,
        source,
        texts: texts(program),
        literals: literals(&program.info, &bases, &found),
        bases,
        found: &found,
        meaning: HashSet::new(),
        names: HashMap::new(),
    };
    trial.meaning = trial.meaning_of(program, &HashMap::new());
    let needless = trial.needless();
    let judged = found
        .iter()
        .enumerate()
        .map(|(k, d)| match needless.contains(&k) {
            true => d.clone(),
            false => needs_a_place(d.clone()),
        });
    judged.collect()
}

fn needs_a_place(d: Diag) -> Diag {
    let short = d.hint.as_deref().unwrap_or_default();
    let hint = format!("declare a variable with the type first and {short} there");
    Diag {
        hint: Some(hint),
        fix: None,
        ..d
    }
}

/// A place (from, to) in the source of the whole program.
type Span = (u32, u32);

/// What the checker knows about a place, by its number in `names`; `true` for a copy of
/// generic text.
type Fact = (bool, Span, usize);

/// Literals by their index in `found`.
type Set = BTreeSet<usize>;

struct Literal {
    span: Span,
    /// The statement in which its type has an effect: what is around that has a written type.
    statement: Span,
}

struct Trial<'a> {
    start: &'a Start<'a>,
    source: &'a dyn Source,
    texts: HashMap<String, String>,
    bases: HashMap<String, u32>,
    found: &'a [Diag],
    literals: Vec<Literal>,
    meaning: HashSet<Fact>,
    names: HashMap<String, usize>,
}

impl Trial<'_> {
    /// The literals whose types can go together. All are tried at once, so the number of checks
    /// does not grow with them; then those left over in one statement, as one may have failed
    /// only because of another.
    fn needless(&mut self) -> Set {
        let all: Set = (0..self.found.len()).collect();
        let mut needless = self.settle(&Set::new(), all.clone());
        let mut left: HashMap<Span, Vec<usize>> = HashMap::new();
        for k in &all - &needless {
            left.entry(self.literals[k].statement).or_default().push(k);
        }
        left.retain(|_, of_one| of_one.len() > 1);
        for first in 0..MORE_TRIES {
            let again = left
                .values()
                .flat_map(|l| l.iter().skip(first).step_by(MORE_TRIES));
            needless = self.settle(&needless, again.copied().collect());
        }
        needless
    }

    /// `proven` with those of `tried` that can go too. The last check is always one of the
    /// program without exactly the types returned.
    fn settle(&mut self, proven: &Set, mut tried: Set) -> Set {
        while !tried.is_empty() {
            let without = proven | &tried;
            let changes = self.changes_without(&without);
            if changes.is_empty() {
                return without;
            }
            let guilty = self.guilty(&tried, &changes);
            if guilty.is_empty() {
                break;
            }
            tried = &tried - &guilty;
        }
        proven.clone()
    }

    /// Those of `tried` that may be the reason for `changes`: for each place the innermost literal
    /// or statement of theirs around it, where a statement stands for all its literals.
    fn guilty(&self, tried: &Set, changes: &[Span]) -> Set {
        let spans = |k: &usize| [self.literals[*k].span, self.literals[*k].statement];
        let around = |place: &Span| {
            let around = tried.iter().flat_map(spans);
            let around = around.filter(|s| contains(*s, *place));
            around.min_by_key(|s| length(*s))
        };
        let found: HashSet<Span> = changes.iter().filter_map(around).collect();
        // what is around another one may have changed only with it
        let innermost = |s: &Span| !found.iter().any(|i| i != s && contains(*s, *i));
        let guilty: HashSet<Span> = found.iter().copied().filter(innermost).collect();
        let is_guilty = |k: &&usize| spans(k).iter().any(|s| guilty.contains(s));
        tried.iter().filter(is_guilty).copied().collect()
    }

    /// The places where the program without the types of these literals is wrong or means
    /// something else.
    fn changes_without(&mut self, literals: &Set) -> Vec<Span> {
        let mut texts = self.texts.clone();
        for d in literals.iter().map(|&k| &self.found[k]) {
            if let Some(text) = texts.get_mut(&*d.file) {
                shorten(text, d);
            }
        }
        let shorter = Shorter {
            source: self.source,
            texts,
        };
        let start = Start {
            bytes: shorter.texts[self.start.path].as_bytes(),
            ..*self.start
        };
        match front(&start, &shorter) {
            Ok(program) => self.differences(&program, literals),
            Err(checked) => (checked.diags.iter())
                .map(|d| d.pos.offset + self.bases[&*d.file])
                .map(|at| (at, at))
                .collect(),
        }
    }

    /// Another caller makes other copies of generic text. So the copies count only where nothing
    /// else has changed, and there only around the literals: any other is a copy nobody calls.
    fn differences(&mut self, program: &Front, literals: &Set) -> Vec<Span> {
        let new = self.meaning_of(program, &self.moved(literals));
        let changed: Vec<&Fact> = new.symmetric_difference(&self.meaning).collect();
        let any_own = changed.iter().any(|(is_copy, ..)| !is_copy);
        let near = |at: Span| (literals.iter()).any(|&k| contains(self.literals[k].statement, at));
        let counts = |(is_copy, at, _): &&&Fact| if any_own { !is_copy } else { near(*at) };
        changed
            .iter()
            .filter(counts)
            .map(|(_, at, _)| *at)
            .collect()
    }

    /// The new starts of the literals by their old ones.
    fn moved(&self, literals: &Set) -> HashMap<u32, u32> {
        let start = |k: &usize| {
            let fix = self.found[*k].fix.as_ref()?;
            let old = self.literals[*k].span.0;
            Some((old + (fix.end - fix.offset) - fix.text.len() as u32, old))
        };
        literals.iter().filter_map(start).collect()
    }

    /// The type of every expression and the instance of every call: the backend makes the program
    /// from these. `starts` are the new starts of literals by their old ones.
    fn meaning_of(&mut self, program: &Front, starts: &HashMap<u32, u32>) -> HashSet<Fact> {
        let info = &program.info;
        let mut types: HashMap<Ty, usize> = HashMap::new();
        let mut facts = HashSet::with_capacity(info.exprs.len() + info.callees.len());
        for (at, t) in &info.exprs {
            let what =
                *(types.entry(*t)).or_insert_with(|| number(&mut self.names, spelled(info, *t)));
            facts.insert(fact(info, starts, *at, what));
        }
        for (at, callee) in &info.callees {
            let what = number(&mut self.names, callee.clone());
            facts.insert(fact(info, starts, *at, what));
        }
        facts
    }
}

fn number(names: &mut HashMap<String, usize>, name: String) -> usize {
    let next = names.len();
    *names.entry(name).or_insert(next)
}

fn fact(info: &Info, starts: &HashMap<u32, u32>, (from, to): Span, what: usize) -> Fact {
    let start = from % info.stride;
    let start = *starts.get(&start).unwrap_or(&start);
    (from >= info.stride, (start, to % info.stride), what)
}

fn contains(outer: Span, inner: Span) -> bool {
    outer.0 <= inner.0 && inner.1 <= outer.1
}

fn length((from, to): Span) -> u32 {
    to - from
}

fn literals(info: &Info, bases: &HashMap<String, u32>, found: &[Diag]) -> Vec<Literal> {
    let ends: HashMap<u32, u32> = info.lits.keys().copied().collect();
    let literal = |d: &Diag| {
        let from = bases[&*d.file] + d.pos.offset;
        let span = (from, ends[&from]);
        Literal {
            span,
            statement: statement(info, span),
        }
    };
    found.iter().map(literal).collect()
}

/// The innermost statement around `span`, but the value of a function literal belongs to the
/// statement around that one.
fn statement(info: &Info, span: Span) -> Span {
    let around = info.statements.iter().filter(|(s, _)| contains(*s, span));
    let mut around: Vec<_> = around.collect();
    around.sort_by_key(|(s, _)| length(*s));
    let own = around.iter().find(|(_, gives)| !gives).or(around.last());
    own.map_or(span, |(s, _)| *s)
}

/// Where the text of each file begins in that of the whole program.
fn bases(program: &Front) -> HashMap<String, u32> {
    let files = program.files.list.iter();
    files.map(|f| (f.path.clone(), f.offset)).collect()
}

/// Applies the fix of `d`, filled with blanks so that everything behind it stays where it is.
fn shorten(text: &mut String, d: &Diag) {
    if let Some(fix) = &d.fix {
        let place = fix.offset as usize..fix.end as usize;
        let filled = format!("{:>1$}", fix.text, place.len());
        text.replace_range(place, &filled);
    }
}

fn texts(program: &Front) -> HashMap<String, String> {
    let files = &program.files;
    let own = (0..files.list.len()).filter(|&k| files.list[k].std.is_none());
    own.map(|k| (files.list[k].path.clone(), files.text(k).to_string()))
        .collect()
}

/// A text for `t` that is the same in every check of the program.
fn spelled(info: &Info, t: Ty) -> String {
    let of = |t: Ty| spelled(info, t);
    match t {
        Ty::Named(i) => {
            let i = i as usize;
            format!("{}.{}", info.type_modules[i], info.types[i].name)
        }
        Ty::Opt(i) => format!("?({})", of(info.opts[i as usize])),
        Ty::Res(i) => {
            let (ok, error) = info.ress[i as usize];
            format!("({})!({})", of(ok), of(error))
        }
        Ty::List(i) => format!("[]({})", of(info.lists[i as usize])),
        Ty::Map(i) => {
            let (key, value) = info.maps[i as usize];
            format!("map[{}]({})", of(key), of(value))
        }
        Ty::Func(i) => {
            let (ret, params) = &info.ftys[i as usize];
            let params = params.iter().map(|(t, is_mut)| (of(*t), is_mut));
            format!("({})({:?})", of(*ret), params.collect::<Vec<_>>())
        }
        t => format!("{t:?}"),
    }
}

/// The files of the program with other texts.
struct Shorter<'a> {
    source: &'a dyn Source,
    texts: HashMap<String, String>,
}

impl Source for Shorter<'_> {
    fn identity(&self, path: &Path) -> std::io::Result<PathBuf> {
        self.source.identity(path)
    }

    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        match self.texts.get(&*path.to_string_lossy()) {
            Some(text) => Ok(text.clone().into_bytes()),
            None => self.source.read(path),
        }
    }

    fn standard(&self, module: &str) -> Option<&str> {
        self.source.standard(module)
    }
}
