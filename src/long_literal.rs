//! `R26.literal_return_type`: a function literal names a return type that it does not need. It is
//! an error only where the program without the type is checked and means the same.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::checker::lit::LONG_LITERAL;
use crate::checker::{Info, Ty};
use crate::diag::Diag;
use crate::load::{Source, Start};
use crate::{front, Front};

/// Most programs that are checked to find the literals whose type can go.
// ponytail: a literal behind that many needed ones stays valid; check single files if it matters
const MOST_CHECKS: usize = 64;

/// Takes the literals that may be too long out of the hints of `program` and returns those
/// that are.
pub(crate) fn errors(program: &mut Front, start: &Start, source: &dyn Source) -> Vec<Diag> {
    let hints = std::mem::take(&mut program.hints);
    let (found, hints) = hints.into_iter().partition(|d| d.id == LONG_LITERAL);
    program.hints = hints;
    let found: Vec<Diag> = found;
    if found.is_empty() {
        return found;
    }
    let mut trial = Trial {
        start,
        source,
        texts: texts(program),
        meaning: meaning(program, &HashMap::new()),
        checks: 0,
    };
    let mut proven = Vec::new();
    trial.prove(&found, &mut proven);
    proven
}

struct Trial<'a> {
    start: &'a Start<'a>,
    source: &'a dyn Source,
    texts: HashMap<String, String>,
    meaning: HashSet<Fact>,
    checks: usize,
}

/// A source place (from, to) and what the checker knows about it.
type Fact = (u32, u32, String);

impl Trial<'_> {
    /// Adds to `proven` those of `found` that can go together with the ones already there.
    fn prove(&mut self, found: &[Diag], proven: &mut Vec<Diag>) {
        if self.checks == MOST_CHECKS {
            return;
        }
        self.checks += 1;
        let all = [proven.as_slice(), found].concat();
        if self.means_the_same_without(&all) {
            *proven = all;
        } else if found.len() > 1 {
            let (first, second) = found.split_at(found.len() / 2);
            self.prove(first, proven);
            self.prove(second, proven);
        }
    }

    fn means_the_same_without(&self, types: &[Diag]) -> bool {
        let mut texts = self.texts.clone();
        for d in types {
            if !texts.get_mut(&*d.file).is_some_and(|text| shorten(text, d)) {
                return false;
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
        let Ok(program) = front(&start, &shorter) else {
            return false;
        };
        meaning(&program, &moved(&program, types)) == self.meaning
    }
}

/// Applies the fix of `d`, filled with blanks so that everything behind it stays where it is.
fn shorten(text: &mut String, d: &Diag) -> bool {
    let Some(fix) = &d.fix else { return false };
    let place = fix.offset as usize..fix.end as usize;
    let filled = format!("{:>1$}", fix.text, place.len());
    text.replace_range(place, &filled);
    true
}

/// The new starts of the literals by their old ones, in the offsets of the whole program.
fn moved(program: &Front, types: &[Diag]) -> HashMap<u32, u32> {
    let mut starts = HashMap::new();
    for (d, fix) in types.iter().filter_map(|d| Some((d, d.fix.as_ref()?))) {
        let file = program.files.list.iter().find(|f| *f.path == *d.file);
        let base = file.map_or(0, |f| f.offset);
        let short = base + fix.end - fix.text.len() as u32;
        starts.insert(short, base + fix.offset);
    }
    starts
}

fn texts(program: &Front) -> HashMap<String, String> {
    let files = &program.files;
    let own = (0..files.list.len()).filter(|&k| files.list[k].std.is_none());
    own.map(|k| (files.list[k].path.clone(), files.text(k).to_string()))
        .collect()
}

/// The type of every expression and the instance of every call, those of the copies of generic
/// text at the place of that text: the backend makes the program from these.
fn meaning(program: &Front, starts: &HashMap<u32, u32>) -> HashSet<Fact> {
    let info = &program.info;
    let place = |(from, to): (u32, u32)| {
        let from = from % info.stride;
        (*starts.get(&from).unwrap_or(&from), to % info.stride)
    };
    let types = info.exprs.iter().map(|(at, t)| (*at, spelled(info, *t)));
    let calls = info.callees.iter().map(|(at, c)| (*at, c.clone()));
    let facts = types.chain(calls).map(|(at, what)| {
        let (from, to) = place(at);
        (from, to, what)
    });
    facts.collect()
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
