//! Names and types (spec R1–R11, R13–R15, R28, R29). Runs only on a module without
//! lexical or syntax errors, so every diagnostic here has its own cause.
//!
//! Two passes: the first collects what each function does directly (prints,
//! changes a parameter or `self`, calls whom with what); a fixpoint derives which
//! functions change their `mut` parameters and `self` and which have an effect
//! (R6, R7, R13). The second pass reports, using those derived facts.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::Hash;

use crate::ast::*;
use crate::diag::{Diag, Fix, Pos};
use crate::files::Files;
use crate::files::IO_ERR_KEY;
use crate::generics::{self, Flow, Request};
use crate::lexer::Fmt;
use crate::live::{self, CallChanges};
use crate::parser::written_as;

mod cli;
mod csv;
mod derive;
mod extern_fn;
mod forms;
mod generic;
mod json;
pub(crate) mod lit;
mod missing;
mod modules;
mod short;
use modules::Names;
mod p2c;
mod place;
mod typedef;
mod variant;
pub use forms::Forms;
pub(crate) use forms::Span;
pub(crate) use generic::extra_type_args;
pub use modules::{imports, order, Import, Whole};
pub(crate) use p2c::is_c_number;
pub use p2c::{built_in_names, STD_MODULES};
use place::{Given, Site};

/// The sized number types of part 2c (R8); `int` is `Ty::Int`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub enum Num {
    I8,
    I16,
    I32,
    U8,
    U16,
    U32,
    U64,
    F64,
    /// `c.int`, `c.long` and `c.size` (R17): the widths are those of the C compiler.
    CInt,
    CLong,
    CSize,
}

impl Num {
    pub const ALL: [Num; 11] = [
        Num::I8,
        Num::I16,
        Num::I32,
        Num::U8,
        Num::U16,
        Num::U32,
        Num::U64,
        Num::F64,
        Num::CInt,
        Num::CLong,
        Num::CSize,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Num::I8 => "i8",
            Num::I16 => "i16",
            Num::I32 => "i32",
            Num::U8 => "u8",
            Num::U16 => "u16",
            Num::U32 => "u32",
            Num::U64 => "u64",
            Num::F64 => "f64",
            Num::CInt => "c.int",
            Num::CLong => "c.long",
            Num::CSize => "c.size",
        }
    }

    /// `int` for `c.int`; `None` for the types that are no part of `std.c`.
    pub fn in_c(self) -> Option<&'static str> {
        self.name().strip_prefix("c.")
    }

    /// The name within a C name.
    pub fn c_part(self) -> String {
        self.name().replace('.', "_")
    }

    /// For the types of C an assumption (spec R17): what the program does follows the C compiler.
    pub fn bits(self) -> u32 {
        match self {
            Num::I8 | Num::U8 => 8,
            Num::I16 | Num::U16 => 16,
            Num::I32 | Num::U32 | Num::CInt => 32,
            Num::U64 | Num::F64 | Num::CLong | Num::CSize => 64,
        }
    }

    pub fn signed(self) -> bool {
        !matches!(self, Num::U8 | Num::U16 | Num::U32 | Num::U64 | Num::CSize)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub enum Ty {
    Int,
    Bool,
    Str,
    Void,
    /// `i8 … u64` and `f64` (part 2c).
    Num(Num),
    Rune,
    /// An integer literal expression that has no type yet: it takes the type of its
    /// place (R8); without one it is `int`.
    IntLit,
    /// A float literal expression: `f64`.
    FloatLit,
    /// A `struct` or `enum` of the module, by index in the type table.
    Named(u32),
    /// `?T`: index of `T` in `Info::opts`.
    Opt(u32),
    /// `T!E`: index of `(T, E)` in `Info::ress`.
    Res(u32),
    /// `[]T`: index of `T` in `Info::lists`.
    List(u32),
    /// `map[K]V`: index of `(K, V)` in `Info::maps`.
    Map(u32),
    /// `R(T1, mut T2)`: index in `Info::ftys`. Only the type of a parameter, a literal or a block.
    Func(u32),
    /// Already reported; silences everything that depends on it.
    Err,
}

impl Ty {
    /// `int`, `i8 … u64` (a literal counts as `int`).
    fn is_int(self) -> bool {
        matches!(self, Ty::Int | Ty::IntLit) || matches!(self, Ty::Num(n) if n != Num::F64)
    }

    fn is_float(self) -> bool {
        matches!(self, Ty::Num(Num::F64) | Ty::FloatLit)
    }

    /// A number or a literal: the types R8 lets a literal take.
    pub(crate) fn is_number(self) -> bool {
        self.is_int() || self.is_float()
    }

    fn is_lit(self) -> bool {
        matches!(self, Ty::IntLit | Ty::FloatLit)
    }

    /// Range of an integer type.
    fn range(self) -> Option<(i128, i128)> {
        match self {
            Ty::Int | Ty::IntLit => Some((i64::MIN as i128, i64::MAX as i128)),
            Ty::Num(n) if n != Num::F64 => {
                let b = n.bits();
                Some(if n.signed() {
                    (-(1i128 << (b - 1)), (1i128 << (b - 1)) - 1)
                } else {
                    (0, (1i128 << b) - 1)
                })
            }
            _ => None,
        }
    }

    /// Bits of an integer type.
    fn bits(self) -> u32 {
        match self {
            Ty::Num(n) => n.bits(),
            _ => 64,
        }
    }

    fn signed(self) -> bool {
        !matches!(self, Ty::Num(n) if !n.signed())
    }
}

/// What is known about a value at compile time (R8: literals and `const`).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Val {
    /// An integer computed exactly, not yet checked against the range of its type.
    Int(i128),
    /// A `f64` computed in IEEE 754 (R29).
    Float(f64),
    /// Some other value that is fixed at compile time.
    Known,
    Runtime,
}

const LATER_TYPES: &[&str] = &["f32"];
const BUILTINS: &[&str] = &[
    "print",
    "range",
    "repeat",
    "expect",
    "expect_panic",
    "assert",
];

/// Longest chain of global consts that use each other.
const MAX_CONST_DEPTH: u32 = 256;

/// Constant `int` values by expression span (byte offsets), for the C emitter.
pub type Folded = HashMap<(u32, u32), i64>;

/// The body of a `struct` or `enum` type, with resolved types.
pub enum TypeBody {
    Struct(Vec<(String, Ty)>),
    Enum(Vec<(String, Vec<(Ty, String)>)>),
}

pub struct TypeDef {
    /// The key of the type: its name, or `Pair[int,str]` for an instance of a generic type.
    pub name: String,
    /// The name without type arguments: how the text form names the type (R28).
    pub base: String,
    pub body: TypeBody,
}

/// What the C emitter takes from the checker, so it never derives types again.
pub struct Info {
    pub folded: Folded,
    /// Type of every checked expression, by span (byte offsets).
    pub exprs: HashMap<(u32, u32), Ty>,
    /// `Ty::Named(i)` is `types[i]`.
    pub types: Vec<TypeDef>,
    /// The file index each entry of `types` is declared in.
    pub type_modules: Vec<usize>,
    /// `Ty::Opt(i)` is `?opts[i]`.
    pub opts: Vec<Ty>,
    /// `Ty::Res(i)` is `ress[i].0 ! ress[i].1`.
    pub ress: Vec<(Ty, Ty)>,
    /// The program uses a form of part 2b (results, optionals, `try`, tests).
    pub part2b: bool,
    /// `Ty::List(i)` is `[]lists[i]`.
    pub lists: Vec<Ty>,
    /// `Ty::Map(i)` is `map[maps[i].0]maps[i].1`.
    pub maps: Vec<(Ty, Ty)>,
    /// The program uses a form of part 2c (collections, number widths, f64, rune, std
    /// modules); the C backend rejects it until it is implemented.
    pub part2c: bool,
    /// `Ty::Func(i)` is `ftys[i].0(ftys[i].1)`: return type, parameter types with `mut`.
    pub ftys: Vec<(Ty, Vec<(Ty, bool)>)>,
    /// Function literals and blocks by span: their type and the names they capture.
    pub lits: HashMap<(u32, u32), LitInfo>,
    /// Reads of a variable (by span) after which it is never read again: the backend moves
    /// them instead of copying (`live::moves`).
    pub moves: HashSet<(u32, u32)>,
    /// Hints (`dif check --hints`): not errors.
    pub hints: Vec<Diag>,
    /// What `dif fmt` may write shorter or in another order.
    pub forms: Forms,
    /// The instance a call or a type application calls, by span: `max[int]` for `max(3, 5)` (R27),
    /// with the mark of its file.
    pub callees: HashMap<(u32, u32), String>,
    /// The enum a generic enum name stands for, by span of that name: `Tree` in `Tree.Leaf(3)`.
    pub enum_bases: HashMap<(u32, u32), u32>,
    /// By file index: a type written with type arguments by the key of the instance it means, with
    /// the mark of its file if that is another one.
    pub aliases: Vec<HashMap<String, String>>,
    /// By file index: `typedef` names by the type they stand for (R2).
    pub typedefs: Vec<HashMap<String, Ty>>,
    /// Types that only exist for the check of generic text; they get no code.
    pub hidden: HashSet<Ty>,
    /// The distance of the byte offsets of two copies of generic text: `offset % stride` is the
    /// place in the source.
    pub stride: u32,
    /// The span of the expressions of every statement, and whether it gives the value of a body.
    pub statements: Vec<((u32, u32), bool)>,
}

/// A function literal (R26): its function type and the values it captures (name, type).
pub struct LitInfo {
    pub ty: Ty,
    pub captures: Vec<(String, Ty)>,
}

/// What a round of the checker asks of the driver (R27).
pub struct Asked {
    pub requests: Vec<Request>,
    pub flows: Vec<Flow>,
    pub oversized: Option<(String, Pos)>,
}

pub fn check(whole: &Whole, stride: u32) -> (Vec<Diag>, Info, Asked) {
    let mut first = Checker::new(whole, stride, None);
    first.program();
    let derived = derive(&first.fns, &first.facts);
    let mut c = Checker::new(whole, stride, Some(derived));
    c.program();
    let mut proven = HashMap::new();
    if !c.old_forms.is_empty() {
        let mut bare = Checker::new(whole, stride, None);
        bare.bare = true;
        bare.program();
        proven = c.proven_old_forms(&bare);
    }
    let hidden = c.hidden_types();
    let typedefs = (0..c.stored.len()).map(|k| c.names_of_types(k)).collect();
    let aliases = c.stored.iter_mut();
    let aliases = aliases.map(|names| std::mem::take(&mut names.aliases));
    let aliases = aliases.collect();
    let types = c
        .types
        .iter()
        .map(|t| TypeDef {
            // the backend writes the standard type as programs do
            name: match t.key {
                IO_ERR_KEY => t.name.to_string(),
                key => key.to_string(),
            },
            base: generics::base_of(t.key).to_string(),
            body: match &t.kind {
                Kind::Struct(fs) => {
                    TypeBody::Struct(fs.iter().map(|f| (f.name.to_string(), f.ty)).collect())
                }
                Kind::Enum(vs) => TypeBody::Enum(
                    vs.iter()
                        .map(|v| {
                            let fs = v.fields.iter().map(|(t, n)| (*t, n.to_string()));
                            (v.name.to_string(), fs.collect())
                        })
                        .collect(),
                ),
            },
        })
        .collect();
    c.keep_own_values();
    let type_modules = c.types.iter();
    let type_modules = type_modules.map(|t| whole.files.of_offset(t.pos.offset % stride));
    let info = Info {
        folded: c.folded,
        exprs: c.exprs,
        type_modules: type_modules.collect(),
        types,
        opts: c.opts,
        ress: c.ress,
        part2b: c.uses_2b,
        lists: c.lists,
        maps: c.maps,
        part2c: c.uses_2c,
        ftys: c.ftys,
        lits: c.lits,
        moves: c.moves,
        hints: c.hints,
        forms: c.forms.without_kept(),
        callees: c.callees,
        enum_bases: c.enum_bases,
        aliases,
        typedefs,
        hidden,
        stride,
        statements: c.statements,
    };
    // a declaration keeps its defaults while a call still needs them: the call is fixed first
    for (key, i) in c.default_fixes {
        if c.named_calls.contains(&key) {
            c.diags[i].fix = None;
        }
    }
    let mut diags = c.diags;
    diags.extend(c.block_diags);
    diags.extend(c.const_diags);
    for d in &mut diags {
        if !d.id.starts_with("R27.type_arg_inferred") {
            continue;
        }
        if let Some((plain, fix)) = proven.remove(&d.pos.offset) {
            d.hint = Some(plain);
            d.fix = Some(Box::new(fix));
        }
    }
    let asked = Asked {
        requests: c.requests,
        flows: c.flows,
        oversized: c.oversized,
    };
    (diags, info, asked)
}

/// `void main()` for `dif run`/`dif build` (R1); `dif check` of a library does not need it.
pub fn main_diag(m: &Module) -> Option<Diag> {
    let main = m.decls.iter().find_map(|d| match d {
        Decl::Func(f) if f.name == "main" && f.recv.is_none() => Some(f),
        _ => None,
    });
    let hint = "a program starts in void main() { … }";
    let start = Pos {
        line: 1,
        col: 1,
        offset: 0,
    };
    match main {
        None => Some(Diag::new("R1.no_main", start, "no `main` function").hint(hint)),
        Some(f) if f.ret.name != "void" && !f.ret.name.starts_with("void!") => {
            let msg = format!(
                "`main` returns {}, but must return void or void!E",
                f.ret.name.replace("_.", "")
            );
            Some(Diag::new("R1.main_signature", f.pos, msg).hint(hint))
        }
        Some(f) if !f.params.is_empty() => {
            Some(Diag::new("R1.main_params", f.pos, "`main` takes no parameters").hint(hint))
        }
        Some(_) => None,
    }
}

struct FieldInfo<'a> {
    name: &'a str,
    ty: Ty,
    pos: Pos,
    default: Option<&'a Expr>,
}

struct VariantInfo<'a> {
    name: &'a str,
    pos: Pos,
    fields: Vec<(Ty, &'a str)>,
}

enum Kind<'a> {
    Struct(Vec<FieldInfo<'a>>),
    Enum(Vec<VariantInfo<'a>>),
}

struct TypeInfo<'a> {
    /// The name in messages: `Pair[int, str]`.
    name: &'a str,
    /// The name the checker looks the type up by: `Pair[int,str]`.
    key: &'a str,
    /// `Some(ordered)` for the type that stands for a type parameter in its generic text.
    opaque: Option<bool>,
    pos: Pos,
    kind: Kind<'a>,
    methods: HashMap<&'a str, usize>,
}

#[derive(Default)]
struct TypeIndex {
    opts: HashMap<Ty, u32>,
    ress: HashMap<(Ty, Ty), u32>,
    lists: HashMap<Ty, u32>,
    maps: HashMap<(Ty, Ty), u32>,
    ftys: HashMap<(Ty, Vec<(Ty, bool)>), u32>,
}

/// The place of `item` in `all`, where it is added if it is new.
fn interned<T: Clone + Eq + Hash>(all: &mut Vec<T>, index: &mut HashMap<T, u32>, item: T) -> u32 {
    *index.entry(item).or_insert_with_key(|item| {
        all.push(item.clone());
        all.len() as u32 - 1
    })
}

struct ParamInfo<'a> {
    ty: Ty,
    is_mut: bool,
    name: &'a str,
}

/// A function or method, by index (its id).
struct FnInfo<'a> {
    decl: &'a Func,
    params: Vec<ParamInfo<'a>>,
    ret: Ty,
    recv: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Slot {
    Param(usize),
    SelfSlot,
}

/// What a function does directly; `deps` say "if the callee changes its slot,
/// I change mine".
#[derive(Default, Clone)]
struct Facts {
    prints: bool,
    changes: Vec<bool>,
    changes_self: bool,
    deps: Vec<(usize, Slot, Slot)>,
    calls: Vec<usize>,
}

#[derive(Clone)]
struct Derived {
    changes: Vec<bool>,
    changes_self: bool,
    effect: bool,
    /// Functions reachable through calls.
    reaches: Vec<bool>,
}

fn derive(fns: &[FnInfo], facts: &[Facts]) -> Vec<Derived> {
    let mut d: Vec<Derived> = facts
        .iter()
        .map(|f| Derived {
            changes: f.changes.clone(),
            changes_self: f.changes_self,
            effect: false,
            reaches: vec![false; facts.len()],
        })
        .collect();
    for (i, f) in facts.iter().enumerate() {
        let mut open = f.calls.clone();
        while let Some(c) = open.pop() {
            if !std::mem::replace(&mut d[i].reaches[c], true) {
                open.extend(&facts[c].calls);
            }
        }
    }
    loop {
        let mut changed = false;
        for (i, f) in facts.iter().enumerate() {
            for &(callee, from, to) in &f.deps {
                let src = match from {
                    Slot::Param(j) => d[callee].changes.get(j).copied().unwrap_or(false),
                    Slot::SelfSlot => fns[callee].decl.mut_self.is_some(),
                };
                let tgt = match to {
                    Slot::Param(k) => &mut d[i].changes[k],
                    Slot::SelfSlot => &mut d[i].changes_self,
                };
                if src && !*tgt {
                    *tgt = true;
                    changed = true;
                }
            }
            let mut_change = fns[i]
                .params
                .iter()
                .zip(&d[i].changes)
                .any(|(p, c)| p.is_mut && *c);
            let effect = f.prints
                || fns[i].decl.mut_self.is_some()
                || mut_change
                || fns[i].decl.header.is_some()
                || f.calls.iter().any(|&c| d[c].effect);
            if effect && !d[i].effect {
                d[i].effect = true;
                changed = true;
            }
        }
        if !changed {
            return d;
        }
    }
}

#[derive(Clone)]
enum ConstState<'a> {
    Todo(&'a VarDecl),
    Busy,
    Done(Ty, Val, Pos),
}

struct Local {
    name: String,
    ty: Ty,
    is_const: bool,
    val: Val,
    pos: Pos,
    slot: Option<Slot>,
    /// Assigned without a declaration, which was reported: a later declaration of it is fine.
    assumed: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Ctx {
    Loop,
    Switch,
}

struct Checker<'a> {
    whole: &'a Whole<'a>,
    src: &'a str,
    /// The module being checked, its file index, and which of `types` are its own.
    m: &'a Module,
    cur_mod: usize,
    own_types: std::ops::Range<usize>,
    /// By declaration of `m`: is it the first of its name, so that it counts?
    accepted: Vec<bool>,
    /// The names of every other module, by file index.
    stored: Vec<Names<'a>>,
    types: Vec<TypeInfo<'a>>,
    type_ids: HashMap<&'a str, u32>,
    fns: Vec<FnInfo<'a>>,
    funcs: HashMap<&'a str, usize>,
    consts: HashMap<&'a str, ConstState<'a>>,
    /// By the place of a global const whose value is a variant: its name, and whether it holds
    /// values.
    variant_consts: HashMap<u32, (&'a str, bool)>,
    scopes: Vec<Vec<Local>>,
    /// The function being checked, by id.
    cur: Option<usize>,
    ctx: Vec<Ctx>,
    /// Unknown names already reported: each once.
    unknown: Vec<String>,
    const_depth: u32,
    const_too_deep: bool,
    in_default: bool,
    last_callee: Option<usize>,
    facts: Vec<Facts>,
    derived: Option<Vec<Derived>>,
    call_changes: CallChanges,
    /// The `try` in front of a loop that unpacks the source once, by span (R11).
    tried_once: HashSet<(u32, u32)>,
    /// The changes of a variable by a call, by offset, and whether the call gives a value (R6).
    answers: HashMap<u32, bool>,
    /// The variables declared with a value of their own, by offset: no parameters, loop variables
    /// or bindings, where a change of the copy is a mistake.
    variables: HashSet<u32>,
    /// `switch` statements (by offset) that are complete or already reported (R10).
    complete: HashSet<u32>,
    /// Names declared in the function being checked (for lost changes, R6).
    fn_locals: HashSet<String>,
    diags: Vec<Diag>,
    /// `R25.default_param` diagnostics with a fix, by declaration (offset of its name), and the
    /// declarations a call still passes by name: their defaults must stay (R25).
    default_fixes: Vec<(u32, usize)>,
    named_calls: HashSet<u32>,
    /// `typedef T Name` (R2): the declarations, the types they stand for once resolved, and
    /// the names being resolved (a name met again there is a cycle).
    typedefs: HashMap<&'a str, &'a TypedefDecl>,
    typedef_tys: HashMap<&'a str, Ty>,
    typedef_busy: Vec<&'a str>,
    folded: Folded,
    exprs: HashMap<(u32, u32), Ty>,
    opts: Vec<Ty>,
    ress: Vec<(Ty, Ty)>,
    lists: Vec<Ty>,
    /// The places of the types in `opts`, `ress`, `lists`, `maps` and `ftys`.
    index: TypeIndex,
    maps: Vec<(Ty, Ty)>,
    uses_2c: bool,
    /// Standard modules brought in by `use` (R16).
    imports: Vec<&'a str>,
    /// Set while a type is written for a hint: the file names a module by what it binds.
    pasting: std::cell::Cell<bool>,
    /// The type arguments of each instance of a generic type, to write it anywhere.
    inst_args: HashMap<u32, Vec<Ty>>,
    /// The accepted `use` lines: each binds one name of the file.
    uses: Vec<&'a UseDecl>,
    /// The type of the place an expression is read for (a list literal, `repeat`).
    place_ty: Ty,
    /// The operands of `try` and the left sides of `??` by their span, with the span of the `try`.
    opened: HashMap<(u32, u32), Option<(u32, u32)>>,
    /// The generic calls and variants whose instance the driver still has to write.
    waiting: HashSet<(u32, u32)>,
    /// Hints for a lost change at a position (a `pop` whose list is never read again).
    lost_hints: HashMap<u32, String>,
    moves: HashSet<(u32, u32)>,
    hints: Vec<Diag>,
    /// The values of branches and cases, by offset: `dif fmt` may set them on a line of their own,
    /// where `int a { … }` would be a declaration.
    branch_values: HashSet<u32>,
    /// Function literals, by offset, whose place does not tell their return type.
    untold_literals: HashSet<u32>,
    /// Function literals, by offset, that may lose or lack their return type: does their place
    /// tell it, and the first value they return.
    own_values: Vec<(u32, bool, &'a Expr)>,
    forms: Forms,
    /// Reading the place of an assignment (a map entry in it is R30).
    assigning: bool,
    /// A builtin method or function called last: does it have an effect (R13)?
    last_effect: Option<bool>,
    /// A literal-only expression is read for a `f64` place: `7 / 2` is `3.5` (R8).
    lit_float: bool,
    /// Inside a `test` block (R18).
    in_test: bool,
    /// Inside `{…}` of a string, where no string literal can be written.
    in_text: bool,
    uses_2b: bool,
    /// Names of the tests seen so far, for duplicates.
    tests: Vec<(&'a str, Pos)>,
    ftys: Vec<(Ty, Vec<(Ty, bool)>)>,
    /// The variable whose value is being checked: a literal in it cannot call it (R26).
    declaring: Option<String>,
    /// The function literals being checked, innermost last.
    frames: Vec<LitFrame<'a>>,
    lits: HashMap<(u32, u32), LitInfo>,
    /// Calls (by span) that pass a literal or a function with an effect (R13).
    call_lit: HashSet<(u32, u32)>,
    /// `Some` while a call with a block after it is checked (R26); inside, the type of the
    /// parameter the block stands for once a count check found one (`block_fills`).
    block_slot: Option<Option<Ty>>,
    /// `R26.block_argument`, kept apart from `diags` until the end: the block says nothing
    /// about the call, so no check that asks for earlier errors counts it (R13, R6).
    block_diags: Vec<Diag>,
    /// Effect of the literal checked last.
    last_lit_effect: bool,
    /// The return type of the literal that `map` is about to check (its result type, §4.7).
    preset_ret: Option<Ty>,
    /// The `return`s of the body being checked, for the hints that need all of them.
    returns: Given,
    /// The same for the value of the declaration being checked, whose branches it can come from.
    declared: Given,
    /// Calls whose type mismatch is reported at the method name (`map`, §4.7).
    name_pos: HashMap<(u32, u32), Pos>,
    /// The generic declarations (R27), apart from the declarations of the module.
    templates: &'a [Decl],
    stride: u32,
    gen_funcs: HashMap<&'a str, &'a Func>,
    gen_types: HashMap<&'a str, GenType<'a>>,
    /// Instances the program needs that the module does not have yet.
    requests: Vec<Request>,
    /// The instances asked for, by the file and key, and whether a copy asks.
    requested: HashSet<(usize, String, bool)>,
    /// The type arguments the program itself writes or infers, also for instances it already has.
    flows: Vec<Flow>,
    /// The first generic declaration whose type arguments are too long to be written.
    oversized: Option<(String, Pos)>,
    /// Type arguments written where a value stands, by the place of their `[` (R27).
    old_forms: BTreeMap<u32, OldForm>,
    /// Checks as if no value had written type arguments: what the program means once `dif fix`
    /// removed them.
    bare: bool,
    /// Expressions whose last check found no type. Their place may stand in `exprs` instead.
    untyped: HashSet<(u32, u32)>,
    /// The span of the expressions checked so far in the current statement.
    extent: Option<(u32, u32)>,
    statements: Vec<((u32, u32), bool)>,
    /// Errors of global consts, apart from `diags`: a const is checked once, on first use, also
    /// when that use is only looked at (`quiet`).
    const_diags: Vec<Diag>,
    /// The argument being looked at for the inference of an outer generic call.
    peek_at: Option<(u32, u32)>,
    /// The last look at each argument, by its span. It also holds when the body of a function
    /// literal is checked again: every name in it has a written type.
    looks: HashMap<(u32, u32), Look>,
    callees: HashMap<(u32, u32), String>,
    /// The keys of the type arguments of each generic call and variant outside
    /// the copies, by span: the copies take them from here (R27).
    chosen: HashMap<(u32, u32), Vec<String>>,
    enum_bases: HashMap<(u32, u32), u32>,
    aliases: HashMap<String, String>,
}

/// Type arguments written where a value stands: `[int]` in `empty[int]()`.
struct OldForm {
    end: u32,
    /// The expression without them.
    plain: String,
    /// The span of the innermost statement around them.
    statement: Option<(u32, u32)>,
}

/// What a look at an argument found: its type and the errors it dropped.
struct Look {
    ty: Ty,
    errors: Vec<Diag>,
    /// `Checker::unknown` before the look: such a name is no error a second time.
    unknown: Vec<String>,
}

/// How much was reported at some point (`Checker::reported`).
struct Reported {
    diags: usize,
    hints: usize,
    unknown: usize,
}

/// A generic `struct` or `enum` with its methods.
struct GenType<'a> {
    decl: &'a Decl,
    tparams: &'a [TParam],
    pos: Pos,
    methods: Vec<&'a Func>,
}

impl GenType<'_> {
    /// The type for a file that only uses it; its methods are checked in its own.
    fn imported(&self) -> Self {
        GenType {
            methods: Vec::new(),
            ..*self
        }
    }
}

/// A function literal being checked: names declared outside it are captured (R26).
struct LitFrame<'a> {
    ret: Ty,
    /// Nobody told `ret` yet: the next `return` with a value does.
    ret_open: bool,
    /// For a literal with a written return type: the type its first returned value has alone, and
    /// that value.
    first_return: Option<&'a Expr>,
    /// `scopes.len()` before its parameters.
    base: usize,
    captured: Vec<(String, Ty)>,
    declared: Vec<String>,
    changed: Vec<String>,
    effect: bool,
}

impl<'a> Checker<'a> {
    fn new(whole: &'a Whole<'a>, stride: u32, derived: Option<Vec<Derived>>) -> Self {
        let files = whole.modules.len();
        Checker {
            whole,
            src: &whole.files.src,
            m: &whole.modules[0],
            cur_mod: 0,
            own_types: 0..0,
            accepted: Vec::new(),
            stored: (0..files).map(|_| Names::default()).collect(),
            types: Vec::new(),
            type_ids: HashMap::new(),
            fns: Vec::new(),
            funcs: HashMap::new(),
            consts: HashMap::new(),
            variant_consts: HashMap::new(),
            scopes: Vec::new(),
            cur: None,
            ctx: Vec::new(),
            unknown: Vec::new(),
            const_depth: 0,
            const_too_deep: false,
            in_default: false,
            last_callee: None,
            facts: Vec::new(),
            derived,
            call_changes: HashMap::new(),
            tried_once: HashSet::new(),
            answers: HashMap::new(),
            variables: HashSet::new(),
            complete: HashSet::new(),
            fn_locals: HashSet::new(),
            diags: Vec::new(),
            default_fixes: Vec::new(),
            named_calls: HashSet::new(),
            typedefs: HashMap::new(),
            typedef_tys: HashMap::new(),
            typedef_busy: Vec::new(),
            folded: HashMap::new(),
            exprs: HashMap::new(),
            opts: Vec::new(),
            ress: Vec::new(),
            lists: Vec::new(),
            index: TypeIndex::default(),
            maps: Vec::new(),
            uses_2c: false,
            imports: Vec::new(),
            pasting: Default::default(),
            inst_args: HashMap::new(),
            uses: Vec::new(),
            place_ty: Ty::Err,
            opened: HashMap::new(),
            waiting: HashSet::new(),
            lost_hints: HashMap::new(),
            moves: HashSet::new(),
            hints: Vec::new(),
            branch_values: HashSet::new(),
            untold_literals: HashSet::new(),
            own_values: Vec::new(),
            forms: Forms::default(),
            assigning: false,
            last_effect: None,
            lit_float: false,
            in_test: false,
            in_text: false,
            uses_2b: false,
            tests: Vec::new(),
            ftys: Vec::new(),
            declaring: None,
            frames: Vec::new(),
            lits: HashMap::new(),
            call_lit: HashSet::new(),
            block_slot: None,
            block_diags: Vec::new(),
            last_lit_effect: false,
            preset_ret: None,
            returns: Given::default(),
            declared: Given::default(),
            name_pos: HashMap::new(),
            templates: &whole.templates[0],
            stride,
            gen_funcs: HashMap::new(),
            gen_types: HashMap::new(),
            requests: Vec::new(),
            requested: HashSet::new(),
            flows: Vec::new(),
            oversized: None,
            old_forms: BTreeMap::new(),
            bare: false,
            untyped: HashSet::new(),
            extent: None,
            statements: Vec::new(),
            const_diags: Vec::new(),
            peek_at: None,
            looks: HashMap::new(),
            callees: HashMap::new(),
            chosen: HashMap::new(),
            enum_bases: HashMap::new(),
            aliases: HashMap::new(),
        }
    }

    fn reported(&self) -> Reported {
        Reported {
            diags: self.diags.len(),
            hints: self.hints.len(),
            unknown: self.unknown.len(),
        }
    }

    /// Drops what was reported since `mark`; a name reported since then is reported again when
    /// it is met again.
    fn unreport(&mut self, mark: &Reported) {
        self.diags.truncate(mark.diags);
        self.hints.truncate(mark.hints);
        self.unknown.truncate(mark.unknown);
    }

    fn err(&mut self, code: &'static str, pos: Pos, msg: impl Into<String>, hint: Option<String>) {
        let mut d = Diag::new(code, pos, msg);
        d.hint = hint;
        self.diags.push(d);
    }

    /// A byte offset of the source: the offsets of the copies of a generic declaration are
    /// moved by multiples of the stride (`generics.rs`).
    pub(super) fn off(&self, o: u32) -> usize {
        (o % self.stride) as usize
    }

    fn text(&self, e: &Expr) -> &'a str {
        self.span(e.pos.offset, e.end)
    }

    fn span(&self, from: u32, to: u32) -> &'a str {
        self.src.get(self.off(from)..self.off(to)).unwrap_or("")
    }

    fn at(&self, p: Pos) -> String {
        self.whole.files.place(p.line, p.col)
    }

    fn tn(&self, t: Ty) -> String {
        match t {
            Ty::Int | Ty::IntLit => "int".into(),
            Ty::Bool => "bool".into(),
            Ty::Str => "str".into(),
            Ty::Void => "void".into(),
            Ty::Num(n) => self.number_text(n),
            Ty::FloatLit => "f64".into(),
            Ty::Rune => "rune".into(),
            Ty::Named(id) => self.type_text(id, self.pasting.get()),
            Ty::Opt(i) => format!("?{}", self.tn_elem(self.opts[i as usize])),
            Ty::Res(i) => {
                let (t, e) = self.ress[i as usize];
                format!("{}!{}", self.tn(t), self.tn(e))
            }
            Ty::List(i) => format!("[]{}", self.tn_elem(self.lists[i as usize])),
            Ty::Map(i) => {
                let (k, v) = self.maps[i as usize];
                format!("map[{}]{}", self.tn_elem(k), self.tn_elem(v))
            }
            Ty::Func(i) => {
                let (r, ps) = &self.ftys[i as usize];
                let ps: Vec<String> = ps
                    .iter()
                    .map(|(t, m)| format!("{}{}", if *m { "mut " } else { "" }, self.tn(*t)))
                    .collect();
                format!("{}({})", self.tn(*r), ps.join(", "))
            }
            Ty::Err => "?".into(),
        }
    }

    /// An element type: a result needs parentheses (`[](int!E)`).
    fn tn_elem(&self, t: Ty) -> String {
        match t {
            Ty::Res(_) | Ty::Func(_) => format!("({})", self.tn(t)),
            _ => self.tn(t),
        }
    }

    fn zero(&self, t: Ty) -> &'static str {
        match t {
            Ty::Int | Ty::IntLit => "0",
            Ty::Num(Num::F64) | Ty::FloatLit => "0.0",
            Ty::Num(_) => "0",
            Ty::Bool => "false",
            Ty::Str => "\"\"",
            Ty::Rune => "'a'",
            Ty::List(_) => "[]",
            Ty::Map(_) => "{}",
            Ty::Opt(_) => "none",
            Ty::Res(i) => self.zero(self.ress[i as usize].0),
            _ => "…",
        }
    }

    /// Does the type use a form of part 2c?
    fn is_2c(&self, t: Ty) -> bool {
        match t {
            Ty::Num(_) | Ty::Rune | Ty::FloatLit | Ty::List(_) | Ty::Map(_) => true,
            Ty::Opt(i) => self.is_2c(self.opts[i as usize]),
            Ty::Res(i) => {
                let (a, b) = self.ress[i as usize];
                self.is_2c(a) || self.is_2c(b)
            }
            _ => false,
        }
    }

    /// `?t`; an already reported type stays reported.
    fn opt(&mut self, t: Ty) -> Ty {
        if t == Ty::Err {
            return t;
        }
        self.uses_2b = true;
        Ty::Opt(interned(&mut self.opts, &mut self.index.opts, t))
    }

    /// `t!e`.
    fn res(&mut self, t: Ty, e: Ty) -> Ty {
        if t == Ty::Err || e == Ty::Err {
            return Ty::Err;
        }
        self.uses_2b = true;
        Ty::Res(interned(&mut self.ress, &mut self.index.ress, (t, e)))
    }

    /// `[]t`.
    fn list(&mut self, t: Ty) -> Ty {
        if t == Ty::Err {
            return t;
        }
        self.uses_2c = true;
        Ty::List(interned(&mut self.lists, &mut self.index.lists, t))
    }

    /// `r(ps)`.
    fn func_ty(&mut self, r: Ty, ps: Vec<(Ty, bool)>) -> Ty {
        if r == Ty::Err || ps.iter().any(|p| p.0 == Ty::Err) {
            return Ty::Err;
        }
        Ty::Func(interned(&mut self.ftys, &mut self.index.ftys, (r, ps)))
    }

    /// `map[k]v`.
    fn map(&mut self, k: Ty, v: Ty) -> Ty {
        if k == Ty::Err || v == Ty::Err {
            return Ty::Err;
        }
        self.uses_2c = true;
        Ty::Map(interned(&mut self.maps, &mut self.index.maps, (k, v)))
    }

    /// The `T` of `?T` and `T!E`.
    fn inner(&self, t: Ty) -> Option<Ty> {
        match t {
            Ty::Opt(i) => Some(self.opts[i as usize]),
            Ty::Res(i) => Some(self.ress[i as usize].0),
            _ => None,
        }
    }

    /// Does a value of type `got` fit where `want` is expected? A `T` fits `?T` and
    /// `T!E`, and so `?T!E` (R31).
    fn fits_place(&self, want: Ty, got: Ty) -> bool {
        want == got
            || (got != Ty::Void && self.inner(want).is_some_and(|w| self.fits_place(w, got)))
    }

    /// Functions that end without a value: `void` and `void!E`.
    fn no_value(&self, t: Ty) -> bool {
        t == Ty::Void || self.inner(t) == Some(Ty::Void) && matches!(t, Ty::Res(_))
    }

    /// Struct and enum types that a type holds by value (a list or map keeps its
    /// elements in its own memory, an array inline: R5).
    fn named_in(&self, t: Ty, out: &mut Vec<u32>) {
        match t {
            Ty::Named(id) => out.push(id),
            Ty::Opt(i) => self.named_in(self.opts[i as usize], out),
            Ty::Res(i) => {
                let (a, b) = self.ress[i as usize];
                self.named_in(a, out);
                self.named_in(b, out);
            }
            _ => {}
        }
    }

    fn is_struct(&self, t: Ty) -> bool {
        matches!(t, Ty::Named(id) if matches!(self.types[id as usize].kind, Kind::Struct(_)))
    }

    fn enum_id(&self, name: &str) -> Option<u32> {
        let id = *self.type_ids.get(name)?;
        matches!(self.types[id as usize].kind, Kind::Enum(_)).then_some(id)
    }

    // ---- module ----

    /// The names of all types and what each `typedef` stands for.
    fn declare_types(&mut self) {
        let m = self.m;
        // 0. `use std.…` lines (R16)
        let mut other = false;
        for d in &m.decls {
            match d {
                Decl::Use(u) => self.use_decl(u, other),
                _ => other = true,
            }
        }
        self.import_types();
        // 0b. generic declarations: only their names, the copies come from the driver (R27)
        self.register_templates();
        // 1. the names of all types, so fields and signatures can use them in any order
        self.own_types.start = self.types.len();
        self.accepted = vec![false; m.decls.len()];
        for (k, d) in m.decls.iter().enumerate() {
            let (name, pos, shown) = match d {
                Decl::Struct(s) => (s.name.as_str(), s.pos, s.display.as_deref()),
                Decl::Enum(e) => (e.name.as_str(), e.pos, e.display.as_deref()),
                _ => continue,
            };
            if self.new_module_name(name, pos) {
                let kind = match d {
                    Decl::Struct(_) => Kind::Struct(Vec::new()),
                    _ => Kind::Enum(Vec::new()),
                };
                self.type_ids.insert(name, self.types.len() as u32);
                self.types.push(TypeInfo {
                    name: shown.unwrap_or(name),
                    key: name,
                    opaque: name.starts_with('$').then(|| name.starts_with("$$")),
                    pos,
                    kind,
                    methods: HashMap::new(),
                });
                self.accepted[k] = true;
            }
        }
        self.own_types.end = self.types.len();
        // 1b. typedef names, then what each stands for (R2): in any order, a cycle reported once
        for d in &m.decls {
            if let Decl::Typedef(t) = d {
                if self.new_module_name(&t.name, t.pos) {
                    self.typedefs.insert(&t.name, t);
                }
            }
        }
        for d in &m.decls {
            if let Decl::Typedef(t) = d {
                if self.typedefs.contains_key(t.name.as_str()) {
                    self.typedef_ty(&t.name);
                }
            }
        }
    }

    fn fields_and_variants(&mut self) {
        for (k, d) in self.m.decls.iter().enumerate() {
            if !self.accepted[k] {
                continue;
            }
            match d {
                Decl::Struct(s) => self.struct_fields(s),
                Decl::Enum(e) => self.enum_variants(e),
                _ => {}
            }
        }
    }

    /// Functions, methods and consts, without their bodies and values.
    fn declare_values(&mut self) {
        for (k, d) in self.m.decls.iter().enumerate() {
            match d {
                Decl::Func(f) if f.recv.is_some() => self.accepted[k] = self.add_method(f),
                Decl::Func(f) if self.new_module_name(&f.name, f.pos) => {
                    let id = self.add_fn(f, None);
                    self.funcs.insert(&f.name, id);
                    self.extern_fn(id);
                    self.accepted[k] = true;
                }
                Decl::Const(v) if self.new_module_name(&v.name, v.pos) => {
                    self.consts.insert(&v.name, ConstState::Todo(v));
                    self.accepted[k] = true;
                }
                Decl::Test(_) => self.accepted[k] = true,
                _ => {}
            }
        }
        self.use_names_against_declarations();
        self.check_templates();
    }

    fn bodies(&mut self) {
        self.import_values();
        self.defaults();
        for (k, d) in self.m.decls.iter().enumerate() {
            if !self.accepted[k] {
                continue;
            }
            match d {
                Decl::Const(v) => {
                    let _ = self.global_const(&v.name);
                }
                Decl::Func(f) if f.header.is_none() => self.func(f),
                Decl::Test(t) => self.test(t),
                _ => {}
            }
        }
    }

    /// Reported at the `use`, whichever comes first in the file.
    fn use_names_against_declarations(&mut self) {
        for u in self.uses.clone() {
            if let Some(declared) = self.module_pos(u.bound().0) {
                self.use_name_taken(u, declared);
            }
        }
    }

    /// A new name at module level: not predefined, not declared before.
    fn new_module_name(&mut self, name: &str, pos: Pos) -> bool {
        if self.predefined(name, pos) {
            return false;
        }
        if let Some(prev) = self.module_pos(name) {
            self.already(name, pos, prev);
            return false;
        }
        true
    }

    fn struct_fields(&mut self, s: &'a StructDecl) {
        let mut fields: Vec<FieldInfo<'a>> = Vec::new();
        for f in &s.fields {
            let ty = self.ty(&f.ty, false);
            if let Some(prev) = fields.iter().find(|x| x.name == f.name) {
                let p = prev.pos;
                self.already(&f.name, f.pos, p);
                continue;
            }
            fields.push(FieldInfo {
                name: &f.name,
                ty,
                pos: f.pos,
                default: f.default.as_ref(),
            });
        }
        let id = self.type_ids[s.name.as_str()] as usize;
        self.types[id].kind = Kind::Struct(fields);
    }

    fn enum_variants(&mut self, e: &'a EnumDecl) {
        let mut variants: Vec<VariantInfo<'a>> = Vec::new();
        let mut seen: Vec<(&str, Pos)> = Vec::new();
        for v in &e.variants {
            if let Some((_, p)) = seen.iter().find(|(n, _)| *n == v.name) {
                let p = *p;
                self.already(&v.name, v.pos, p);
                continue;
            }
            seen.push((&v.name, v.pos));
            let fields = v
                .fields
                .iter()
                .map(|f| (self.ty(&f.ty, false), f.name.as_str()))
                .collect();
            variants.push(VariantInfo {
                name: &v.name,
                pos: v.pos,
                fields,
            });
        }
        let id = self.type_ids[e.name.as_str()] as usize;
        self.types[id].kind = Kind::Enum(variants);
    }

    fn add_fn(&mut self, f: &'a Func, recv: Option<u32>) -> usize {
        let params = f
            .params
            .iter()
            .map(|p| ParamInfo {
                ty: self.param_ty(&p.ty),
                is_mut: p.mut_pos.is_some(),
                name: &p.name,
            })
            .collect::<Vec<_>>();
        let ret = self.ty(&f.ret, true);
        self.facts.push(Facts {
            changes: vec![false; params.len()],
            ..Facts::default()
        });
        self.fns.push(FnInfo {
            decl: f,
            params,
            ret,
            recv,
        });
        self.fns.len() - 1
    }

    fn add_method(&mut self, f: &'a Func) -> bool {
        let Some(recv) = &f.recv else { return false };
        self.method_tparams(f);
        let Some(&tid) = self.type_ids.get(recv.name.as_str()) else {
            if let Some(g) = self.gen_types.get(generics::base_of(&recv.name)) {
                // an own generic type has its methods among the templates
                self.not_the_file_of_the_type(Some(self.module_at(g.pos)), f, recv.pos);
                return false;
            }
            if self.no_module_type(&recv.name, recv.pos) {
                return false;
            }
            if let Some(t) = self.typedef_of(&recv.name) {
                // checked as a method of the type, so that its calls add no message
                let own = self.typedef_receiver(f, recv, t);
                return own.is_some_and(|tid| self.method_of(tid, f, recv.pos));
            }
            let msg = format!("`{}` is not a struct or enum of this module", recv.name);
            let hint = "methods are declared for struct and enum types of this module".to_string();
            self.err("R7.method_receiver", recv.pos, msg, Some(hint));
            return false;
        };
        self.method_of(tid, f, recv.pos)
    }

    /// Declares the method `f` of type `tid`; `false` if it is rejected.
    fn method_of(&mut self, tid: u32, f: &'a Func, recv_pos: Pos) -> bool {
        if self.foreign_method(tid, f, recv_pos) {
            return false;
        }
        let t = &self.types[tid as usize];
        let field_pos = match &t.kind {
            Kind::Struct(fs) => fs.iter().find(|x| x.name == f.name).map(|x| x.pos),
            Kind::Enum(_) => None,
        };
        let prev = field_pos.or_else(|| {
            t.methods
                .get(f.name.as_str())
                .map(|&i| self.fns[i].decl.pos)
        });
        if let Some(prev) = prev {
            self.already(&f.name, f.pos, prev);
            return false;
        }
        let id = self.add_fn(f, Some(tid));
        self.types[tid as usize].methods.insert(&f.name, id);
        true
    }

    /// A method of a type of another file, a standard one included.
    fn foreign_method(&mut self, tid: u32, f: &Func, pos: Pos) -> bool {
        let standard = self.is_standard(tid);
        let file = self.foreign(tid);
        if file.is_none() && !standard {
            return false;
        }
        self.not_the_file_of_the_type(file, f, pos);
        true
    }

    /// `f` is a method of a type of `file`, or of a standard type.
    fn not_the_file_of_the_type(&mut self, file: Option<usize>, f: &Func, pos: Pos) {
        let written = f.recv.as_ref().map_or("", |r| r.name.as_str());
        let msg = format!(
            "`{}` cannot be a method here: its type `{}` belongs to another module",
            f.name,
            written.trim_start_matches("_.")
        );
        let hint = match file {
            Some(k) => format!("put {} in {}", f.name, self.whole.files.list[k].path),
            None => "write a function that takes the value as its first parameter".to_string(),
        };
        self.err("R16.foreign_method", pos, msg, Some(hint));
    }

    /// A type that contains itself by value has no size (R5).
    fn containment(&mut self) {
        let n = self.types.len();
        let edges: Vec<Vec<u32>> = self
            .types
            .iter()
            .map(|t| {
                let tys: Vec<Ty> = match &t.kind {
                    Kind::Struct(fs) => fs.iter().map(|f| f.ty).collect(),
                    // a variant keeps its payload in a counted block: no fixed size needed
                    Kind::Enum(_) => Vec::new(),
                };
                let mut ids = Vec::new();
                for t in tys {
                    self.named_in(t, &mut ids);
                }
                ids
            })
            .collect();
        let reaches = |from: u32, to: u32| {
            let mut seen = vec![false; n];
            let mut stack = edges[from as usize].clone();
            while let Some(x) = stack.pop() {
                if x == to {
                    return true;
                }
                if !std::mem::replace(&mut seen[x as usize], true) {
                    stack.extend(&edges[x as usize]);
                }
            }
            false
        };
        // a type of the program comes before the copies of a generic one, whatever their files
        let rank = |t: u32| (self.types[t as usize].pos.offset / self.stride, t);
        let mut found = Vec::new();
        for t in 0..n as u32 {
            // reported once per cycle, at its first type
            let before = |u: &u32| rank(*u) < rank(t);
            let earlier = || {
                (0..n as u32)
                    .filter(before)
                    .any(|u| reaches(t, u) && reaches(u, t))
            };
            if reaches(t, t) && !earlier() {
                found.push((self.types[t as usize].name, self.types[t as usize].pos));
            }
        }
        for (name, pos) in found {
            let hint = "a value has a fixed size; keep linked values in a list".to_string();
            let msg = format!("`{name}` contains itself");
            self.err("R5.contains_itself", pos, msg, Some(hint));
        }
    }

    /// Field defaults: constants and functions without effect (R5).
    fn defaults(&mut self) {
        let list: Vec<(Ty, &'a Expr)> = self.types[self.own_types.clone()]
            .iter()
            .flat_map(|t| match &t.kind {
                Kind::Struct(fs) => fs
                    .iter()
                    .filter_map(|f| f.default.map(|d| (f.ty, d)))
                    .collect(),
                Kind::Enum(_) => Vec::new(),
            })
            .collect();
        for (ty, d) in list {
            self.in_default = true;
            self.statement(false, |c| {
                c.at_place(ty, d, None);
            });
            self.in_default = false;
        }
    }

    fn cycle(&mut self, name: &str, pos: Pos) {
        let msg = format!("`{name}` depends on itself");
        let hint = "give it a value without itself".to_string();
        self.err("R4.depends_on_itself", pos, msg, Some(hint));
    }

    fn module_pos(&self, name: &str) -> Option<Pos> {
        if let Some(&id) = self.funcs.get(name) {
            return Some(self.fns[id].decl.pos);
        }
        if let Some(f) = self.gen_funcs.get(name) {
            return Some(f.pos);
        }
        if let Some(g) = self.gen_types.get(name) {
            return Some(g.pos);
        }
        if let Some(&id) = self.type_ids.get(name) {
            return Some(self.types[id as usize].pos);
        }
        if let Some(t) = self.typedefs.get(name) {
            return Some(t.pos);
        }
        match self.consts.get(name) {
            Some(ConstState::Todo(v)) => Some(v.pos),
            Some(ConstState::Done(_, _, p)) => Some(*p),
            _ => None,
        }
    }

    fn predefined(&mut self, name: &str, pos: Pos) -> bool {
        let predefined = BUILTINS.contains(&name)
            || LATER_TYPES.contains(&name)
            || matches!(name, "int" | "bool" | "str" | "rune" | "map")
            || Num::ALL.iter().any(|n| n.name() == name)
            || self.std_bound(name) == Some(name);
        if predefined {
            let hint = "choose another name".to_string();
            self.err(
                "R4.predefined_name",
                pos,
                format!("`{name}` is a predefined name"),
                Some(hint),
            );
        }
        predefined
    }

    fn already(&mut self, name: &str, pos: Pos, prev: Pos) {
        let msg = format!("`{name}` is already declared at {}", self.at(prev));
        let hint = "names are not redeclared inside their block; choose another name".to_string();
        self.err("R4.already_declared", pos, msg, Some(hint));
    }

    /// A global `const`, checked on first use so the order of declarations does not
    /// matter; `None` while it is being checked (it depends on itself).
    fn global_const(&mut self, name: &str) -> Option<(Ty, Val)> {
        let (key, state) = self.consts.remove_entry(name)?;
        match state {
            ConstState::Done(t, v, p) => {
                self.consts.insert(key, ConstState::Done(t, v, p));
                Some((t, v))
            }
            ConstState::Busy => {
                self.consts.insert(key, ConstState::Busy);
                None
            }
            ConstState::Todo(d) if self.const_depth >= MAX_CONST_DEPTH => {
                // each const checks the ones it uses first: a long chain is deep recursion
                self.consts.insert(key, ConstState::Todo(d));
                if !self.const_too_deep {
                    self.const_too_deep = true;
                    let before = self.diags.len();
                    let msg =
                        format!("`{key}` depends on more than {MAX_CONST_DEPTH} consts in a row");
                    self.err(
                        "R4.const_chain",
                        d.pos,
                        msg,
                        Some("compute it in fewer steps".into()),
                    );
                    self.const_diags.extend(self.diags.drain(before..));
                }
                Some((Ty::Err, Val::Known))
            }
            ConstState::Todo(d) => {
                self.consts.insert(key, ConstState::Busy);
                let scopes = std::mem::take(&mut self.scopes);
                let cur = self.cur.take();
                let before = self.diags.len();
                let ty = self.ty(&d.ty, false);
                self.const_depth += 1;
                let (mut t, mut v) = (Ty::Err, Val::Known);
                self.statement(false, |c| (t, v) = c.at_place(ty, &d.value, None));
                self.const_depth -= 1;
                self.scopes = scopes;
                self.cur = cur;
                if t == Ty::Err {
                    v = Val::Known; // reported; its users need no second message
                } else if v == Val::Runtime {
                    let msg = format!(
                        "the value of the global const `{key}` is known only when the program runs"
                    );
                    let hint = "a global const is computed when the program is compiled; make it a variable in a function";
                    self.err("R4.const_runtime", d.value.pos, msg, Some(hint.into()));
                    v = Val::Known;
                }
                self.const_diags.extend(self.diags.drain(before..));
                let v = self.mask(ty, v);
                self.note_variant(ty, d);
                self.consts.insert(key, ConstState::Done(ty, v, d.pos));
                Some((ty, v))
            }
        }
    }

    /// The header of a function with `mut` added to or removed from one parameter
    /// (`None`: from `self`).
    fn signature(&self, id: usize, toggle: Option<usize>) -> String {
        let f = self.template_of(self.fns[id].decl);
        let params: Vec<String> = f
            .params
            .iter()
            .enumerate()
            .map(|(k, p)| {
                let m = p.mut_pos.is_some() != (Some(k) == toggle);
                format!("{}{} {}", if m { "mut " } else { "" }, p.ty.name, p.name)
            })
            .collect();
        let params: Vec<String> = if f.mut_self.is_some() != toggle.is_none() {
            ["mut self".to_string()].into_iter().chain(params).collect()
        } else {
            params
        };
        let recv = f
            .recv
            .as_ref()
            .map(|r| format!("{}.", r.name))
            .unwrap_or_default();
        let tps = if f.tparams.is_empty() {
            String::new()
        } else {
            let list: Vec<String> = f
                .tparams
                .iter()
                .map(|p| match &p.bound {
                    Some((b, _)) => format!("{b} {}", p.name),
                    None => p.name.clone(),
                })
                .collect();
            format!("[{}]", list.join(", "))
        };
        let header = format!(
            "{} {recv}{}{tps}({})",
            f.ret.name,
            f.name,
            params.join(", ")
        );
        self.spell(&header)
    }

    /// The call is inside the recursion cycle of its callee: the outer call reports.
    fn in_cycle(&self, callee: Option<usize>) -> bool {
        match (&self.derived, self.cur, callee) {
            (Some(d), Some(cur), Some(id)) => d[id].reaches[cur],
            _ => false,
        }
    }

    /// The hint of a void call without effect: if it only changes its own copy, take it as mut.
    fn no_effect_hint(&self) -> String {
        let fix = match (&self.derived, self.last_callee) {
            (Some(d), Some(id)) => {
                let f = &self.fns[id];
                if d[id].changes_self && f.decl.mut_self.is_none() {
                    Some(None)
                } else {
                    (0..f.params.len())
                        .find(|&k| d[id].changes[k] && !f.params[k].is_mut)
                        .map(Some)
                }
                .map(|k| self.signature(id, k))
            }
            _ => None,
        };
        match fix {
            Some(s) => format!("take it as mut: {s}"),
            None => "remove the call, or return a result and use it".to_string(),
        }
    }

    /// Does copying a value of type `t` cost something (counted memory inside)?
    fn counted(&self, t: Ty, depth: u32) -> bool {
        if depth > 6 {
            return false;
        }
        match t {
            Ty::Str | Ty::List(_) | Ty::Map(_) => true,
            Ty::Opt(i) => self.counted(self.opts[i as usize], depth + 1),
            Ty::Res(i) => {
                let (v, e) = self.ress[i as usize];
                self.counted(v, depth + 1) || self.counted(e, depth + 1)
            }
            Ty::Named(i) => match &self.types[i as usize].kind {
                Kind::Struct(fs) => fs.iter().any(|f| self.counted(f.ty, depth + 1)),
                Kind::Enum(vs) => vs
                    .iter()
                    .any(|v| v.fields.iter().any(|(t, _)| self.counted(*t, depth + 1))),
            },
            _ => false,
        }
    }

    fn fn_name(&self, id: usize) -> String {
        let f = self.fns[id].decl;
        let name = generics::base_of(&f.name);
        match &f.recv {
            Some(r) => match self.fns[id].recv {
                Some(t) => format!("{}.{name}", self.said(t)),
                None => format!("{}.{name}", generics::base_of(&r.name)),
            },
            None => name.to_string(),
        }
    }

    /// The hint of H1: a call that assigns the result back is named only if the result has the
    /// parameter's type.
    fn copy_hint(&self, id: usize, k: usize) -> String {
        let info = &self.fns[id];
        let (f, take) = (info.decl, self.signature(id, Some(k)));
        if info.ret != info.params[k].ty {
            return format!("take it as mut: {take}");
        }
        let param = &f.params[k].name;
        let receiver = if f.recv.is_some() { "…." } else { "" };
        let before = if k > 0 { "…, " } else { "" };
        let after = if k + 1 < f.params.len() { ", …" } else { "" };
        let name = generics::base_of(&f.name);
        let call = format!("{receiver}{name}({before}{param}{after})");
        format!("pass the last use (`{param} = {call}`), or take it as mut: {take}")
    }

    fn func(&mut self, f: &'a Func) {
        let Some(id) = self.fns.iter().position(|x| std::ptr::eq(x.decl, f)) else {
            return;
        };
        let ret = self.fns[id].ret;
        self.cur = Some(id);
        self.fn_locals.clear();
        let errors_before = self.diags.len();
        self.scopes.push(Vec::new());
        let params: Vec<(Ty, &str, Pos)> = self.fns[id]
            .params
            .iter()
            .zip(&f.params)
            .map(|(p, d)| (p.ty, p.name, d.pos))
            .collect();
        for (k, (t, name, pos)) in params.into_iter().enumerate() {
            self.declare(name, pos, t, false, Val::Runtime, Some(Slot::Param(k)));
        }
        self.param_defaults(f);
        let outer = std::mem::take(&mut self.returns);
        self.block(&f.body);
        self.write_hints(Site::Return);
        self.returns = outer;
        self.scopes.pop();
        if !self.no_value(ret) && ret != Ty::Err && !terminates(&f.body, &self.complete) {
            let msg = format!("`{}` does not return a value on every path", f.name);
            let hint = format!("end it with return, e.g. return {}", self.zero(ret));
            self.err("R8.missing_return", f.pos, msg, Some(hint));
        }
        if let Some(d) = &self.derived {
            let changes_self = d[id].changes_self;
            let unneeded: Vec<(usize, Pos)> = f
                .params
                .iter()
                .enumerate()
                .filter_map(|(k, p)| p.mut_pos.filter(|_| !d[id].changes[k]).map(|mp| (k, mp)))
                .collect();
            // a hint speaks of the generic text, not of one instance (R27)
            let hinted = if !f.inst.copy { f.params.len() } else { 0 };
            let copies: Vec<usize> = (0..hinted)
                .filter(|&k| {
                    let (p, ty) = (&f.params[k], self.fns[id].params[k].ty);
                    p.mut_pos.is_none() && d[id].changes[k] && self.counted(ty, 0)
                })
                .collect();
            for k in copies {
                let p = &f.params[k];
                let msg = format!(
                    "`{}` is changed here but taken without mut: every call copies it unless the caller passes its last use",
                    p.name
                );
                let hint = self.copy_hint(id, k);
                self.hints
                    .push(Diag::new("H1.param_copy", p.pos, msg).hint(hint));
            }
            for (k, mp) in unneeded {
                let msg = format!("`{}` is never changed; remove mut", f.params[k].name);
                let hint = self.signature(id, Some(k));
                let mut d = Diag::new("R6.mut_unneeded", mp, msg).hint(hint);
                if self.span(mp.offset, mp.offset + 4) == "mut " {
                    d = d.fix(mp.offset, mp.offset + 4, "");
                }
                self.diags.push(d);
            }
            if let Some(mp) = f.mut_self.filter(|_| !changes_self) {
                let hint = self.signature(id, None);
                self.err(
                    "R6.mut_self_unneeded",
                    mp,
                    "`self` is never changed; remove mut",
                    Some(hint),
                );
            }
            // a broken body has its own causes; lost changes there would only add noise
            if self.diags.len() == errors_before {
                self.lost_changes(id, f);
            }
        }
        self.cur = None;
    }

    /// Parameters have no defaults (R25): one `R25.default_param` per declaration at the
    /// first `=`, with the parameter list without its defaults as fix.
    fn param_defaults(&mut self, f: &'a Func) {
        let cut: Vec<(u32, u32)> = (f.params.iter())
            .filter_map(|p| {
                let d = p.default.as_ref()?;
                Some((p.pos.offset + p.name.len() as u32, d.end))
            })
            .collect();
        let (Some(&(from, _)), Some(&(_, to))) = (cut.first(), cut.last()) else {
            return;
        };
        let mut text = String::new();
        let mut at = from;
        for (a, b) in &cut {
            text.push_str(self.span(at, *a));
            at = *b;
        }
        let eq = from + self.span(from, to).find('=').unwrap_or(0) as u32;
        let hint = "remove the defaults; for options take a struct with field defaults";
        let name = (f.params.iter().find(|p| p.default.is_some())).map_or("", |p| p.name.as_str());
        let msg = format!("the parameter `{name}` has a default value, which does not exist");
        let d = Diag::new("R25.default_param", self.pos_at(eq), msg)
            .hint(hint)
            .fix(from, to, text);
        let key = self.off(f.pos.offset) as u32;
        self.default_fixes.push((key, self.diags.len()));
        self.diags.push(d);
    }

    fn lost_in(&self, body: &Block, escape: &[String]) -> Vec<(String, Pos)> {
        let (changes, once) = (&self.call_changes, &self.tried_once);
        live::lost(body, changes, once, escape, &self.answers)
    }

    fn lost_changes(&mut self, id: usize, f: &'a Func) {
        let mut escape: Vec<String> = f
            .params
            .iter()
            .filter(|p| p.mut_pos.is_some())
            .map(|p| p.name.clone())
            .collect();
        if f.mut_self.is_some() {
            escape.push("self".into());
        }
        self.moves.extend(live::moves(
            &f.body,
            &self.call_changes,
            &self.tried_once,
            &escape,
        ));
        for (place, pos) in self.lost_in(&f.body, &escape) {
            let root = place.split('.').next().unwrap_or("").to_string();
            if root != "self" && !self.fn_locals.contains(&root) {
                continue; // a const, a function or an unknown name: reported elsewhere
            }
            let slot = if root == "self" && f.mut_self.is_none() {
                Some(None)
            } else {
                (f.params.iter())
                    .position(|p| p.name == root && p.mut_pos.is_none())
                    .map(Some)
            };
            match slot {
                Some(k) => {
                    let msg = format!("the change to `{place}` is lost: `{root}` is a copy");
                    let hint = format!("take it as mut: {}", self.signature(id, k));
                    self.err("R6.lost_copy", pos, msg, Some(hint));
                }
                None => {
                    let msg = format!("`{place}` is changed but never read afterwards");
                    let hint = self
                        .lost_hints
                        .get(&pos.offset)
                        .cloned()
                        .unwrap_or_else(|| "use the value, or remove the change".to_string());
                    self.err("R6.dead_change", pos, msg, Some(hint));
                }
            }
        }
    }

    // ---- names ----

    /// A name that is reported already: its uses add no second message.
    fn declare_broken(&mut self, name: &str, pos: Pos) {
        if let Some(s) = self.scopes.last_mut() {
            s.push(Local {
                name: name.to_string(),
                ty: Ty::Err,
                is_const: false,
                val: Val::Runtime,
                pos,
                slot: None,
                assumed: false,
            });
        }
    }

    /// Drops what diagnostic `from` and later say about values that only lack a type from their
    /// place: the unknown type of the place was reported.
    fn drop_placeless(&mut self, from: usize) {
        const PLACELESS: [&str; 6] = [
            "R8.empty_list_place",
            "R8.empty_map_place",
            "R12.none_place",
            "R12.err_place",
            "R27.type_arg_missing",
            "R27.struct_needs_type",
        ];
        let later = self.diags.split_off(from);
        let placeless = |d: &Diag| {
            let hint = d.hint.as_deref().unwrap_or("");
            PLACELESS.contains(&d.id) || hint.ends_with(variant::NO_ENUM_HERE)
        };
        self.diags
            .extend(later.into_iter().filter(|d| !placeless(d)));
    }

    /// After `R2.not_declared` the name stands for a variable of the hinted type, so its uses add
    /// no second message.
    fn declare_as_hinted(&mut self, name: &str, pos: Pos, ty: Ty) {
        let ty = if ty == Ty::Void { Ty::Err } else { ty };
        let before = self.diags.len();
        self.declare(name, pos, ty, false, Val::Runtime, None);
        // whether the name is free is said once it has a type
        self.diags.truncate(before);
        if let Some(local) = self.scopes.last_mut().and_then(|s| s.last_mut()) {
            local.assumed = true;
        }
    }

    fn declare(
        &mut self,
        name: &str,
        pos: Pos,
        ty: Ty,
        is_const: bool,
        val: Val,
        slot: Option<Slot>,
    ) {
        if self.predefined(name, pos) {
            // the name exists anyway, so its uses add no second message
            self.declare_broken(name, pos);
            return;
        }
        let prev = self
            .scopes
            .iter()
            .flatten()
            .find(|l| l.name == name && !l.assumed)
            .map(|l| l.pos)
            .or_else(|| self.module_pos(name));
        let used = self.uses.iter().find(|u| u.bound().0 == name);
        if let (None, Some(u)) = (prev, used) {
            // a module name is no value, so a use of the broken name would add a second message
            self.already(name, pos, u.bound().1);
            self.declare_broken(name, pos);
            return;
        }
        if let Some(prev) = prev {
            self.already(name, pos, prev);
            if self.names_type(name) {
                // a use can mean the local or the type
                self.declare_broken(name, pos);
                return;
            }
        }
        let local = Local {
            name: name.to_string(),
            ty,
            is_const,
            val: if is_const { val } else { Val::Runtime },
            pos,
            slot,
            assumed: false,
        };
        if self.cur.is_some() || self.in_test {
            self.fn_locals.insert(name.to_string());
        }
        if let Some(fr) = self.frames.last_mut() {
            fr.declared.push(name.to_string());
        }
        if let Some(s) = self.scopes.last_mut() {
            s.push(local);
        }
    }

    /// The innermost variable of this name; after a second declaration in one block, that one.
    fn local(&self, name: &str) -> Option<&Local> {
        let mut inner_first = self.scopes.iter().rev().flat_map(|s| s.iter().rev());
        inner_first.find(|l| l.name == name)
    }

    fn names_type(&self, name: &str) -> bool {
        self.typedefs.contains_key(name)
            || self.type_ids.contains_key(name)
            || self.gen_types.contains_key(name)
    }

    /// The variable that a call of `name` means: a variable that holds no function and has the
    /// name of one was reported, and the call means the function.
    fn called_local(&self, name: &str) -> Option<&Local> {
        let is_fn = self.funcs.contains_key(name) || self.gen_funcs.contains_key(name);
        self.local(name)
            .filter(|l| !is_fn || matches!(l.ty, Ty::Func(_)))
    }

    /// All names visible here, for "did you mean".
    fn visible(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self
            .scopes
            .iter()
            .flatten()
            .map(|l| l.name.as_str())
            .collect();
        let own = |n: &&str| !n.contains('.');
        v.extend(self.funcs.keys().copied().filter(own));
        v.extend(self.consts.keys().copied().filter(own));
        v.push("print");
        v
    }

    fn unknown_name(&mut self, name: &str, pos: Pos) {
        if let Some((module, member)) = name.split_once('.') {
            self.module_member(module, member, pos, false);
            return;
        }
        if self.unknown.iter().any(|n| n == name) {
            return;
        }
        if self.user_module(name).is_some() && self.local(name).is_none() {
            self.unknown.push(name.to_string());
            let msg = format!("`{name}` is a module, not a value");
            let hint = format!("write {name}.name(…)");
            self.err("R8.module_as_value", pos, msg, Some(hint));
            return;
        }
        self.unknown.push(name.to_string());
        if let Some(t) = self.typedef_of(name) {
            self.report_typedef(name, pos, t, None, None);
            return;
        }
        let hint = if self.declaring.as_deref() == Some(name) && !self.frames.is_empty() {
            Some("a function literal cannot call itself; use a named function".to_string())
        } else {
            let near = closest(name, self.visible().into_iter());
            self.full_name_hint(name)
                .or_else(|| self.module_hint(name))
                .or_else(|| near.map(|c| format!("did you mean {c}?")))
        };
        self.err(
            "R4.unknown_name",
            pos,
            format!("unknown name `{name}`"),
            hint,
        );
    }

    /// `min(a, b)` where `min` is a method of the type of `a`: say `a.min(b)` (R4).
    fn method_hint(&mut self, e: &'a Expr, name: &str, args: &'a [Expr]) -> bool {
        let Some(a) = args.first() else { return false };
        if matches!(a.kind, ExprKind::Named(..) | ExprKind::Mut(_))
            || self.unknown.iter().any(|n| n == name)
        {
            return false;
        }
        let bt = self.rvalue(a).0;
        let is_method = match bt {
            Ty::Named(t) if self.types[t as usize].opaque.is_none() && !self.is_standard(t) => {
                self.types[t as usize].methods.contains_key(name)
            }
            _ => self.method_names(bt).contains(&name),
        };
        if !is_method {
            return false;
        }
        self.unknown.push(name.to_string());
        let recv = self.text(a);
        let plain = matches!(
            a.kind,
            ExprKind::Ident(_)
                | ExprKind::SelfRef
                | ExprKind::Call(..)
                | ExprKind::Index(..)
                | ExprKind::Field(..)
                | ExprKind::Paren(_)
                | ExprKind::ListLit(_)
        );
        let recv = if plain {
            recv.to_string()
        } else {
            format!("({recv})")
        };
        let rest = args
            .get(1)
            .zip(args.last())
            .map_or("", |(f, l)| self.span(f.pos.offset, l.end));
        let call = format!("{recv}.{name}({rest})");
        let d = Diag::new("R4.unknown_name", e.pos, format!("unknown name `{name}`"))
            .hint(format!("`{name}` is a method: {call}"))
            .fix(e.pos.offset, e.end, &call);
        self.diags.push(d);
        true
    }

    fn lookup(&mut self, name: &str, pos: Pos) -> (Ty, Val) {
        if let Some(l) = self.local(name) {
            let (ty, val) = (l.ty, l.val);
            self.capture(name, ty);
            return (ty, val);
        }
        if self.consts.contains_key(name) {
            return self.global_const(name).unwrap_or_else(|| {
                self.cycle(name, pos);
                (Ty::Err, Val::Runtime)
            });
        }
        if let Some(t) = self.named_fn_value(name) {
            return (t, Val::Runtime);
        }
        if let Some(r) = self.generic_name_value(name, pos) {
            return r;
        }
        if BUILTINS.contains(&name) {
            let msg = format!("`{name}` is a function; call it: {name}(…)");
            self.err("R8.fn_as_value", pos, msg, None);
            return (Ty::Err, Val::Runtime);
        }
        if self.type_ids.contains_key(name) {
            self.err(
                "R8.type_as_value",
                pos,
                format!("`{name}` is a type, not a value"),
                None,
            );
            return (Ty::Err, Val::Runtime);
        }
        let own = self.user_module(name).is_some();
        if self.std_bound(name).is_some() || own || p2c::STD_MODULES.contains(&name) {
            if self.std_bound(name).is_some() || own {
                let msg = format!("`{name}` is a module, not a value");
                self.err(
                    "R8.module_as_value",
                    pos,
                    msg,
                    Some(format!("write {name}.name(…)")),
                );
            } else {
                self.not_imported(name, pos);
            }
            return (Ty::Err, Val::Runtime);
        }
        if self.lacks_use(name) {
            self.not_imported(name, pos);
        } else {
            self.unknown_name(name, pos);
        }
        (Ty::Err, Val::Runtime)
    }

    /// The root of a place (`p` in `p.a.b`): a local or `self`.
    fn root_slot(&self, place: &Expr) -> Option<Slot> {
        match &place.kind {
            ExprKind::Ident(n) => self.local(n).and_then(|l| l.slot),
            ExprKind::SelfRef => Some(Slot::SelfSlot),
            ExprKind::Field(b, _) | ExprKind::Index(b, _, _) => self.root_slot(b),
            _ => None,
        }
    }

    /// Name of the root of a place and whether it is a `const`.
    fn root_of(&self, place: &Expr) -> Option<(String, bool)> {
        match &place.kind {
            ExprKind::Ident(n) => match self.local(n) {
                Some(l) => Some((n.clone(), l.is_const)),
                None => Some((n.clone(), self.consts.contains_key(n.as_str()))),
            },
            ExprKind::SelfRef => Some(("self".into(), false)),
            ExprKind::Field(b, _) | ExprKind::Index(b, _, _) => self.root_of(b),
            _ => None,
        }
    }

    fn changed(&mut self, place: &Expr) {
        if let Some((root, false)) = self.root_of(place) {
            self.lit_changed(&root, place.pos);
        }
        let (Some(id), Some(slot)) = (self.cur, self.root_slot(place)) else {
            return;
        };
        match slot {
            Slot::Param(k) => self.facts[id].changes[k] = true,
            Slot::SelfSlot => self.facts[id].changes_self = true,
        }
    }

    // ---- statements ----

    fn block(&mut self, b: &'a Block) {
        self.scopes.push(Vec::new());
        for s in &b.stmts {
            self.stmt(s);
        }
        self.scopes.pop();
    }

    fn stmt(&mut self, s: &'a Stmt) {
        let gives = matches!(s, Stmt::Return(..) | Stmt::Gives(_));
        self.statement(gives, |c| c.stmt_kind(s));
    }

    /// Checks one statement, or an expression that stands alone (a const, a field default), and
    /// notes the span of its expressions at its old forms; the body of a block is not part of it.
    fn statement(&mut self, gives: bool, check: impl FnOnce(&mut Self)) {
        let outer = self.extent.take();
        check(self);
        let inner = std::mem::replace(&mut self.extent, outer);
        if let Some((from, to)) = inner {
            self.statements.push(((from, to), gives));
            // a form in a body statement has its span already
            for f in self.old_forms.range_mut(from..to).map(|(_, f)| f) {
                f.statement = f.statement.or(inner);
            }
        }
    }

    fn extend(&mut self, from: u32, to: u32) {
        let (a, b) = self.extent.unwrap_or((from, to));
        self.extent = Some((a.min(from), b.max(to)));
    }

    fn stmt_kind(&mut self, s: &'a Stmt) {
        match s {
            Stmt::Var(v) => {
                let before = self.diags.len();
                let ty = self.ty(&v.ty, false);
                let typed = self.reported();
                self.declaring = Some(v.name.clone());
                let outer = std::mem::take(&mut self.declared);
                let site = Site::Decl(&v.name);
                let (_, val) = self.at_site(ty, &v.value, site);
                self.write_hints(site);
                self.declared = outer;
                self.declaring = None;
                if typed.diags > before {
                    // the type was reported: no second message for the value
                    self.unreport(&typed);
                }
                let val = self.mask(ty, val);
                self.declare(&v.name, v.pos, ty, v.is_const, val, None);
                self.variables.insert(v.pos.offset);
            }
            Stmt::Assign {
                place,
                op,
                value,
                pos,
            } => self.assign(place, op, value, *pos),
            Stmt::If {
                branches,
                otherwise,
                ..
            } => {
                for (k, (c, b)) in branches.iter().enumerate() {
                    let what = if k == 0 { "if" } else { "else if" };
                    // each head of the chain stands alone: a body before it is not part of it
                    self.statement(false, |checker| {
                        checker.cond(c, what);
                    });
                    self.block(b);
                }
                if let Some(b) = otherwise {
                    self.block(b);
                }
            }
            Stmt::While { cond, body, .. } => {
                self.cond(cond, "while");
                self.ctx.push(Ctx::Loop);
                self.block(body);
                self.ctx.pop();
            }
            Stmt::For {
                vars, iter, body, ..
            } => {
                // a wrong type of the elements is an error at the variable
                for v in vars {
                    self.extend(v.pos.offset, v.pos.offset);
                }
                self.for_stmt(vars, iter, body)
            }
            Stmt::Switch {
                subject,
                cases,
                default,
                pos,
            } => self.switch(subject, cases, default.as_ref(), *pos, &mut |c, b| {
                c.block(b);
            }),
            Stmt::Break(p) => match self.ctx.last() {
                Some(Ctx::Switch) => {
                    let hint =
                        "to leave the loop, write `if …: break` before the switch, or return"
                            .to_string();
                    let hint = match self.ctx.contains(&Ctx::Loop) {
                        true => hint,
                        false => "remove it".to_string(),
                    };
                    let msg = "this `break` is directly inside a switch, where every case ends without one";
                    self.err("R11.break_in_switch", *p, msg, Some(hint));
                }
                Some(Ctx::Loop) => {}
                None => self.err("R11.break_outside_loop", *p, "`break` outside a loop", None),
            },
            Stmt::Continue(p) => {
                if !self.ctx.contains(&Ctx::Loop) {
                    self.err(
                        "R11.continue_outside_loop",
                        *p,
                        "`continue` outside a loop",
                        None,
                    );
                }
            }
            Stmt::Return(value, p) => self.ret(value.as_ref(), *p),
            Stmt::Call(e) => self.call_stmt(e, false),
            Stmt::Gives(e) => self.gives(e),
            Stmt::Discard(e, _) => {
                let (t, _) = self.rvalue(e);
                if t == Ty::Void {
                    let msg = format!("`{}` has no result to discard", self.text(e));
                    self.err(
                        "R8.discard_void",
                        e.pos,
                        msg,
                        Some("call it without `_ =`".into()),
                    );
                }
            }
            Stmt::Defer(call, _) => self.defer(call),
        }
    }

    /// A call as a statement (R13), or the call of a `defer`.
    fn call_stmt(&mut self, e: &'a Expr, deferred: bool) {
        let e = self.call_of(e);
        if self.is_literal(e) {
            return self.literal_statement(e);
        }
        let before = self.diags.len();
        self.last_callee = None;
        self.last_effect = None;
        let (t, _) = self.expr(e);
        self.unused_call(e, t, before, deferred);
    }

    /// Reports the call `e` of type `t`, just checked, if its result is lost or it does nothing
    /// (R13); `before` is the number of messages in front of the check.
    fn unused_call(&mut self, e: &'a Expr, t: Ty, before: usize, deferred: bool) {
        let effect = match (&self.derived, self.last_callee) {
            (Some(d), Some(id)) => d[id].effect,
            _ => self.last_effect.unwrap_or(true),
        };
        let effect = effect || self.lit_effect_in(e);
        // in a copy (R27) the declaration decided: there it may be the plain `T`
        let must_use = matches!(t, Ty::Opt(_) | Ty::Res(_)) && !self.in_copy(e);
        if must_use {
            let text = flat(self.text(e));
            let msg = format!("result of `{text}` is never used");
            let hint = match deferred {
                true => format!("discard it explicitly with `defer _ = {text}`"),
                false => format!(
                    "use it with try, ?? or switch, or discard it explicitly with `_ = {text}`"
                ),
            };
            self.err("R13.unused_result", e.pos, msg, Some(hint));
        } else if t == Ty::Void
            && !effect
            && self.diags.len() == before
            && !matches!(e.kind, ExprKind::Try(..))
            && !self.in_cycle(self.last_callee)
        {
            let text = flat(self.text(e));
            let msg = format!("call of `{text}` has no effect");
            let hint = match deferred {
                true => "remove the line".to_string(),
                false => self.no_effect_hint(),
            };
            self.err("R13.no_effect", e.pos, msg, Some(hint));
        } else if t != Ty::Void && t != Ty::Err && !effect {
            let text = flat(self.text(e));
            let msg = format!("result of `{text}` is never used");
            let hint = match deferred {
                true => format!("discard it explicitly with `defer _ = {text}`"),
                false => format!("use it, or discard it explicitly with `_ = {text}`"),
            };
            self.err("R13.unused_result", e.pos, msg, Some(hint));
        }
    }

    /// `defer X` (R23): X follows the rules of the statement without `defer`, and it does
    /// not leave the function.
    fn defer(&mut self, call: &'a Stmt) {
        let Some(e) = call.called() else {
            unreachable!("the parser lets only a call be deferred")
        };
        let before = self.diags.len();
        let tried = match &e.kind {
            ExprKind::Try(x, _) => Some(&**x),
            _ => None,
        };
        let mut t = Ty::Err;
        match (tried, call) {
            (Some(x), _) => t = self.rvalue(x).0,
            (None, Stmt::Call(_)) => self.call_stmt(e, true),
            _ => self.stmt_kind(call),
        }
        let x = tried.unwrap_or(e);
        self.deferred_change_hints(x);
        if tried.is_none() || self.diags.len() > before {
            return;
        }
        let text = flat(self.text(x));
        let msg = format!(
            "defer cannot use `try`: `{text}` runs when the block ends and cannot leave the function there"
        );
        let discard = if t == Ty::Void { "" } else { "_ = " };
        self.err(
            "R23.try",
            e.pos,
            msg,
            Some(format!("defer {discard}{text}")),
        );
    }

    /// What to do when nothing reads what the deferred call `e` changes (R6).
    fn deferred_change_hints(&mut self, e: &'a Expr) {
        let changes = self.call_changes.get(&(e.pos.offset, e.end));
        let text = flat(self.text(e));
        for (name, pos) in changes.into_iter().flatten() {
            let hint = format!(
                "`{text}` runs when the block ends, and nothing reads `{name}` after that: call it without defer before `{name}` is read, or read `{name}` after the block"
            );
            self.lost_hints.insert(pos.offset, hint);
        }
    }

    fn assign(&mut self, place: &'a Expr, op: &str, value: &'a Expr, pos: Pos) {
        if let ExprKind::Ident(name) = &place.kind {
            if self.local(name).is_none() {
                if self.consts.contains_key(name.as_str()) {
                    let decl = self.module_pos(name).unwrap_or(pos);
                    let msg = format!("cannot assign to const `{name}`");
                    let hint = format!("it is declared const at {}", self.at(decl));
                    self.err("R4.assign_const", place.pos, msg, Some(hint));
                } else if self.funcs.contains_key(name.as_str())
                    || name.contains('.') && self.gen_funcs.contains_key(name.as_str())
                {
                    let msg = format!("cannot assign to function `{name}`");
                    self.err("R8.assign_fn", place.pos, msg, None);
                } else if self.user_module(name).is_some() || self.std_bound(name).is_some() {
                    // a module is not assignable: said as where it is read
                    self.rvalue(value);
                    self.rvalue(place);
                } else if name.contains('.') {
                    self.rvalue(value);
                    self.unknown_name(name, place.pos);
                } else {
                    let (t, _) = self.rvalue(value);
                    let ty = if t == Ty::Err {
                        "T".into()
                    } else {
                        self.code_ty(t)
                    };
                    let hint =
                        format!("declare it with a type: {ty} {name} = {}", self.text(value));
                    self.err(
                        "R2.not_declared",
                        place.pos,
                        format!("`{name}` is not declared"),
                        Some(hint),
                    );
                    self.declare_as_hinted(name, place.pos, t);
                }
                return;
            }
        }
        if let Some((root, true)) = self.root_of(place) {
            let decl = self
                .local(&root)
                .map(|l| l.pos)
                .or_else(|| self.module_pos(&root))
                .unwrap_or(pos);
            let msg = format!("cannot assign to const `{root}`");
            let hint = format!("it is declared const at {}", self.at(decl));
            self.err("R4.assign_const", place.pos, msg, Some(hint));
            return;
        }
        // `m[k] = v` sets an entry of a map; the entry itself is no place (R30)
        let mut want = Ty::Err;
        let mut known_want = false;
        if let ExprKind::Index(b, idx, _) = &place.kind {
            let (bt, _) = self.rvalue(b);
            if let Ty::Map(i) = bt {
                self.uses_2c = true;
                let (kt, vt) = self.maps[i as usize];
                self.at_place(kt, idx, None);
                self.exprs.insert((place.pos.offset, place.end), vt);
                self.changed(place);
                if op == "=" {
                    self.at_place(vt, value, None);
                } else {
                    let (rt, _) = self.rvalue(value);
                    let ot = self.opt(vt);
                    if rt != Ty::Err && vt != Ty::Err {
                        let binop = &op[..op.len() - 1];
                        let msg =
                            format!("cannot apply `{op}` to {} and {}", self.tn(ot), self.tn(rt));
                        let hint = if op == "+=" && vt.is_number() {
                            let (m, k, x) = (self.text(b), self.text(idx), self.text(value));
                            format!("{m}.add({k}, {x})")
                        } else {
                            format!(
                                "{p} = ({p} ?? {}) {binop} {}",
                                self.zero(vt),
                                self.text(value),
                                p = self.text(place)
                            )
                        };
                        self.err("R8.binary_types", pos, msg, Some(hint));
                    }
                }
                return;
            }
            (want, _) = self.index_of(place, (b, bt), idx, true);
            self.exprs.insert((place.pos.offset, place.end), want);
            known_want = true;
        }
        if !known_want {
            self.assigning = true;
            (want, _) = self.expr(place);
            self.assigning = false;
        }
        if want != Ty::Err && self.map_entry(place) {
            self.map_place_error(place);
            self.rvalue(value);
            return;
        }
        self.changed(place);
        if op == "=" {
            let before = self.diags.len();
            self.at_place(want, value, None);
            if want == Ty::Err && self.reported_root(place) {
                self.drop_placeless(before);
            }
            self.assigned_unit(place, value);
            return;
        }
        let (rt, rv) = self.expr(value);
        let binop = &op[..op.len() - 1];
        self.arith(binop, op, (place, want, Val::Runtime), (value, rt, rv), pos);
    }

    fn ret(&mut self, value: Option<&'a Expr>, p: Pos) {
        if let Some(fr) = self.frames.last() {
            let want = fr.ret;
            return self.lit_ret(want, value, p);
        }
        if self.in_test {
            if let Some(e) = value {
                self.rvalue(e);
                let msg = "a test returns nothing; remove the value";
                self.err("R8.test_return_value", e.pos, msg, None);
            }
            return;
        }
        let Some(id) = self.cur else { return };
        let (want, name) = (self.fns[id].ret, self.fns[id].decl.name.clone());
        match value {
            None if !self.no_value(want) && want != Ty::Err => {
                let msg = format!("`{name}` returns {}; give `return` a value", self.tn(want));
                let hint = format!("return {}", self.zero(want));
                self.err("R8.return_needs_value", p, msg, Some(hint));
            }
            Some(e) if want == Ty::Void && !self.no_result(e) => {
                self.rvalue(e);
                let msg = format!("`{name}` returns nothing; remove the value");
                self.err("R8.return_void_value", e.pos, msg, None);
            }
            Some(e) if want != Ty::Void => {
                self.at_site(want, e, Site::Return);
            }
            _ => {}
        }
    }

    // ---- switch (R10) ----

    fn switch<B>(
        &mut self,
        subject: &'a Expr,
        cases: &'a [Case<B>],
        default: Option<&'a (B, Pos)>,
        pos: Pos,
        body: &mut dyn FnMut(&mut Self, &'a B),
    ) {
        let (t, _) = self.rvalue(subject);
        let over: Option<Ty> = match t {
            t if t.is_int() => Some(t),
            Ty::Rune | Ty::Str | Ty::Err | Ty::Opt(_) | Ty::Res(_) => Some(t),
            Ty::Named(id) if !self.is_struct(t) => Some(Ty::Named(id)),
            _ => {
                let hint = (t == Ty::Bool).then(|| "use if".to_string());
                let msg = format!("cannot switch over {}", self.tn(t));
                self.err("R10.switch_type", subject.pos, msg, hint);
                None
            }
        };
        let mut seen: Vec<(String, Pos)> = Vec::new();
        // the first `ok` over `?T` (or `some` over `T!E`) is the one message for them all
        let mut mixed_up = false;
        let mut broken = false;
        for case in cases {
            self.scopes.push(Vec::new());
            for pat in &case.pats {
                let Some(over) = over else { continue };
                let other_form = of_the_other_form(pat, over);
                let over = if other_form && mixed_up {
                    Ty::Err
                } else {
                    over
                };
                mixed_up |= other_form;
                let found = self.pattern(pat, over, case.pats.len());
                if found.is_none() {
                    // the case it was meant to be is not missing
                    broken |= matches!(over, Ty::Opt(_) | Ty::Res(_));
                    self.bind_nothing(pat, over);
                }
                if let Some((key, p)) = found {
                    match self.already_handled(&key, over, &seen) {
                        Some(msg) => self.err("R10.case_duplicate", p, msg, None),
                        None => seen.push((key, p)),
                    }
                }
            }
            self.ctx.push(Ctx::Switch);
            body(self, &case.body);
            self.ctx.pop();
            self.scopes.pop();
        }
        if let Some((b, _)) = default {
            self.ctx.push(Ctx::Switch);
            body(self, b);
            self.ctx.pop();
        }
        match over {
            Some(Ty::Named(_) | Ty::Opt(_) | Ty::Res(_)) => {
                let missing = self.missing_cases(over.unwrap_or(Ty::Err), &seen);
                match (missing.first(), default) {
                    (Some(first), None) if !mixed_up && !broken => {
                        let list: Vec<&str> = missing.iter().map(|s| s.as_str()).collect();
                        let msg = format!("switch does not handle {}", list.join(", "));
                        let case = match (over, first.rsplit_once('.')) {
                            (Some(Ty::Named(id)), Some((_, v))) => {
                                format!("{}.{v}", self.pasted(id))
                            }
                            _ => first.to_string(),
                        };
                        let hint = format!("add case {case}: …, or default:");
                        self.err("R10.switch_missing", pos, msg, Some(hint));
                    }
                    (None, Some((_, dpos))) => {
                        let msg = "default is never reached: every variant is handled";
                        self.err(
                            "R10.default_unreachable",
                            *dpos,
                            msg,
                            Some("remove default".into()),
                        );
                    }
                    _ => {}
                }
                self.complete.insert(pos.offset);
            }
            Some(o) if (o.is_int() || matches!(o, Ty::Rune | Ty::Str)) && default.is_none() => {
                let msg = format!("switch over {} needs default", self.tn(t));
                self.err("R10.default_needed", pos, msg, Some("default:".into()));
                self.complete.insert(pos.offset);
            }
            _ => {
                self.complete.insert(pos.offset);
            }
        }
    }

    /// A pattern that fails and has to do with another module: the names it binds still exist, so
    /// their uses add no second message.
    fn bind_nothing(&mut self, pat: &'a Pattern, over: Ty) {
        let foreign = matches!(over, Ty::Named(id) if self.foreign(id).is_some());
        match pat {
            Pattern::Variant { ty, .. } if foreign || ty.is_empty() || ty.contains('.') => {}
            Pattern::Inside { inner, .. } => {
                if let Pattern::Name(name, at) = &**inner {
                    self.declare_mistaken(name, *at);
                }
            }
            Pattern::Name(name, at) => return self.declare_mistaken(name, *at),
            _ => return,
        }
        for bind in pat.binds() {
            self.declare(&bind.name, bind.pos, Ty::Err, false, Val::Runtime, None);
        }
    }

    /// Checks one case value against the type switched over; returns its key for
    /// duplicates and completeness.
    fn pattern(&mut self, pat: &'a Pattern, over: Ty, values: usize) -> Option<(String, Pos)> {
        let wrong = |c: &mut Self, text: String, t: Ty, p: Pos| {
            let msg = format!(
                "case {text} is {}, the switch is over {}",
                c.tn(t),
                c.tn(over)
            );
            c.err("R8.case_type", p, msg, None);
            None
        };
        match pat {
            Pattern::Int(v, p) => match over {
                t if t.is_int() => {
                    let (lo, hi) = t.range().unwrap_or((0, 0));
                    if *v < lo || *v > hi {
                        let msg = format!("case {v} does not fit in {}", self.tn(t));
                        self.err("R8.case_range", *p, msg, None);
                        return None;
                    }
                    Some((v.to_string(), *p))
                }
                Ty::Err => None,
                _ => wrong(self, v.to_string(), Ty::Int, *p),
            },
            Pattern::Rune(c, p) => match over {
                Ty::Rune => Some((format!("{:?}", char::from_u32(*c).unwrap_or('?')), *p)),
                Ty::Err => None,
                _ => wrong(
                    self,
                    format!("{:?}", char::from_u32(*c).unwrap_or('?')),
                    Ty::Rune,
                    *p,
                ),
            },
            Pattern::Str(s, p) => match over {
                Ty::Str => Some((format!("{s:?}"), *p)),
                Ty::Err => None,
                _ => wrong(self, format!("{s:?}"), Ty::Str, *p),
            },
            Pattern::Name(n, p) => {
                if let Ty::Named(id) = over {
                    let is_variant = matches!(&self.types[id as usize].kind,
                        Kind::Enum(vs) if vs.iter().any(|v| v.name == n));
                    if could_be_variant(n)
                        && self.local(n).is_none()
                        && !self.consts.contains_key(n.as_str())
                        || is_variant && could_be_variant(n)
                    {
                        return self.name_pattern(id, n, *p);
                    }
                    if is_variant {
                        let hint = format!("case {}.{n}:", self.pasted(id));
                        let msg = format!(
                            "`{n}` is a variant of `{}`, but its type is missing in front of it",
                            self.said(id)
                        );
                        self.err("R10.variant_qualified", *p, msg, Some(hint));
                        return None;
                    }
                }
                if could_be_variant(n) && self.other_meaning(n).is_none() {
                    self.no_enum_for(n, *p, over, None);
                    return None;
                }
                let (t, v) = self.lookup(n, *p);
                if t == Ty::Err || over == Ty::Err {
                    return None;
                }
                if t != over {
                    return wrong(self, n.clone(), t, *p);
                }
                if !self.compares_in_case(n, t, *p) {
                    return self.variant_of_const(n, t).map(|key| (key, *p));
                }
                let key = match v {
                    Val::Int(x) => x.to_string(),
                    _ => n.clone(),
                };
                Some((key, *p))
            }
            Pattern::Variant {
                ty,
                name,
                binds,
                pos,
            } => {
                if self.unimported(ty, *pos) {
                    return None;
                }
                let short = ty.is_empty();
                let of_place = if short {
                    Some(self.enum_of_pattern(name, *pos, over)?)
                } else {
                    None
                };
                let found = (of_place.or_else(|| self.enum_id(ty)))
                    .or_else(|| self.generic_enum_of(ty, over))
                    .or_else(|| self.typedef_pattern(ty, name, binds, *pos, over));
                let Some(eid) = found else {
                    if self.typedef_of(ty).is_some() {
                        return None;
                    }
                    if self.no_module_type(ty, *pos) {
                        return None;
                    }
                    // `geo.LIMIT` reads as a variant while nothing says that `geo` is a module
                    if self.lacks_use(ty) {
                        self.not_imported(ty, *pos);
                        return None;
                    }
                    let foreign = matches!(over, Ty::Named(id) if self.foreign(id).is_some());
                    if self.gen_types.contains_key(ty.as_str()) && (foreign || ty.contains('.')) {
                        if over == Ty::Err {
                            return None;
                        }
                        let (home, declared) = self.declaration(self.cur_mod, ty);
                        let said = self.generic_text(home, &declared);
                        let over = self.tn(over);
                        let msg =
                            format!("case {said}.{name} is {said}, the switch is over {over}");
                        self.err("R8.case_type", *pos, msg, None);
                        return None;
                    }
                    let written = ty.strip_prefix("_.").unwrap_or(ty);
                    let msg = format!("`{written}` is not an enum of this module");
                    self.err("R4.not_enum", *pos, msg, None);
                    return None;
                };
                let vfields: Vec<(Ty, &'a str)> = match &self.types[eid as usize].kind {
                    Kind::Enum(vs) => match vs.iter().find(|v| v.name == name) {
                        Some(v) => v.fields.clone(),
                        None => {
                            let names: Vec<&str> = vs.iter().map(|v| v.name).collect();
                            let hint = closest(name, names.into_iter())
                                .map(|c| format!("did you mean {}.{c}?", self.pasted(eid)));
                            self.err(
                                "R4.no_variant",
                                *pos,
                                format!("`{}` has no variant `{name}`", self.said(eid)),
                                hint,
                            );
                            return None;
                        }
                    },
                    Kind::Struct(_) => return None,
                };
                let key = format!("{}.{name}", self.said(eid));
                let code = match short {
                    true => name.clone(),
                    false => format!("{}.{name}", self.pasted(eid)),
                };
                if over != Ty::Err && over != Ty::Named(eid) {
                    return wrong(self, key, Ty::Named(eid), *pos);
                }
                if !short {
                    self.note_full_pattern(eid, over, name, *pos);
                }
                if let Some(bs) = binds {
                    if values > 1 {
                        self.several_values(&key, *pos);
                        return Some((key, *pos));
                    }
                    if bs.iter().all(|b| b.is_none()) {
                        let unused = vec!["_"; bs.len()].join(", ");
                        let msg = format!(
                            "this pattern names none of the values of `{key}`, so it needs no `({unused})`"
                        );
                        self.err(
                            "R10.nothing_bound",
                            *pos,
                            msg,
                            Some(format!("case {code}:")),
                        );
                        return Some((key, *pos));
                    }
                    if bs.len() != vfields.len() {
                        let list: Vec<String> = vfields
                            .iter()
                            .map(|(t, n)| format!("{} {n}", self.tn(*t)))
                            .collect();
                        let msg = format!("`{key}` has the values {}", list.join(", "));
                        self.err("R8.variant_values", *pos, msg, None);
                        // the names still exist, so their uses add no second message
                        for p in bs.iter().flatten() {
                            self.declare(&p.name, p.pos, Ty::Err, false, Val::Runtime, None);
                        }
                        return Some((key, *pos));
                    }
                    for (b, (t, _)) in bs.iter().zip(&vfields) {
                        if let Some(p) = b {
                            self.declare(&p.name, p.pos, *t, false, Val::Runtime, None);
                        }
                    }
                    self.pattern_types(&code, bs);
                }
                Some((key, *pos))
            }
            Pattern::Result { kind, bind, pos } => {
                self.result_pattern(kind, bind, *pos, over, values)
            }
            Pattern::Inside { kind, inner, pos } => {
                self.inside_pattern(kind, inner, *pos, over, values)
            }
        }
    }

    /// A pattern whose bindings carry types, the removed form, is `R10.pattern_type` at its
    /// first type; the fix removes every type (R10).
    fn pattern_types(&mut self, key: &str, binds: &[Option<Bind>]) {
        let typed: Vec<(Pos, u32)> = (binds.iter().flatten())
            .filter_map(|b| b.ty.as_ref().map(|t| (t.pos, b.pos.offset)))
            .collect();
        let (Some(&(first, _)), Some(&(_, to))) = (typed.first(), typed.last()) else {
            return;
        };
        let mut text = String::new();
        let mut at = first.offset;
        for (ty, name) in &typed {
            text.push_str(self.span(at, ty.offset));
            at = *name;
        }
        let names: Vec<&str> = (binds.iter())
            .map(|b| b.as_ref().map_or("_", |b| b.name.as_str()))
            .collect();
        let name = (binds.iter().flatten())
            .find(|b| b.ty.is_some())
            .map_or("", |b| b.name.as_str());
        let msg = format!("this pattern gives `{name}` a type, but `{key}` already tells it");
        let d = Diag::new("R10.pattern_type", first, msg)
            .hint(format!("case {key}({}):", names.join(", ")))
            .fix(first.offset, to, text);
        self.diags.push(d);
    }

    fn several_values(&mut self, key: &str, pos: Pos) {
        let msg = format!("this case has several values, so it cannot name what `{key}` holds");
        let hint = format!("write a case of its own for {key}");
        self.err("R10.case_multi_bind", pos, msg, Some(hint));
    }

    /// The cases a switch over `?T`, `T!E` or `void!E` has.
    fn cases_of(&self, over: Ty) -> Option<String> {
        let (value, error) = match over {
            Ty::Opt(_) => (Some(self.unused_name("n")), None),
            Ty::Res(i) => {
                let held = self.ress[i as usize].0 != Ty::Void;
                let value = held.then(|| self.unused_name("n"));
                (value, Some(self.unused_name("e")))
            }
            _ => return None,
        };
        let value_form = if error.is_some() { "ok" } else { "some" };
        let value = match value {
            Some(name) => format!("{value_form}({name})"),
            None => value_form.to_string(),
        };
        let other = error.map_or("none".to_string(), |e| format!("err({e})"));
        let name = self.tn(over);
        let vowel = name.starts_with(['a', 'e', 'i', 'o', 'A', 'E', 'I', 'O', 'f']);
        let article = if vowel { "an" } else { "a" };
        Some(format!(
            "{article} {name} has the cases {value} and {other}"
        ))
    }

    /// `base`, or `base2`, `base3`, …: the first that a new binding here may take.
    fn unused_name(&self, base: &str) -> String {
        let taken = |name: &str| {
            self.scopes.iter().flatten().any(|l| l.name == name)
                || self.module_pos(name).is_some()
                || self.uses.iter().any(|u| u.bound().0 == name)
        };
        std::iter::once(base.to_string())
            .chain((2..).map(|i| format!("{base}{i}")))
            .find(|name| !taken(name))
            .unwrap_or_default()
    }

    /// `ok`, `err`, `some`, `none` over `T!E` and `?T` (R10, R12).
    fn result_pattern(
        &mut self,
        kind: &'static str,
        bind: &'a Option<Option<Bind>>,
        pos: Pos,
        over: Ty,
        values: usize,
    ) -> Option<(String, Pos)> {
        self.uses_2b = true;
        let key = (kind.to_string(), pos);
        let names = |bind: &'a Option<Option<Bind>>| bind.iter().flatten();
        let skip = |c: &mut Self| {
            // the names still exist, so their uses add no second message
            for p in names(bind) {
                c.declare(&p.name, p.pos, Ty::Err, false, Val::Runtime, None);
            }
        };
        if over == Ty::Err {
            skip(self);
            return None;
        }
        let want_res = matches!(kind, "ok" | "err");
        let value = match over {
            Ty::Res(i) if want_res => Some(self.ress[i as usize]),
            Ty::Opt(i) if !want_res => Some((self.opts[i as usize], Ty::Void)),
            _ => None,
        };
        let Some((ok_t, err_t)) = value else {
            let form = if want_res { "T!E" } else { "?T" };
            let msg = format!(
                "`{kind}` needs a switch over {form}, found {}",
                self.tn(over)
            );
            let hint = self.cases_of(over);
            self.err("R8.switch_wrong_type", pos, msg, hint);
            skip(self);
            return None;
        };
        let held = match kind {
            "err" => Some(err_t),
            "none" => None,
            _ => Some(ok_t),
        };
        let Some(b) = bind else {
            return Some(key);
        };
        if values > 1 {
            self.several_values(&key.0, pos);
            skip(self);
            return Some(key);
        }
        match held {
            None => {
                self.err(
                    "R10.none_no_value",
                    pos,
                    "`none` has no value",
                    Some("case none:".into()),
                );
                skip(self);
            }
            Some(Ty::Void) => {
                let msg = format!("`ok` has no value in {}", self.tn(over));
                self.err("R10.ok_no_value", pos, msg, Some("case ok:".into()));
                skip(self);
            }
            Some(t) => {
                if let Some(p) = b {
                    self.declare(&p.name, p.pos, t, false, Val::Runtime, None);
                }
                self.pattern_types(kind, std::slice::from_ref(b));
            }
        }
        Some(key)
    }

    // ---- expressions ----

    /// The type the context wants versus the type found (R8).
    fn expect(&mut self, want: Ty, got: Ty, e: &Expr) {
        let hint = self.missing_value(want, got, e);
        self.expect_or(hint, want, got, e);
    }

    fn expect_or(&mut self, hint: Option<String>, want: Ty, got: Ty, e: &Expr) {
        if !self.fits_place(want, got) && want != Ty::Err && got != Ty::Err {
            let msg = format!("expected {}, found {}", self.tn(want), self.tn(got));
            let hint = hint.or_else(|| self.conv_hint(want, got, e));
            let pos = (self.name_pos.get(&(e.pos.offset, e.end)))
                .copied()
                .unwrap_or(e.pos);
            self.err("R8.type_mismatch", pos, msg, hint);
        }
    }

    /// A condition (R9); returns what is known about its value.
    fn cond(&mut self, e: &'a Expr, ctx: &str) -> Val {
        let (t, v) = self.rvalue(e);
        if t == Ty::Bool || t == Ty::Err {
            return v;
        }
        let text = self.text(e);
        let cmp = match t {
            t if t.is_int() => Some(format!("{text} != 0")),
            Ty::Str => Some(format!("{text} != \"\"")),
            _ => None,
        };
        let tn = self.tn(t);
        let (msg, hint) = match ctx {
            "expect" => (
                format!("condition is {tn}, not bool"),
                cmp.as_ref()
                    .map(|c| format!("compare explicitly: expect({c})")),
            ),
            "assert" => (
                format!("condition is {tn}, not bool"),
                cmp.as_ref()
                    .map(|c| format!("compare explicitly: assert({c})")),
            ),
            "if" | "else if" | "while" => (
                format!("condition is {tn}, not bool"),
                cmp.as_ref()
                    .map(|c| format!("compare explicitly: {ctx} {c}")),
            ),
            op => (
                format!("operand of `{op}` is {tn}, not bool"),
                cmp.as_ref().map(|c| format!("compare explicitly: {c}")),
            ),
        };
        let id = if matches!(ctx, "expect" | "assert" | "if" | "else if" | "while") {
            "R9.condition"
        } else {
            "R9.operand"
        };
        let mut d = Diag::new(id, e.pos, msg);
        d.hint = hint.or_else(|| self.missing_condition(t, ctx, e));
        if id == "R9.condition" {
            if let Some(c) = cmp {
                d = d.fix(e.pos.offset, e.end, c);
            }
        }
        self.diags.push(d);
        Val::Runtime
    }

    /// A value in a place where it is used: a literal becomes `int` or `f64`, a constant
    /// must fit its type (R8).
    fn rvalue(&mut self, e: &'a Expr) -> (Ty, Val) {
        let (t, v) = self.expr(e);
        self.finish(t, v, e, None)
    }

    /// The line of `e` with `inner` in its place; `inner` alone where `e` has several lines.
    fn line_with(&self, e: &Expr, inner: &Expr) -> String {
        self.line_replaced(e.pos.offset, e.end, self.text(inner))
    }

    /// The line of `from..to` with `new` there; `new` alone where that has several lines.
    fn line_replaced(&self, from: u32, to: u32, new: &str) -> String {
        let (from, to) = (self.off(from), self.off(to));
        let src = &self.whole.files.src;
        if src[from..to].contains('\n') {
            return flat(new);
        }
        let start = src[..from].rfind('\n').map_or(0, |i| i + 1);
        let end = src[to..].find('\n').map_or(src.len(), |i| to + i);
        format!(
            "{}{new}{}",
            src[start..from].trim_start(),
            src[to..end].trim_end()
        )
    }

    fn out_of_range(&mut self, pos: Pos) {
        let msg = "this value does not fit in int, which goes from -2^63 to 2^63 - 1";
        self.err("R8.int_range", pos, msg, None);
    }

    fn expr(&mut self, e: &'a Expr) -> (Ty, Val) {
        let place = std::mem::replace(&mut self.place_ty, Ty::Err);
        self.typed(e, |c| c.expr_kind(e, place))
    }

    /// Notes the type that `check` finds for `e`.
    fn typed(&mut self, e: &'a Expr, check: impl FnOnce(&mut Self) -> (Ty, Val)) -> (Ty, Val) {
        if matches!(e.kind, ExprKind::Call(..)) && !self.frames.is_empty() {
            self.last_callee = None;
            self.last_effect = None;
        }
        self.extend(e.pos.offset, e.end);
        let r = check(self);
        if matches!(e.kind, ExprKind::Call(..)) && self.call_effect(e) {
            if let Some(fr) = self.frames.last_mut() {
                fr.effect = true;
            }
        }
        self.exprs.insert((e.pos.offset, e.end), r.0);
        if r.0 == Ty::Err {
            self.untyped.insert((e.pos.offset, e.end));
        } else {
            self.untyped.remove(&(e.pos.offset, e.end));
        }
        if self.is_2c(r.0) {
            self.uses_2c = true;
        }
        r
    }

    fn expr_kind(&mut self, e: &'a Expr, place: Ty) -> (Ty, Val) {
        match &e.kind {
            ExprKind::Missing | ExprKind::BlockAfterCall => (Ty::Err, Val::Runtime),
            ExprKind::TypeApp(b, targs) => self.generic_fn_value(e, b, Some(targs), place),
            ExprKind::Ident(n)
                if self.gen_funcs.contains_key(n.as_str()) && self.local(n).is_none() =>
            {
                self.generic_fn_value(e, e, None, place)
            }
            ExprKind::FuncLit(l) => self.func_lit_value(e, l, place),
            ExprKind::Int(v) if self.lit_float => (Ty::FloatLit, Val::Float(*v as f64)),
            ExprKind::Int(v) => (Ty::IntLit, Val::Int(*v as i128)),
            ExprKind::Float(text) => self.float_lit(e, text),
            ExprKind::Rune(c) => {
                self.uses_2c = true;
                (Ty::Rune, Val::Int(*c as i128))
            }
            ExprKind::ListLit(items) => self.list_lit(e, items, place),
            ExprKind::MapLit(entries) => self.map_lit(e, entries, place),
            ExprKind::Bool(_) => (Ty::Bool, Val::Known),
            ExprKind::Str(segs) => {
                let mut known = true;
                for s in segs {
                    match s {
                        StrSeg::Lit(_) => {}
                        StrSeg::Expr(x) => {
                            known = false;
                            let outer = std::mem::replace(&mut self.in_text, true);
                            let (t, _) = self.rvalue(x);
                            self.in_text = outer;
                            if t == Ty::Void {
                                let msg =
                                    format!("`{}` has no value to put into text", self.text(x));
                                self.err("R28.no_text_value", x.pos, msg, None);
                            }
                        }
                        StrSeg::Fmt(x, f) => {
                            known = false;
                            let (t, _) = self.rvalue(x);
                            self.format_spec(x, t, f);
                        }
                    }
                }
                (Ty::Str, if known { Val::Known } else { Val::Runtime })
            }
            ExprKind::Ident(n) => self.lookup(n, e.pos),
            ExprKind::SelfRef => match self.cur.and_then(|id| self.fns[id].recv) {
                Some(t) => {
                    self.capture_self(Ty::Named(t));
                    (Ty::Named(t), Val::Runtime)
                }
                None => {
                    let msg = match self.cur.filter(|_| !self.in_test) {
                        Some(id) => format!(
                            "`self` is used in `{}`, which is not a method",
                            self.fns[id].decl.name
                        ),
                        None => "`self` is used outside a method".to_string(),
                    };
                    let hint = "take the value as a parameter, or declare the function as a method: T.name(…)";
                    self.err("R7.self_outside_method", e.pos, msg, Some(hint.into()));
                    (Ty::Err, Val::Runtime)
                }
            },
            ExprKind::Paren(x) => {
                self.place_ty = place;
                self.expr(x)
            }
            ExprKind::Unary(op, x) => self.unary(op, x, e.pos),
            ExprKind::Binary(op, l, r, opos) => {
                let found = self.binary(op, (l, r), *opos, place);
                // a generic variant on the left takes its types from the right and tells none
                if matches!(*op, "==" | "!=") && !self.types_from_other_operand(l) {
                    let left = self.exprs.get(&(l.pos.offset, l.end)).copied();
                    self.note_compared(left.unwrap_or(Ty::Err), r);
                }
                found
            }
            ExprKind::Call(f, args) => self.call(e, f, args, place),
            ExprKind::Field(base, name) => {
                if let Some(r) = self.generic_variant(e, base, name, None, place) {
                    return r;
                }
                if let Some(r) = self.typedef_variant(e, base, name, None, place) {
                    return r;
                }
                let ctor = matches!(place, Ty::Func(_))
                    .then(|| self.ctor_value(base, name))
                    .flatten();
                match ctor {
                    Some(t) => (t, Val::Runtime),
                    None => self.field(e, base, name),
                }
            }
            ExprKind::StructLit(name, inits) => self.struct_lit(e, name, inits, place),
            ExprKind::Chain(terms, ops) => self.chain(terms, ops),
            ExprKind::IfExpr(branches, last) => self.if_expr(e, branches, last, None),
            ExprKind::SwitchExpr(s) => self.switch_value(e, s, None),
            ExprKind::Named(_, x) => {
                // a builtin call: the value alone, where the name stood
                let hint = format!("pass it by position: {}", self.text(x));
                self.err(
                    "R25.named_argument",
                    e.pos,
                    by_name("this call", e),
                    Some(hint),
                );
                self.expr(x)
            }
            ExprKind::Mut(x) => {
                let text = flat(self.text(x));
                let msg =
                    format!("`mut {text}` is not an argument of a call, and only those take mut");
                self.err("R6.mut_not_arg", e.pos, msg, Some(format!("write {text}")));
                self.expr(x)
            }
            ExprKind::NoneVal => {
                self.uses_2b = true;
                let msg = "`none` has no type here: it needs a place of type ?T";
                let hint = "give it a variable with a type first, for example ?int x = none";
                self.err("R12.none_place", e.pos, msg, Some(hint.into()));
                (Ty::Err, Val::Runtime)
            }
            ExprKind::ErrVal(_) => {
                self.uses_2b = true;
                let msg = format!(
                    "`{}` has no type here: it needs a place of type T!E",
                    flat(self.text(e))
                );
                let hint =
                    "return it from a function that returns T!E, with E the type of this error";
                self.err("R12.err_place", e.pos, msg, Some(hint.into()));
                (Ty::Err, Val::Runtime)
            }
            ExprKind::SomeVal(x) => self.some_val(e, x, None, None),
            ExprKind::OkVal(x) => {
                self.uses_2b = true;
                let hint = match x {
                    Some(x) => format!("write the value itself: {}", self.line_with(e, x)),
                    None => "end the function, or write return".to_string(),
                };
                self.ok_pattern(e, hint);
                (Ty::Err, Val::Runtime)
            }
            ExprKind::Try(x, or) => self.try_expr(e, x, or.as_ref(), place),
            ExprKind::Index(base, idx, _) => {
                let (bt, _) = self.rvalue(base);
                self.index_of(e, (base, bt), idx, false)
            }
        }
    }

    fn unary(&mut self, op: &str, x: &'a Expr, pos: Pos) -> (Ty, Val) {
        if op == "!" {
            let v = self.cond(x, "!");
            return (Ty::Bool, if v == Val::Runtime { v } else { Val::Known });
        }
        let (t, v) = self.expr(x);
        if t == Ty::Err {
            return (t, Val::Runtime);
        }
        let allowed = |t: Ty| match op {
            "-" => (t.is_int() && t.signed()) || t.is_float(),
            _ => t.is_int(),
        };
        if !allowed(t) {
            let msg = format!("cannot apply `{op}` to {}", self.tn(t));
            let hint = match (op, t) {
                ("-", t) if t.is_int() => Some(format!(
                    "use (0).wrap_sub({}) for wrapping, or a signed type",
                    self.text(x)
                )),
                (_, t) if t.is_float() => Some("use ints for bit operations".to_string()),
                _ => None,
            };
            let missing = self.inner(t).filter(|&inner| allowed(inner)).map(|_| {
                self.missing_hint(&[t], |how| {
                    format!("{op}{}", self.unwrapped(how, x, t, false))
                })
            });
            self.err("R8.unary_type", pos, msg, hint.or(missing));
            return (Ty::Err, Val::Runtime);
        }
        match (op, v) {
            ("-", Val::Int(n)) => (t, Val::Int(-n)),
            ("-", Val::Float(f)) => (t, Val::Float(-f)),
            ("~", Val::Int(n)) => {
                let (lo, hi) = t.range().unwrap_or((i64::MIN as i128, i64::MAX as i128));
                if n < lo || n > hi {
                    self.lit_fits(t, n, x);
                    return (Ty::Err, Val::Runtime);
                }
                (t, Val::Int(if lo < 0 { !n } else { hi - n }))
            }
            _ => (t, if v == Val::Runtime { v } else { Val::Known }),
        }
    }

    fn binary(
        &mut self,
        op: &'static str,
        (l, r): (&'a Expr, &'a Expr),
        opos: Pos,
        place: Ty,
    ) -> (Ty, Val) {
        let before = self.diags.len();
        let found = match op {
            "??" => self.coalesce(l, r, opos, place),
            _ => self.both_operands(op, l, r, opos),
        };
        if self.reported_root(l) || self.reported_root(r) {
            self.drop_placeless(before);
        }
        found
    }

    fn both_operands(
        &mut self,
        op: &'static str,
        l: &'a Expr,
        r: &'a Expr,
        opos: Pos,
    ) -> (Ty, Val) {
        if op == "&&" || op == "||" {
            let known = self.cond(l, op) != Val::Runtime;
            let known = self.cond(r, op) != Val::Runtime && known;
            return (Ty::Bool, if known { Val::Known } else { Val::Runtime });
        }
        let placeless = |e: &Expr| {
            let mut e = e;
            while let ExprKind::Paren(x) = &e.kind {
                e = x;
            }
            matches!(e.kind, ExprKind::NoneVal | ExprKind::ErrVal(_))
        };
        if matches!(op, "==" | "!=") {
            let ok_value = |e: &'a Expr| match &e.without_parens().kind {
                ExprKind::OkVal(Some(x)) => Some(&**x),
                _ => None,
            };
            let found = match (ok_value(l), ok_value(r)) {
                (Some(x), None) => Some((x, r, false)),
                (None, Some(x)) => Some((x, l, true)),
                _ => None,
            };
            // an operand that takes its type from `ok …` has nothing to take
            if let Some((x, other, other_left)) = found.filter(|&(_, o, _)| {
                !placeless(o) && !self.types_from_other_operand(o) && !self.names_a_variant(o)
            }) {
                let ok = if other_left { r } else { l };
                return self.compared_with_ok(op, (l, r), ok, x, other, other_left);
            }
        }
        if matches!(op, "==" | "!=") && (placeless(l) || placeless(r)) {
            // `none` and `err(e)` take their type from the other operand
            if placeless(l) && placeless(r) {
                self.expr(l);
                return (Ty::Err, Val::Runtime);
            }
            let (known, other) = if placeless(l) { (r, l) } else { (l, r) };
            let (kt, _) = self.rvalue(known);
            let (ot, _) = self.at_site(kt, other, Site::Compare);
            if kt == Ty::Err || ot == Ty::Err {
                return (Ty::Err, Val::Runtime);
            }
            return (Ty::Bool, Val::Runtime);
        }
        if matches!(op, "==" | "!=")
            && (self.types_from_other_operand(l) || self.types_from_other_operand(r))
        {
            return self.equal_generic(op, l, r, opos);
        }
        if matches!(op, "==" | "!=") && self.names_a_variant(r) {
            return self.equal_at(op, l, r, opos, true);
        }
        let (lt, lv) = self.expr(l);
        let (rt, rv) = self.expr(r);
        self.arith(op, op, (l, lt, lv), (r, rt, rv), opos)
    }

    /// `f() == ok 3`: the hint depends on what `ok 3` is compared with.
    fn compared_with_ok(
        &mut self,
        op: &str,
        sides: (&'a Expr, &'a Expr),
        ok: &'a Expr,
        x: &'a Expr,
        other: &'a Expr,
        other_left: bool,
    ) -> (Ty, Val) {
        self.uses_2b = true;
        let (t, _) = self.rvalue(other);
        let hint = match t {
            Ty::Res(_) => self.result_compare_hint(op, sides, x, other_left),
            Ty::Opt(_) => {
                let some = format!("some {}", self.operand_text(x));
                let line = self.line_replaced(ok.pos.offset, ok.end, &some);
                format!("a ?T with a value is written `some`: {line}")
            }
            _ => format!("write the value itself: {}", self.line_with(ok, x)),
        };
        self.ok_pattern(ok, hint);
        (Ty::Err, Val::Runtime)
    }

    fn ok_pattern(&mut self, e: &Expr, hint: String) {
        let msg = format!(
            "`{}` is used as a value, but `ok` works only in a case of a switch",
            flat(self.text(e))
        );
        self.err("R12.ok_pattern", e.pos, msg, Some(hint));
    }

    /// How to ask whether a `T!E` is ok with a value: no expression says that, outside a test.
    fn result_compare_hint(
        &self,
        op: &str,
        (l, r): (&Expr, &Expr),
        value: &Expr,
        result_left: bool,
    ) -> String {
        let result = if result_left { l } else { r };
        let value = self.operand_text(value);
        if op == "==" && matches!(self.around(), missing::Around::Test) {
            let tried = format!("try {}", self.operand_text(result));
            let (a, b) = match result_left {
                true => (tried, value),
                false => (value, tried),
            };
            let line = self.line_replaced(l.pos.offset, r.end, &format!("{a} == {b}"));
            return format!("an error may fail this test, so write {line}");
        }
        let n = self.unused_name("n");
        format!(
            "there is no short form: use switch {}, where case ok({n}) gives {n} {op} {value} \
             and case err(_) gives {}",
            flat(self.text(result)),
            op == "!="
        )
    }

    /// `t == Tree.Empty`: a generic operand takes its type parameters from the other operand,
    /// as from any place (R27). Of two generic operands the one that tells the type of the
    /// other is the place, whichever side it is on.
    fn equal_generic(&mut self, op: &str, l: &'a Expr, r: &'a Expr, opos: Pos) -> (Ty, Val) {
        if !self.types_from_other_operand(l) {
            return self.equal_at(op, l, r, opos, true);
        }
        // no expression has this span: a look with the right operand as the place failed
        let at = (opos.offset, opos.offset);
        if self.looked(at).is_none() {
            let mark = self.reported();
            let found = self.equal_at(op, l, r, opos, false);
            if self.diags.len() == mark.diags || !self.types_from_other_operand(r) {
                return found;
            }
            self.unreport(&mark);
            self.keep_look(at, Ty::Err, Vec::new());
        }
        self.equal_at(op, l, r, opos, true)
    }

    /// One operand checked as the place of the other; a literal operand tells no type.
    fn equal_at(
        &mut self,
        op: &str,
        l: &'a Expr,
        r: &'a Expr,
        opos: Pos,
        left_is_place: bool,
    ) -> (Ty, Val) {
        let (known, other) = if left_is_place { (l, r) } else { (r, l) };
        let (kt, kv) = self.expr(known);
        if kt == Ty::Err {
            if is_if_value(other) {
                self.expr(other);
            }
            return (Ty::Err, Val::Runtime);
        }
        let (ot, ov) = if kt.is_lit() {
            self.expr(other)
        } else {
            self.at_site(kt, other, Site::Compare)
        };
        let (k, o) = ((known, kt, kv), (other, ot, ov));
        let (a, b) = if left_is_place { (k, o) } else { (o, k) };
        self.arith(op, op, a, b, opos)
    }

    /// The type of `l op r` for operands of these types, `None` if `op` does not take them.
    fn op_result(&self, op: &str, lt: Ty, rt: Ty) -> Option<Ty> {
        let same = lt == rt;
        match op {
            "+" if same && lt == Ty::Str => Some(Ty::Str),
            "+" | "-" | "*" | "/" | "%" if same && lt.is_number() => Some(lt),
            _ if is_int_op(op) && same && lt.is_int() => Some(lt),
            "==" | "!=" if same && lt != Ty::Void => Some(Ty::Bool),
            "<" | "<=" | ">" | ">=" if same && self.is_ordered(lt) => Some(Ty::Bool),
            _ => None,
        }
    }

    /// `l op r` for already evaluated operands; `shown` is the operator in messages
    /// (`+=` for `x += y`). A literal operand takes the type of the other (R8).
    pub(super) fn arith(
        &mut self,
        op: &str,
        shown: &str,
        (l, lt, lv): (&'a Expr, Ty, Val),
        (r, rt, rv): (&'a Expr, Ty, Val),
        opos: Pos,
    ) -> (Ty, Val) {
        if lt == Ty::Err || rt == Ty::Err {
            return (Ty::Err, Val::Runtime);
        }
        let (l_lit, r_lit) = (lt.is_lit(), rt.is_lit());
        let (mut lt, mut lv, mut rt, mut rv) = (lt, lv, rt, rv);
        // literals: both literals, or one takes the type of the other
        match (lt.is_lit(), rt.is_lit()) {
            (true, true) => {
                if lt != rt {
                    // an integer literal next to a float literal is a float
                    for (t, v) in [(&mut lt, &mut lv), (&mut rt, &mut rv)] {
                        if let Val::Int(n) = *v {
                            *v = Val::Float(n as f64);
                        }
                        *t = Ty::FloatLit;
                    }
                }
            }
            (true, false) if rt.is_number() => (lt, lv) = self.adopt(rt, lt, lv, l),
            (false, true) if lt.is_number() => (rt, rv) = self.adopt(lt, rt, rv, r),
            _ => {
                (lt, lv) = self.finish(lt, lv, l, None);
                (rt, rv) = self.finish(rt, rv, r, None);
            }
        }
        if lt == Ty::Err || rt == Ty::Err {
            return (Ty::Err, Val::Runtime);
        }
        let same = lt == rt;
        let int_op = is_int_op(op);
        let Some(ty) = self.op_result(op, lt, rt) else {
            if matches!(op, "<" | "<=" | ">" | ">=") && same && self.unordered_param(lt) {
                self.ordered_needed(lt, shown, opos);
                return (Ty::Err, Val::Runtime);
            }
            let msg = format!(
                "cannot apply `{shown}` to {} and {}",
                self.tn(lt),
                self.tn(rt)
            );
            let (ltext, rtext) = (self.text(l), self.text(r));
            let arithmetic = matches!(op, "+" | "-" | "*" | "/" | "%") || int_op;
            let missing = self.inner(lt).is_some() || self.inner(rt).is_some();
            let fits = self.fits_unwrapped(op, (lt, lv, l_lit), (rt, rv, r_lit));
            let rune = (op == shown).then(|| self.rune_hint(op, (l, lt), (r, rt)));
            let hint = if op == "+" && !missing && (lt == Ty::Str || rt == Ty::Str) {
                if lt == Ty::Rune || rt == Ty::Rune {
                    Some("build text with interpolation: \"{s}{r}\"".to_string())
                } else {
                    Some("build text with interpolation: \"{a}{b}\"".to_string())
                }
            } else if matches!(op, "==" | "!=")
                && self.equality_hint(op, (l, lt), (r, rt)).is_some()
            {
                self.equality_hint(op, (l, lt), (r, rt))
            } else if let Some(hint) = rune.flatten() {
                Some(hint)
            } else if fits {
                self.missing_binary(op, shown, (l, lt), (r, rt))
            } else if lt.is_float() && rt.is_float() && int_op {
                Some("use ints for bit operations".to_string())
            } else if lt == Ty::Rune && rt.is_int() && arithmetic {
                Some(format!("rune(int({ltext}) {op} {rtext})"))
            } else if lt.is_number() && rt.is_number() && op.starts_with("wrap_") {
                Some(format!("{ltext}.{op}({}({rtext}))", self.tn(lt)))
            } else if lt.is_number() && rt.is_number() {
                Some(format!("{ltext} {shown} {}({rtext})", self.tn(lt)))
            } else {
                None
            };
            let fix = self.rune_fix(shown, (l, lt), (r, rt));
            let mut d = Diag::new("R8.binary_types", opos, msg);
            d.hint = hint;
            if let Some(to) = fix {
                d = d.fix(l.pos.offset, r.end, to);
            }
            self.diags.push(d);
            return (Ty::Err, Val::Runtime);
        };
        match (lv, rv) {
            (Val::Int(a), Val::Int(b)) if ty.is_int() => {
                return match self.fold(op, a, b, opos, (l, r), ty) {
                    Some(v) => (ty, Val::Int(v)),
                    None => (Ty::Err, Val::Runtime),
                };
            }
            (Val::Float(a), Val::Float(b)) if ty.is_float() => {
                let v = match op {
                    "+" => a + b,
                    "-" => a - b,
                    "*" => a * b,
                    "/" => a / b,
                    _ => a % b,
                };
                return (ty, Val::Float(v));
            }
            _ => {}
        }
        // a constant operand next to a runtime one is used at its place: it must fit
        for (t, v, e) in [(lt, lv, l), (rt, rv, r)] {
            if let Val::Int(n) = v {
                if t.range().is_some() && !self.lit_fits(t, n, e) {
                    return (Ty::Err, Val::Runtime);
                }
            }
        }
        let known = lv != Val::Runtime && rv != Val::Runtime;
        (ty, if known { Val::Known } else { Val::Runtime })
    }

    /// Exact arithmetic on integer constants of type `ty` (R8, R29); a certain abort
    /// is R14.
    fn fold(
        &mut self,
        op: &str,
        a: i128,
        b: i128,
        opos: Pos,
        (l, r): (&Expr, &Expr),
        ty: Ty,
    ) -> Option<i128> {
        let (lo, hi) = ty.range().unwrap_or((i64::MIN as i128, i64::MAX as i128));
        let (bits, signed) = (ty.bits(), ty.signed());
        let bitwise = matches!(
            op,
            "wrap_add" | "wrap_sub" | "wrap_mul" | "&" | "|" | "^" | "<<" | ">>"
        );
        if bitwise {
            for (n, e) in [(a, l), (b, r)] {
                if n < lo || n > hi {
                    self.lit_fits(ty, n, e);
                    return None;
                }
            }
        }
        // the value modulo 2^bits, as a number of the type
        let wrap = |v: i128| {
            let m = 1i128 << bits;
            let w = v.rem_euclid(m);
            if signed && w >= m / 2 {
                w - m
            } else {
                w
            }
        };
        let v = match op {
            "+" => a.checked_add(b),
            "-" => a.checked_sub(b),
            "*" => a.checked_mul(b),
            "/" | "%" if b == 0 => {
                let msg = format!("`{a} {op} {b}` is a division by zero");
                self.err("R14.div_zero", opos, msg, None);
                return None;
            }
            "/" => Some(a / b),
            "%" => Some(a % b),
            "wrap_add" => Some(wrap(a + b)),
            "wrap_sub" => Some(wrap(a - b)),
            "wrap_mul" => Some(wrap(a.wrapping_mul(b))),
            "&" => Some(a & b),
            "|" => Some(a | b),
            "^" => Some(a ^ b),
            "<<" | ">>" if !(0..bits as i128).contains(&b) => {
                let msg = format!("shift by {b} out of range 0..{}", bits - 1);
                self.err("R14.shift_range", opos, msg, None);
                return None;
            }
            "<<" => Some(wrap(a << b)),
            ">>" => Some(a >> b),
            // comparisons of constants stay runtime values of type bool
            _ => return Some(a),
        };
        if v.is_none() {
            self.out_of_range(opos);
        }
        v
    }

    // ---- data (R5, R7) ----

    fn field(&mut self, e: &'a Expr, base: &'a Expr, name: &'a str) -> (Ty, Val) {
        if let Some(r) = self.generic_variant(e, base, name, None, Ty::Err) {
            return r;
        }
        if let Some(eid) = self.enum_of(base) {
            return self.variant(e, eid, name, None);
        }
        if let ExprKind::Ident(tn) = &base.kind {
            let has = self
                .type_ids
                .get(tn.as_str())
                .is_some_and(|&t| self.types[t as usize].methods.contains_key(name));
            if has && self.local(tn).is_none() {
                self.method_not_value(&format!("{tn}.{name}"), e.pos);
                return (Ty::Err, Val::Runtime);
            }
        }
        let (bt, _) = self.rvalue(base);
        if self.assigning && matches!(bt, Ty::Opt(_)) && self.map_entry(base) {
            self.map_place_error(e);
            return (Ty::Err, Val::Runtime);
        }
        match bt {
            Ty::Err => (Ty::Err, Val::Runtime),
            Ty::Named(id) if self.types[id as usize].opaque.is_some() => {
                let msg = format!("{} has no field `{name}`", self.tn(bt));
                self.err("R8.no_field_type", e.pos, msg, None);
                (Ty::Err, Val::Runtime)
            }
            Ty::Named(id) => match &self.types[id as usize].kind {
                Kind::Struct(fs) => match fs.iter().find(|f| f.name == name) {
                    Some(f) => (f.ty, Val::Runtime),
                    None => {
                        if self.types[id as usize].methods.contains_key(name) {
                            self.method_not_value(name, e.pos);
                            return (Ty::Err, Val::Runtime);
                        }
                        let tname = self.type_text(id, false);
                        let names: Vec<&str> = fs.iter().map(|f| f.name).collect();
                        let hint =
                            closest(name, names.into_iter()).map(|c| format!("did you mean {c}?"));
                        self.err(
                            "R4.no_field",
                            e.pos,
                            format!("`{tname}` has no field `{name}`"),
                            hint,
                        );
                        (Ty::Err, Val::Runtime)
                    }
                },
                Kind::Enum(_) => {
                    let msg = format!(
                        "`.{name}` cannot read a value of the enum {}: only switch can",
                        self.tn(bt)
                    );
                    let hint = self.case_with(id, base, name);
                    self.err("R8.enum_values_switch", e.pos, msg, Some(hint));
                    (Ty::Err, Val::Runtime)
                }
            },
            t => {
                let msg = format!("{} has no field `{name}`", self.tn(t));
                self.err("R8.no_field_type", e.pos, msg, None);
                (Ty::Err, Val::Runtime)
            }
        }
    }

    /// The switch over `base` that names the value `name` of the enum `id`.
    fn case_with(&self, id: u32, base: &Expr, name: &str) -> String {
        let variants = match &self.types[id as usize].kind {
            Kind::Enum(vs) => vs.as_slice(),
            Kind::Struct(_) => &[],
        };
        let holds = |v: &&VariantInfo| v.fields.iter().any(|f| f.1 == name);
        let case = match variants.iter().find(holds) {
            Some(v) => {
                let named = |f: &(Ty, &str)| {
                    if f.1 == name {
                        f.1.to_string()
                    } else {
                        "_".into()
                    }
                };
                let names: Vec<String> = v.fields.iter().map(named).collect();
                format!("{}.{}({})", self.pasted(id), v.name, names.join(", "))
            }
            None => "…".to_string(),
        };
        format!("switch {} {{ case {case}: … }}", flat(self.text(base)))
    }

    /// `E.V` or `E.V(args)`.
    fn variant(
        &mut self,
        e: &'a Expr,
        eid: u32,
        name: &str,
        args: Option<&'a [Expr]>,
    ) -> (Ty, Val) {
        let (tname, code) = (self.said(eid), self.pasted(eid));
        let Kind::Enum(vs) = &self.types[eid as usize].kind else {
            return (Ty::Err, Val::Runtime);
        };
        let Some(v) = vs.iter().find(|v| v.name == name) else {
            let names: Vec<&str> = vs.iter().map(|v| v.name).collect();
            let hint =
                closest(name, names.into_iter()).map(|c| format!("did you mean {code}.{c}?"));
            self.err(
                "R4.no_variant",
                e.pos,
                format!("`{tname}` has no variant `{name}`"),
                hint,
            );
            return (Ty::Err, Val::Runtime);
        };
        let fields = v.fields.clone();
        let list: Vec<String> = fields
            .iter()
            .map(|(t, n)| format!("{} {n}", self.tn(*t)))
            .collect();
        let full = format!("{tname}.{name}");
        match args {
            None if !fields.is_empty() => {
                let values = list.join(", ");
                let msg = format!("`{full}` needs its values: {code}.{name}({values})");
                self.err("R8.variant_needs_values", e.pos, msg, None);
                (Ty::Err, Val::Runtime)
            }
            None => (Ty::Named(eid), Val::Known),
            Some(_) if fields.is_empty() => {
                let msg = format!("`{full}` has no values; write {code}.{name}");
                self.err("R8.variant_no_values", e.pos, msg, None);
                (Ty::Err, Val::Runtime)
            }
            Some(args)
                if args.len() != fields.len()
                    && !self.block_fills(args.len(), fields.len(), fields.last().map(|f| f.0)) =>
            {
                let msg = format!(
                    "`{full}` takes {} values, found {}",
                    fields.len(),
                    args.len()
                );
                self.err("R8.variant_arity", e.pos, msg, None);
                (Ty::Err, Val::Runtime)
            }
            Some(args) => {
                let mut known = true;
                for (a, (t, _)) in args.iter().zip(&fields) {
                    let (_, av) = self.at_place(*t, a, None);
                    known &= av != Val::Runtime;
                }
                (
                    Ty::Named(eid),
                    if known { Val::Known } else { Val::Runtime },
                )
            }
        }
    }

    fn struct_lit(
        &mut self,
        e: &'a Expr,
        name: &'a str,
        inits: &'a [FieldInit],
        place: Ty,
    ) -> (Ty, Val) {
        let id = if self.gen_types.contains_key(name) {
            match self.generic_struct_place(e, name, inits, place) {
                Some(id) => Some(id),
                None => return (Ty::Err, Val::Runtime),
            }
        } else {
            match (self.type_ids.get(name), self.typedef_of(name)) {
                (Some(&id), _) => Some(id),
                (None, Some(t)) => match self.typedef_literal(e, name, t, place) {
                    Some(id) => Some(id),
                    None => return (Ty::Err, Val::Runtime),
                },
                (None, None) => None,
            }
        };
        let Some(id) = id else {
            if self.no_module_type(name, e.pos) {
                return (Ty::Err, Val::Runtime);
            }
            let hint =
                closest(name, self.type_ids.keys().copied()).map(|c| format!("did you mean {c}?"));
            self.err(
                "R4.unknown_type",
                e.pos,
                format!("unknown type `{name}`"),
                hint,
            );
            return (Ty::Err, Val::Runtime);
        };
        let fields: Vec<(&'a str, Ty, bool)> = match &self.types[id as usize].kind {
            Kind::Struct(fs) => fs
                .iter()
                .map(|f| (f.name, f.ty, f.default.is_some()))
                .collect(),
            Kind::Enum(_) => {
                let msg = format!("`{name}` is an enum; write {name}.Variant");
                self.err("R8.enum_as_struct", e.pos, msg, None);
                return (Ty::Err, Val::Runtime);
            }
        };
        let mut given: Vec<(&str, Pos)> = Vec::new();
        let mut known = true;
        let mut ok = true;
        for i in inits {
            let Some(&(_, fty, _)) = fields.iter().find(|f| f.0 == i.name) else {
                let names: Vec<&str> = fields.iter().map(|f| f.0).collect();
                let hint =
                    closest(&i.name, names.into_iter()).map(|c| format!("did you mean {c}?"));
                self.err(
                    "R4.no_field",
                    i.pos,
                    format!("`{}` has no field `{}`", self.type_text(id, false), i.name),
                    hint,
                );
                ok = false;
                continue;
            };
            if let Some((_, p)) = given.iter().find(|(n, _)| *n == i.name) {
                let msg = format!("`{}` is given twice, first at {}", i.name, self.at(*p));
                self.err("R4.field_twice", i.pos, msg, None);
                ok = false;
                continue;
            }
            given.push((&i.name, i.pos));
            if self.field_without_variable(i) {
                ok = false;
                continue;
            }
            let (_, v) = self.at_place(fty, &i.value, None);
            known &= v != Val::Runtime;
            self.limit_unit(id, &i.name, &i.value);
        }
        let missing: Vec<(&str, Ty)> = fields
            .iter()
            .filter(|(n, _, d)| !d && !given.iter().any(|(g, _)| g == n))
            .map(|(n, t, _)| (*n, *t))
            .collect();
        if ok && !missing.is_empty() {
            let list: Vec<String> = missing.iter().map(|(n, _)| format!("`{n}`")).collect();
            let mut parts: Vec<String> = inits
                .iter()
                .map(|i| format!("{}: {}", i.name, self.text(&i.value)))
                .collect();
            parts.extend(
                missing
                    .iter()
                    .map(|(n, t)| format!("{n}: {}", self.zero(*t))),
            );
            let hint = format!("{name}{{{}}}", parts.join(", "));
            let shown = self.type_text(id, false);
            let msg = format!("`{shown}` needs a value for {}", list.join(", "));
            self.err("R5.missing_fields", e.pos, msg, Some(hint));
        } else if ok {
            let declared: Vec<&str> = fields.iter().map(|f| f.0).collect();
            self.note_order(e, &declared, inits);
        }
        if fields
            .iter()
            .any(|(n, _, d)| *d && !given.iter().any(|(g, _)| g == n))
        {
            known = false; // a default is computed when the literal is made
        }
        (Ty::Named(id), if known { Val::Known } else { Val::Runtime })
    }

    fn if_expr(
        &mut self,
        e: &'a Expr,
        branches: &'a [(Expr, ValueBlock)],
        last: &'a ValueBlock,
        place: Option<(Ty, Site)>,
    ) -> (Ty, Val) {
        let mut ty: Option<Ty> = None;
        let all = branches
            .iter()
            .map(|(c, b)| (Some(c), b))
            .chain([(None, last)]);
        for (c, vb) in all {
            if let Some(c) = c {
                self.cond(c, "if");
            }
            self.branch(&mut ty, e, vb, place, "branch of if");
        }
        if ty.is_none() {
            self.err(
                "R15.no_branch_value",
                e.pos,
                "no branch of this if gives a value",
                None,
            );
        }
        (ty.unwrap_or(Ty::Err), Val::Runtime)
    }

    /// One branch of `e`, an `if` or a `switch` as a value; `ty` is the type of those before it.
    fn branch(
        &mut self,
        ty: &mut Option<Ty>,
        e: &'a Expr,
        vb: &'a ValueBlock,
        place: Option<(Ty, Site)>,
        what: &str,
    ) {
        self.scopes.push(Vec::new());
        for s in &vb.stmts {
            self.stmt(s);
        }
        self.branch_values
            .extend(vb.value.as_ref().map(|v| v.pos.offset));
        let found = (vb.value.as_ref()).map(|v| (v, self.branch_value(v, place)));
        self.scopes.pop();
        let Some((value, t)) = found else {
            return; // ends in return, break or continue: never arrives
        };
        match *ty {
            Some(Ty::Err) => {}
            _ if t == Ty::Void => {
                let part = what.split(' ').next().unwrap_or(what);
                let hint = format!("end the {part} with the value on a line of its own");
                let msg = format!("this {what} gives no value");
                self.err("R15.branch_no_value", value.pos, msg, Some(hint));
                *ty = Some(Ty::Err);
            }
            None => *ty = Some(t),
            Some(first) if t != first && t != Ty::Err => {
                let (first, t) = (self.tn(first), self.tn(t));
                let whole = what
                    .replacen("branch", "branches", 1)
                    .replacen("case", "cases", 1);
                let msg = format!("the {whole} give {first} and {t}");
                self.err("R8.branch_types", e.pos, msg, None);
                *ty = Some(Ty::Err);
            }
            Some(_) => {}
        }
    }

    /// The type of the value of one branch. With a place it is that of the place, also after an
    /// error: that was reported at the value.
    fn branch_value(&mut self, value: &'a Expr, place: Option<(Ty, Site)>) -> Ty {
        let Some((want, site)) = place else {
            return self.rvalue(value).0;
        };
        let (t, _) = self.at_site(want, value, site);
        if t == Ty::Void {
            // the caller says that the branch has no value, not that `void` does not fit
            self.diags.pop();
            return t;
        }
        if matches!(site, Site::Compare) && t != want && self.fits_place(want, t) {
            // an operand of `==` is not wrapped (R28)
            let hint = match want {
                Ty::Opt(_) if self.inner(want) == Some(t) => {
                    Some(format!("some({})", self.text(value)))
                }
                Ty::Res(_) => Some("use switch to look at the value".to_string()),
                _ => None,
            };
            self.wrong_place(want, &self.tn(t), value, hint);
        }
        want
    }

    // ---- calls (R6, R7, R13) ----

    /// A call. A block after it is no argument (R26): the call is checked as written without
    /// the block, and the block is reported once, with the function literal that replaces it
    /// when it stands for the parameter the call lacks (`block_fills`).
    fn call(&mut self, e: &'a Expr, f: &'a Expr, args: &'a [Expr], place: Ty) -> (Ty, Val) {
        let (block, args) = match args.split_last() {
            Some((b, rest)) if is_block(b) => (Some(b), rest),
            _ => (None, args),
        };
        let outer = std::mem::replace(&mut self.block_slot, block.map(|_| None));
        let r = self.call_path(e, f, args, place);
        let slot = std::mem::replace(&mut self.block_slot, outer).flatten();
        if slot.is_some() {
            // the literal that stands for the block may have an effect (R13)
            self.call_lit.insert((e.pos.offset, e.end));
        }
        if let Some(b) = block {
            self.block_argument(b.pos, b.end, slot.map(|t| (e, args, t)));
        }
        r
    }

    fn call_path(&mut self, e: &'a Expr, f: &'a Expr, args: &'a [Expr], place: Ty) -> (Ty, Val) {
        match &f.kind {
            ExprKind::Field(base, m) => {
                if let Some(module) = self.module_name(base) {
                    return self.module_call(e, module, m, args);
                }
                if let Some(r) = self.generic_variant(e, base, m, Some(args), place) {
                    self.last_callee = None;
                    self.last_effect = Some(false);
                    return r;
                }
                if let Some(eid) = self.enum_of(base) {
                    let r = self.variant(e, eid, m, Some(args));
                    self.last_callee = None;
                    self.last_effect = Some(false);
                    return r;
                }
                if let Some(r) = self.typedef_variant(e, base, m, Some(args), place) {
                    self.last_callee = None;
                    self.last_effect = Some(false);
                    return r;
                }
                self.method_call(e, f, base, m, args, place)
            }
            ExprKind::Ident(name) => {
                let r = self.fn_call(e, f, name, args, place);
                if matches!(
                    name.as_str(),
                    "print" | "assert" | "expect" | "expect_panic"
                ) {
                    // an effect of its own, whatever its arguments called
                    self.last_callee = None;
                    self.last_effect = None;
                }
                r
            }
            ExprKind::TypeApp(b, targs) if matches!(&b.kind, ExprKind::Ident(n) if self.gen_funcs.contains_key(n.as_str())) =>
            {
                let ExprKind::Ident(name) = &b.kind else {
                    unreachable!()
                };
                self.generic_call(e, f, name, Some(targs), args, place)
            }
            // a private generic function of a module
            ExprKind::TypeApp(b, _) if matches!(&b.kind, ExprKind::Ident(n) if n.contains('.') && !self.gen_types.contains_key(n.as_str())) => {
                self.call_path(e, b, args, place)
            }
            ExprKind::Index(..) | ExprKind::Call(..) | ExprKind::Paren(_) => {
                let (t, _) = self.rvalue(f);
                match t {
                    Ty::Func(fi) => {
                        let name = self.text(f).to_string();
                        self.call_param(e, f, &name, fi, args)
                    }
                    Ty::Err => (Ty::Err, Val::Runtime),
                    t => {
                        let msg = format!("`{}` is {}, not a function", self.text(f), self.tn(t));
                        self.err("R8.not_callable", f.pos, msg, None);
                        (Ty::Err, Val::Runtime)
                    }
                }
            }
            _ => {
                let msg = format!(
                    "`{}` is not a function and cannot be called",
                    flat(self.text(f))
                );
                self.err("R8.not_callable", f.pos, msg, None);
                (Ty::Err, Val::Runtime)
            }
        }
    }

    fn fn_call(
        &mut self,
        e: &'a Expr,
        f: &'a Expr,
        name: &'a str,
        args: &'a [Expr],
        place: Ty,
    ) -> (Ty, Val) {
        if let Some(l) = self.called_local(name) {
            if let Ty::Func(fi) = l.ty {
                return self.call_param(e, f, name, fi, args);
            }
            if l.ty == Ty::Err {
                return (Ty::Err, Val::Runtime);
            }
            let msg = format!("`{name}` is {}, not a function", self.tn(l.ty));
            self.err("R8.local_not_fn", f.pos, msg, None);
            return (Ty::Err, Val::Runtime);
        }
        self.sleep_unit(name, args);
        match name {
            "print" => {
                if args.len() != 1 {
                    let msg = format!("`print` takes 1 argument, found {}", args.len());
                    self.err("R8.arg_count", e.pos, msg, None);
                    return (Ty::Void, Val::Runtime);
                }
                for a in args {
                    let (t, _) = self.rvalue(a);
                    if t == Ty::Void {
                        let msg = format!("`{}` has no value to print", self.text(a));
                        self.err("R28.no_print_value", a.pos, msg, None);
                    }
                }
                if let Some(id) = self.cur {
                    self.facts[id].prints = true;
                }
                self.effect_in_default(e, None);
                self.last_callee = None;
                self.last_effect = Some(true);
                return (Ty::Void, Val::Runtime);
            }
            "range" => {
                // `range(n)`, `range(a, b)`: the ints n.. as a list (§4.1); a loop over it
                // builds no list (backend)
                if args.is_empty() || args.len() > 2 {
                    for a in args {
                        self.rvalue(a);
                    }
                    let msg = format!("`range` takes 1 or 2 arguments, found {}", args.len());
                    self.err("R8.range_arity", e.pos, msg, None);
                    return (Ty::Err, Val::Runtime);
                }
                for a in args {
                    self.at_place(Ty::Int, a, None);
                }
                self.uses_2c = true;
                self.last_callee = None;
                self.last_effect = Some(false);
                return (self.list(Ty::Int), Val::Runtime);
            }
            "expect" => {
                if !self.in_test {
                    let cond = args.first().map_or("cond", |a| self.text(a));
                    let hint = format!("use assert({cond}) in functions");
                    let msg = self.outside_test("expect");
                    let d = Diag::new("R18.expect_outside_test", f.pos, msg)
                        .hint(hint)
                        .fix(f.pos.offset, f.end, "assert");
                    self.diags.push(d);
                    return (Ty::Err, Val::Runtime);
                }
                if args.len() != 1 {
                    let msg = format!("`expect` takes 1 argument, found {}", args.len());
                    self.err("R8.arg_count", e.pos, msg, None);
                    return (Ty::Void, Val::Runtime);
                }
                for a in args {
                    self.cond(a, "expect");
                }
                return (Ty::Void, Val::Runtime);
            }
            "expect_panic" => return self.expect_panic(e, f, args),
            "assert" => {
                self.uses_2c = true;
                if args.len() != 1 {
                    let msg = format!("`assert` takes 1 argument, found {}", args.len());
                    self.err("R8.arg_count", e.pos, msg, None);
                    return (Ty::Void, Val::Runtime);
                }
                self.cond(&args[0], "assert");
                if let Some(id) = self.cur {
                    self.facts[id].prints = true;
                }
                self.effect_in_default(e, None);
                self.last_callee = None;
                self.last_effect = Some(true);
                return (Ty::Void, Val::Runtime);
            }
            "repeat" => {
                self.uses_2c = true;
                if args.len() != 2 {
                    for a in args {
                        self.rvalue(a);
                    }
                    let msg = format!("`repeat` takes 2 arguments, found {}", args.len());
                    self.err("R8.arg_count", e.pos, msg, None);
                    return (Ty::Err, Val::Runtime);
                }
                let want = match self.peeled(place) {
                    Ty::List(i) => Some(self.lists[i as usize]),
                    _ => None,
                };
                let et = match want {
                    Some(t) => self.at_place(t, &args[0], None).0,
                    None => self.rvalue(&args[0]).0,
                };
                self.at_place(Ty::Int, &args[1], None);
                self.last_callee = None;
                self.last_effect = Some(false);
                return (self.list(want.unwrap_or(et)), Val::Runtime);
            }
            "int" | "bool" | "str" | "rune" | "i8" | "i16" | "i32" | "u8" | "u16" | "u32"
            | "u64" | "f64" => return self.convert_pure(e, name, args),
            n if self.type_ids.contains_key(n) => return self.convert_pure(e, name, args),
            _ => {}
        }
        if self.gen_funcs.contains_key(name) {
            return self.generic_call(e, f, name, None, args, place);
        }
        let Some(&id) = self.funcs.get(name) else {
            if let Some(t) = self.typedef_of(name) {
                return self.typedef_conversion(e, f, name, args, t);
            }
            if self.consts.contains_key(name) {
                let msg = format!("`{name}` is a const, not a function");
                self.err("R8.const_not_fn", f.pos, msg, None);
            } else if let Some((module, member)) = name.split_once('.') {
                self.module_member(module, member, f.pos, true);
            } else if !self.method_hint(e, name, args) {
                self.unknown_name(name, f.pos);
            }
            return (Ty::Err, Val::Runtime);
        };
        let ret = self.fns[id].ret;
        if !self.args(e, id, args, Vec::new()) {
            return (Ty::Err, Val::Runtime);
        }
        self.effect_in_default(e, Some(id));
        self.last_callee = Some(id);
        self.last_effect = None;
        (ret, Val::Runtime)
    }

    fn method_call(
        &mut self,
        e: &'a Expr,
        f: &'a Expr,
        base: &'a Expr,
        m: &'a str,
        args: &'a [Expr],
        place: Ty,
    ) -> (Ty, Val) {
        let (bt, bv) = self.expr(base);
        if matches!(m, "wrap_add" | "wrap_sub" | "wrap_mul") && bt.is_int() {
            return self.wrap_call(e, base, (bt, bv), m, args, place);
        }
        let (bt, _) = self.finish(bt, bv, base, None);
        if let Ty::Named(id) = bt {
            if let Kind::Struct(fs) = &self.types[id as usize].kind {
                if let Some(Ty::Func(fi)) = fs.iter().find(|x| x.name == m).map(|x| x.ty) {
                    let name = self.text(f).to_string();
                    return self.call_param(e, f, &name, fi, args);
                }
            }
        }
        if let (Ty::Opt(i), true) = (bt, self.map_entry(base)) {
            // `m[k].push(x)`: an entry is changed by assigning it (R30)
            let inner = self.opts[i as usize];
            let changes = match inner {
                Ty::Named(t) => self.types[t as usize]
                    .methods
                    .get(m)
                    .is_some_and(|&id| self.fns[id].decl.mut_self.is_some()),
                _ => self.builtin_changes(inner, m),
            };
            if changes {
                self.map_place_error(base);
                for a in args {
                    self.rvalue(a);
                }
                return (Ty::Err, Val::Runtime);
            }
        }
        let tid = match bt {
            Ty::Named(tid) if self.is_standard(tid) => {
                return self.builtin_method(e, base, bt, m, args)
            }
            Ty::Named(tid) if self.types[tid as usize].opaque.is_none() => tid,
            Ty::Str | Ty::Rune | Ty::List(_) | Ty::Map(_) => {
                return self.builtin_method(e, base, bt, m, args)
            }
            t if t.is_number() => return self.builtin_method(e, base, bt, m, args),
            _ => {
                if bt != Ty::Err {
                    let (id, msg) = if bt == Ty::Void {
                        (
                            "R8.chain_void",
                            format!("`{m}` needs a value, but the call before it returns nothing"),
                        )
                    } else {
                        (
                            "R8.no_method",
                            format!("{} has no method `{m}`", self.tn(bt)),
                        )
                    };
                    self.err(id, e.pos, msg, None);
                }
                return (Ty::Err, Val::Runtime);
            }
        };
        let Some(&id) = self.types[tid as usize].methods.get(m) else {
            let t = &self.types[tid as usize];
            let names: Vec<&str> = t.methods.keys().copied().collect();
            let hint = closest(m, names.into_iter()).map(|c| format!("did you mean {c}?"));
            let msg = format!("`{}` has no method `{m}`", self.type_text(tid, false));
            self.err("R4.no_method", e.pos, msg, hint);
            return (Ty::Err, Val::Runtime);
        };
        let mut changeable = Vec::new();
        let changes_self = self.fns[id].decl.mut_self.is_some();
        if changes_self {
            // the receiver is changed
            if let Some(slot) = self.root_slot(base) {
                if let Some(cur) = self.cur {
                    self.facts[cur].deps.push((id, Slot::SelfSlot, slot));
                }
            }
        }
        if changes_self {
            match self.root_of(base) {
                Some((root, false)) if is_place(base) => {
                    self.lit_changed(&root, e.pos);
                    self.call_changes
                        .entry((e.pos.offset, e.end))
                        .or_default()
                        .push((root, e.pos));
                    changeable.push(base);
                }
                Some((root, true)) if is_place(base) => {
                    let msg = format!("cannot change const `{root}`");
                    let hint = format!("`{}` changes self", self.fn_name(id));
                    self.err("R4.change_const", base.pos, msg, Some(hint));
                }
                _ => {
                    let msg = format!("`{}` changes self and needs a variable", self.fn_name(id));
                    let hint = "store the value in a variable first".to_string();
                    self.err("R7.changes_self_needs_var", e.pos, msg, Some(hint));
                }
            }
        }
        let ret = self.fns[id].ret;
        if !self.args(e, id, args, changeable) {
            return (Ty::Err, Val::Runtime);
        }
        self.effect_in_default(e, Some(id));
        self.last_callee = Some(id);
        (ret, Val::Runtime)
    }

    /// Notes that the call `e`, whose changes are known, returns `ret`.
    pub(super) fn answers_with(&mut self, e: &Expr, ret: Ty) {
        let gives = !self.no_value(ret);
        let changes = self.call_changes.get(&(e.pos.offset, e.end));
        for (root, pos) in changes.into_iter().flatten() {
            let own = self.local(root).map(|l| l.pos.offset);
            if own.is_some_and(|at| self.variables.contains(&at)) {
                self.answers.insert(pos.offset, gives);
            }
        }
    }

    /// `a.wrap_add(b)`, `wrap_sub`, `wrap_mul` on an integer: modulo 2^width, operands typed as
    /// for `+` (R8, R29). Two literals take the type of the place, else `int`.
    fn wrap_call(
        &mut self,
        e: &'a Expr,
        base: &'a Expr,
        (lt, lv): (Ty, Val),
        m: &'a str,
        args: &'a [Expr],
        place: Ty,
    ) -> (Ty, Val) {
        let [arg] = args else {
            for a in args {
                self.rvalue(a);
            }
            let msg = format!("`{m}` takes 1 argument, found {}", args.len());
            self.err("R8.arg_count", e.pos, msg, None);
            return (Ty::Err, Val::Runtime);
        };
        let (rt, rv) = self.expr(arg);
        let (mut l, mut r) = ((lt, lv), (rt, rv));
        if lt == Ty::IntLit && rt == Ty::IntLit {
            let want = self.peeled(place);
            let want = if want.is_int() { want } else { Ty::Int };
            l = self.adopt(want, lt, lv, base);
            r = self.adopt(want, rt, rv, arg);
        }
        let at = base.end + self.src[self.off(base.end)..].find(m).unwrap_or(0) as u32;
        let opos = self.pos_at(at);
        let res = self.arith(m, m, (base, l.0, l.1), (arg, r.0, r.1), opos);
        self.last_callee = None;
        self.last_effect = Some(false);
        res
    }

    /// `{x:spec}`, a removed format (§1.4): `S1.format_spec` at `:`, with the methods as hint
    /// and fix where they give the same text.
    fn format_spec(&mut self, x: &Expr, t: Ty, f: &Fmt) {
        if t == Ty::Err {
            return; // the value has its own error; one cause, one message
        }
        let msg = format!(
            "`{{{}:{}}}` has a format after the `:`, which does not exist",
            f.expr, f.spec
        );
        let d = Diag::new("S1.format_spec", f.pos, msg);
        let Some(calls) = format_methods(&f.spec, t) else {
            let hint = "format with methods: x.fixed(2), n.pad(3, '0'), s.pad_left(8); \
                        put other values in a str variable first";
            self.diags.push(d.hint(hint));
            return;
        };
        let recv = match x.kind {
            ExprKind::Ident(_)
            | ExprKind::SelfRef
            | ExprKind::Call(..)
            | ExprKind::Field(..)
            | ExprKind::Index(..)
            | ExprKind::Paren(_) => f.expr.clone(),
            _ => format!("({})", f.expr),
        };
        let text = format!("{recv}{calls}");
        self.diags
            .push(d.hint(format!("{{{text}}}")).fix(f.from, f.to, text));
    }

    /// A field default calls only functions without effect (R5).
    fn effect_in_default(&mut self, e: &Expr, id: Option<usize>) {
        if !self.in_default {
            return;
        }
        let effect = match (id, &self.derived) {
            (None, _) => true, // print
            (Some(id), Some(d)) => d[id].effect,
            (Some(_), None) => false,
        };
        if effect {
            let msg = format!(
                "this field default calls `{}`, which has an effect",
                flat(self.text(e))
            );
            let hint =
                "give the field a constant or no default, and set it where the struct is built";
            self.err("R5.default_effect", e.pos, msg, Some(hint.into()));
        }
    }

    /// Arguments of a call to function `id` (R6, R8); `changeable` holds places that
    /// already go into the call changeable (a receiver).
    fn args(
        &mut self,
        e: &'a Expr,
        id: usize,
        args: &'a [Expr],
        changeable: Vec<&'a Expr>,
    ) -> bool {
        let name = self.fn_name(id);
        let ps = self.fns[id].params.iter();
        let ps: Vec<_> = ps.map(|p| (p.ty, p.is_mut, p.name.to_string())).collect();
        let decl = self.fns[id].decl;
        let Some(map) = self.named_args(e, &name, decl, args, &ps) else {
            return false;
        };
        self.args_map(e, &name, ps, Some(id), map, changeable)
    }

    /// The arguments of a call to `f`, by position (R25): `(parameter index, argument)`, or
    /// `None` after an error. A `name: value` argument, or leaving out parameters that still
    /// have defaults, is one `R25.named_argument` for the call; its fix is the positional list
    /// in declaration order, with a default's text for a parameter left out.
    fn named_args(
        &mut self,
        e: &'a Expr,
        name: &str,
        f: &'a Func,
        args: &'a [Expr],
        tys: &[(Ty, bool, String)],
    ) -> Option<Vec<(usize, &'a Expr)>> {
        let ps = &f.params;
        let n = ps.len();
        let named = |a: &Expr| matches!(a.kind, ExprKind::Named(..));
        let positional = !args.iter().any(named);
        let slot = tys.get(args.len()).map(|t| t.0);
        let types: Vec<Ty> = tys.iter().map(|t| t.0).collect();
        let is_param =
            |a: &Expr| matches!(&a.kind, ExprKind::Named(n, _) if ps.iter().any(|p| p.name == *n));
        if !args.iter().any(is_param) && self.literal_without_types(Ty::Err, name, &types, args) {
            return None;
        }
        if positional && (args.len() == n || self.block_fills(args.len(), n, slot)) {
            return Some(args.iter().enumerate().collect());
        }
        let left_out = args.len() < n && ps[args.len()..].iter().all(|p| p.default.is_some());
        if positional && !left_out {
            let s = if n == 1 { "" } else { "s" };
            let msg = format!("`{name}` takes {n} argument{s}, found {}", args.len());
            self.err("R8.arg_count", e.pos, msg, None);
            return None;
        }
        // the removed forms: the values in declaration order, if each one is clear
        let npos = args.iter().take_while(|a| !named(a)).count();
        let mut vals: Vec<Option<&str>> = vec![None; n];
        let mut clear = npos <= n;
        for (k, a) in args.iter().take(npos.min(n)).enumerate() {
            vals[k] = Some(self.text(a));
        }
        for a in &args[npos..] {
            let ExprKind::Named(nm, v) = &a.kind else {
                clear = false;
                continue;
            };
            match ps.iter().position(|p| p.name == *nm) {
                Some(k) if vals[k].is_none() => vals[k] = Some(self.text(v)),
                _ => clear = false,
            }
        }
        let list: Option<Vec<&str>> = (ps.iter().zip(&vals))
            .map(|(p, v)| v.or_else(|| p.default.as_ref().map(|d| self.text(d))))
            .collect();
        let at = args.iter().find(|a| named(a)).map_or(e.pos, |a| a.pos);
        let msg = match args.iter().find(|a| named(a)) {
            Some(a) => by_name(&format!("`{name}`"), a),
            None => format!(
                "this call of `{name}` leaves out an argument, but default values do not exist"
            ),
        };
        let d = Diag::new("R25.named_argument", at, msg);
        let d = match list.filter(|_| clear) {
            Some(list) => {
                let list = list.join(", ");
                let (from, to) = match (args.first(), args.last()) {
                    (Some(a), Some(b)) => (a.pos.offset, b.end),
                    _ => (e.end - 1, e.end - 1),
                };
                let head = self.span(e.pos.offset, from).trim_end();
                let d = d.hint(format!("{head}{list})"));
                // rewriting the list would lose comments and line breaks between the arguments
                let between = self.span(from, to);
                if between.contains('\n') || between.contains("//") {
                    d
                } else {
                    d.fix(from, to, list)
                }
            }
            None => d.hint("for options take a struct with field defaults"),
        };
        self.named_calls.insert(self.off(f.pos.offset) as u32);
        self.diags.push(d);
        None
    }

    /// Arguments for parameters `(type, mut, name)`; `callee` is the function, or `None` for a
    /// function-typed parameter, whose `mut` counts as a change (R26).
    pub(super) fn args_to(
        &mut self,
        e: &'a Expr,
        name: &str,
        params: Vec<(Ty, bool, String)>,
        callee: Option<usize>,
        args: &'a [Expr],
        changeable: Vec<&'a Expr>,
    ) -> bool {
        if let Some(a) = args.iter().find(|a| matches!(a.kind, ExprKind::Named(..))) {
            // a function value has no parameter names: the call without them
            let vals: Vec<&str> = (args.iter())
                .map(|a| match &a.kind {
                    ExprKind::Named(_, v) => self.text(v),
                    _ => self.text(a),
                })
                .collect();
            let head = self.span(e.pos.offset, args[0].pos.offset).trim_end();
            let hint = format!("{head}{})", vals.join(", "));
            self.err(
                "R25.named_argument",
                a.pos,
                by_name(&format!("`{name}`"), a),
                Some(hint),
            );
            return false;
        }
        let n = params.len();
        if args.len() != n && !self.block_fills(args.len(), n, params.last().map(|p| p.0)) {
            let s = if n == 1 { "" } else { "s" };
            let msg = format!("`{name}` takes {n} argument{s}, found {}", args.len());
            self.err("R8.arg_count", e.pos, msg, None);
            return false;
        }
        let map = args.iter().enumerate().collect();
        self.args_map(e, name, params, callee, map, changeable)
    }

    fn args_map(
        &mut self,
        e: &'a Expr,
        name: &str,
        params: Vec<(Ty, bool, String)>,
        callee: Option<usize>,
        args: Vec<(usize, &'a Expr)>,
        mut changeable: Vec<&'a Expr>,
    ) -> bool {
        if let (Some(cur), Some(id)) = (self.cur, callee) {
            self.facts[cur].calls.push(id);
        }
        for (j, a) in args {
            let (pt, pmut) = (params[j].0, params[j].1);
            let pname = params[j].2.as_str();
            match (&a.kind, pmut) {
                (ExprKind::Mut(inner), false) => {
                    let msg = format!("`{name}` takes `{pname}` without mut");
                    let hint = format!(
                        "{}{}{}",
                        self.span(e.pos.offset, a.pos.offset),
                        self.text(inner),
                        self.span(a.end, e.end)
                    );
                    let d = Diag::new("R6.mut_extra", a.pos, msg).hint(hint).fix(
                        a.pos.offset,
                        inner.pos.offset,
                        "",
                    );
                    self.diags.push(d);
                    self.at_place(pt, inner, None);
                }
                (ExprKind::Mut(inner), true) => {
                    if !is_place(inner) {
                        let msg = format!(
                            "`{}` is not a variable, field or element, so it cannot be passed as mut",
                            flat(self.text(inner))
                        );
                        let hint = "store the value in a variable first and pass that".to_string();
                        self.err("R6.mut_not_place", a.pos, msg, Some(hint));
                        continue;
                    }
                    if let Some((root, true)) = self.root_of(inner) {
                        let msg = format!("cannot pass const `{root}` as mut");
                        self.err("R4.pass_const_mut", inner.pos, msg, None);
                        continue;
                    }
                    let (t, _) = self.expr(inner);
                    if self.str_char_passed_mut(inner) {
                        continue;
                    }
                    if self.map_entry(inner) {
                        self.map_place_error(inner);
                        continue;
                    }
                    // a `mut` argument is a place: no other value can be written there
                    self.expect_or(None, pt, t, inner);
                    let changes = match callee {
                        Some(id) => {
                            if let (Some(cur), Some(slot)) = (self.cur, self.root_slot(inner)) {
                                self.facts[cur].deps.push((id, Slot::Param(j), slot));
                            }
                            self.derived.as_ref().is_some_and(|d| d[id].changes[j])
                        }
                        None => {
                            self.changed(inner);
                            true
                        }
                    };
                    if changes {
                        if let Some((root, _)) = self.root_of(inner) {
                            self.lit_changed(&root, a.pos);
                            self.call_changes
                                .entry((e.pos.offset, e.end))
                                .or_default()
                                .push((root, a.pos));
                        }
                    }
                    if let Some(other) = changeable.iter().find(|o| overlap(o, inner)) {
                        let root = self.root_of(other).map(|r| r.0).unwrap_or_default();
                        let msg = format!("`{root}` goes into this call changeable twice");
                        let hint = match (&other.kind, &inner.kind) {
                            (ExprKind::Index(b, ..), ExprKind::Index(..)) => {
                                format!("to swap two elements use {}.swap(i, j)", self.text(b))
                            }
                            _ => "pass it changeable only once".to_string(),
                        };
                        self.err("R6.mut_twice", a.pos, msg, Some(hint));
                    } else {
                        changeable.push(inner);
                    }
                }
                (_, true) => {
                    let what = if pname.starts_with("argument ") {
                        pname.to_string()
                    } else {
                        format!("`{pname}`")
                    };
                    let msg = format!("`{name}` changes its {what}; pass it as mut");
                    let hint = format!(
                        "{}mut {}",
                        self.span(e.pos.offset, a.pos.offset),
                        self.span(a.pos.offset, e.end)
                    );
                    let d = Diag::new("R6.mut_missing", a.pos, msg).hint(hint).fix(
                        a.pos.offset,
                        a.pos.offset,
                        "mut ",
                    );
                    self.diags.push(d);
                    self.at_place(pt, a, None);
                }
                (_, false) => {
                    self.arg_value(e, pt, a);
                }
            }
        }
        if let Some(id) = callee {
            self.answers_with(e, self.fns[id].ret);
        }
        true
    }
}

/// Part 2b: results, optionals, `try`, `??` and tests (R12, R13, R18, R28).
impl<'a> Checker<'a> {
    /// A compile-time value of a compound type is only "known", never an `int`.
    fn mask(&self, ty: Ty, v: Val) -> Val {
        match (ty, v) {
            (Ty::Opt(_) | Ty::Res(_), Val::Int(_) | Val::Float(_)) => Val::Known,
            _ => v,
        }
    }

    /// `e` where a value of type `want` is expected (R8, R31). `none`, `err(…)` and
    /// `some(…)` take their type from this place (R12). `decl` is the name of the
    /// variable being declared, for the hint. Returns the type found and its value.
    fn at_place(&mut self, want: Ty, e: &'a Expr, decl: Option<&str>) -> (Ty, Val) {
        self.at_site(want, e, decl.map_or(Site::Value, Site::Decl))
    }

    /// `at_place`, told where the value stands for the hint of a misplaced one.
    fn at_site(&mut self, want: Ty, e: &'a Expr, site: Site) -> (Ty, Val) {
        let decl = site.decl();
        if matches!(site, Site::Compare) {
            self.keep_some(e, true);
        }
        if want == Ty::Err {
            // the type of the place was reported; an empty literal needs no second message
            let empty = match &e.kind {
                ExprKind::ListLit(v) => v.is_empty(),
                ExprKind::MapLit(v) => v.is_empty(),
                _ => false,
            };
            if empty {
                return (Ty::Err, Val::Runtime);
            }
        }
        if let Some(r) = self.variant_at(want, e) {
            self.exprs.insert((e.pos.offset, e.end), r.0);
            return r;
        }
        let r = match &e.kind {
            ExprKind::Paren(x) if !matches!(x.kind, ExprKind::Missing) => {
                self.at_site(want, x, site)
            }
            ExprKind::NoneVal => {
                self.uses_2b = true;
                self.note_none(site);
                match want {
                    Ty::Opt(_) | Ty::Err => (want, Val::Known),
                    // `?T!E`: `none` is a `?T` that is not an error
                    Ty::Res(i) if matches!(self.ress[i as usize].0, Ty::Opt(_)) => {
                        (want, Val::Known)
                    }
                    _ => {
                        let hint = self.none_hint(want, site);
                        self.wrong_place(want, "none", e, hint);
                        self.wait_for_all(site, e, want, None);
                        (Ty::Err, Val::Runtime)
                    }
                }
            }
            ExprKind::ErrVal(x) => {
                self.uses_2b = true;
                match want {
                    Ty::Res(i) => {
                        let et = self.ress[i as usize].1;
                        self.keep_some(x, false);
                        let (_, v) = self.at_place(et, x, None);
                        self.note_error(site, et);
                        (want, if v == Val::Runtime { v } else { Val::Known })
                    }
                    Ty::Err => {
                        self.rvalue(x);
                        (Ty::Err, Val::Runtime)
                    }
                    _ => {
                        let (et, _) = self.rvalue(x);
                        let hint = self.err_hint(want, et, site);
                        self.wrong_place(want, "err(…)", e, hint);
                        self.wait_for_all(site, e, want, Some(et));
                        (Ty::Err, Val::Runtime)
                    }
                }
            }
            ExprKind::SomeVal(x) => {
                if decl.is_some() {
                    self.note_none(site); // needs the `?` as `none` does
                }
                let (t, v) = self.some_val(e, x, Some(want), None);
                if t != Ty::Err && !self.fits_place(want, t) && want != Ty::Err {
                    let unwrapped = matches!(want, Ty::Func(_)) && self.inner(t) == Some(want);
                    let hint = decl
                        .map(|n| format!("declare it as {} {n}", self.code_ty(t)))
                        .or_else(|| unwrapped.then(|| self.unwrap_hint(x)));
                    self.wrong_place(want, &self.tn(t), e, hint);
                    if let (Some(_), Some(ok)) = (decl, self.inner(t)) {
                        self.wait_for_all(site, e, ok, None);
                    }
                    (Ty::Err, Val::Runtime)
                } else {
                    self.note_some(want, e, x);
                    (t, v)
                }
            }
            ExprKind::IfExpr(branches, last) if !matches!(want, Ty::Err | Ty::Void) => {
                self.typed(e, |c| c.if_expr(e, branches, last, Some((want, site))))
            }
            ExprKind::SwitchExpr(s) if !matches!(want, Ty::Err | Ty::Void) => {
                self.typed(e, |c| c.switch_value(e, s, Some((want, site))))
            }
            _ => {
                let target = self.peeled(want);
                let lit_float = target == Ty::Num(Num::F64) && lit_only(e);
                let saved = std::mem::replace(&mut self.lit_float, lit_float);
                self.place_ty = target;
                let (t, v) = self.expr(e);
                self.lit_float = saved;
                self.settle(want, t, v, e)
            }
        };
        if !matches!(site, Site::Compare) {
            self.note_full_name(want, e);
        }
        self.exprs.insert((e.pos.offset, e.end), r.0);
        r
    }

    fn wrong_place(&mut self, want: Ty, found: &str, e: &Expr, hint: Option<String>) {
        if want != Ty::Err {
            let msg = format!("expected {}, found {found}", self.tn(want));
            self.err("R8.type_mismatch", e.pos, msg, hint);
        }
    }

    /// `some(x)`; at a place `?T` the value `x` has that place's `T`.
    fn some_val(
        &mut self,
        e: &'a Expr,
        x: &'a Expr,
        want: Option<Ty>,
        _decl: Option<&str>,
    ) -> (Ty, Val) {
        self.uses_2b = true;
        let want_opt = match want {
            Some(Ty::Res(i)) => Some(self.ress[i as usize].0),
            w => w,
        };
        let inner_want = match want_opt {
            Some(Ty::Opt(i)) => Some(self.opts[i as usize]),
            _ => None,
        };
        let (xt, xv) = match (&x.kind, inner_want) {
            (ExprKind::NoneVal | ExprKind::ErrVal(_) | ExprKind::SomeVal(_), Some(w)) => {
                self.at_place(w, x, None)
            }
            _ => match inner_want.and_then(|w| self.variant_at(w, x)) {
                Some(found) => found,
                None => {
                    let (t, v) = self.expr(x);
                    if let Some(w) = inner_want {
                        self.note_full_name(w, x);
                    }
                    self.finish(t, v, x, inner_want)
                }
            },
        };
        if xt == Ty::Void && inner_want.is_none() {
            self.void_value(x, "to put into `some`");
            return (Ty::Err, Val::Runtime);
        }
        // in an instance (R27) `x` may be optional because its type parameter is
        if matches!(xt, Ty::Opt(_)) && !self.in_copy(e) {
            let msg = format!("`some` needs a plain value, found {}", self.tn(xt));
            let hint = format!("use {} directly", self.text(x));
            self.err("R12.some_plain", e.pos, msg, Some(hint));
            return (Ty::Err, Val::Runtime);
        }
        let known = if xv == Val::Runtime { xv } else { Val::Known };
        match inner_want {
            Some(w) => {
                self.expect(w, xt, x);
                (want.unwrap_or(Ty::Err), known)
            }
            None => (self.opt(xt), known),
        }
    }

    /// The `?T` or `T!E` in `try x` and `x ?? y`, where its `T` stands at `place`: the place
    /// tells the type parameters of a generic call as it would for the call alone (R27).
    fn operand(&mut self, x: &'a Expr, around: Option<&Expr>, place: Ty) -> Ty {
        self.note_opened(x, around);
        // behind the `:` of a `void!E` function stands a statement, which has no place
        self.place_ty = if place == Ty::Void { Ty::Err } else { place };
        self.rvalue(x).0
    }

    fn note_opened(&mut self, x: &Expr, around: Option<&Expr>) {
        let x = x.without_parens();
        let around = around.map(|e| (e.pos.offset, e.end));
        self.opened.insert((x.pos.offset, x.end), around);
    }

    /// `a ?? b` (R12).
    fn coalesce(&mut self, l: &'a Expr, r: &'a Expr, opos: Pos, place: Ty) -> (Ty, Val) {
        self.uses_2b = true;
        let lt = self.operand(l, None, place);
        let inner = match self.inner(lt) {
            Some(t) if t != Ty::Void => t,
            _ if lt == Ty::Err => {
                self.rvalue(r);
                return (Ty::Err, Val::Runtime);
            }
            _ => {
                let msg = format!("`??` needs a ?T or T!E on the left, found {}", self.tn(lt));
                let hint = "remove the ?? and its default".to_string();
                self.err("R12.coalesce_left", opos, msg, Some(hint));
                self.rvalue(r);
                return (Ty::Err, Val::Runtime);
            }
        };
        self.keep_some(r, false);
        self.at_place(inner, r, None);
        (inner, Val::Runtime)
    }

    fn equality_hint(
        &self,
        op: &str,
        (l, lt): (&Expr, Ty),
        (r, rt): (&Expr, Ty),
    ) -> Option<String> {
        // `some` takes no `?T`: a `??T` is opened and its value compared
        let in_switch = |other: &Expr| {
            let (n, other) = (self.unused_name("n"), self.text(other));
            Some(format!(
                "use switch: in case some({n}), compare {n} with {other}"
            ))
        };
        match (lt, rt) {
            (Ty::Opt(_), Ty::Opt(_)) if self.inner(lt) == Some(rt) => in_switch(r),
            (Ty::Opt(_), Ty::Opt(_)) if self.inner(rt) == Some(lt) => in_switch(l),
            (Ty::Opt(_), t) if self.inner(lt) == Some(t) => {
                Some(format!("{} {op} some({})", self.text(l), self.text(r)))
            }
            (t, Ty::Opt(_)) if self.inner(rt) == Some(t) => {
                Some(format!("some({}) {op} {}", self.text(l), self.text(r)))
            }
            (Ty::Res(_), t) if self.inner(lt) == Some(t) => {
                Some(self.result_compare_hint(op, (l, r), r, true))
            }
            (t, Ty::Res(_)) if self.inner(rt) == Some(t) => {
                Some(self.result_compare_hint(op, (l, r), l, false))
            }
            _ => None,
        }
    }

    /// `try x` and `try x or e` (R12, R18).
    fn try_expr(
        &mut self,
        e: &'a Expr,
        x: &'a Expr,
        or: Option<&'a TryOr>,
        place: Ty,
    ) -> (Ty, Val) {
        self.uses_2b = true;
        let xt = self.operand(x, Some(e), place);
        let callee = self.last_callee;
        self.try_with(e, xt, callee, or)
    }

    /// The `or` part of `try x or …` for a function whose error type is `f` (R12): a
    /// value of type `f`, or the short form `F.V` of a variant that holds exactly the
    /// cause of a `T!E`.
    fn try_or(&mut self, o: &'a TryOr, xt: Ty, f: Ty) {
        let cause = match xt {
            Ty::Res(i) => Some(self.ress[i as usize].1),
            _ => None,
        };
        if let Some((at, name)) = &o.bind {
            self.or_err_bind(*at, name, &o.alt);
            return;
        }
        if let (Some(c), Some((eid, name))) = (cause, self.cause_variant(f, &o.alt)) {
            self.note_full_name(f, &o.alt);
            if Ty::Named(eid) == f {
                let Kind::Enum(vs) = &self.types[eid as usize].kind else {
                    return;
                };
                if let Some(v) = vs
                    .iter()
                    .find(|v| v.name == name)
                    .filter(|v| !v.fields.is_empty())
                {
                    let full = format!("{}.{name}", self.said(eid));
                    let (id, msg) = match v.fields[..] {
                        [(t, _)] if t == c => return,
                        [(t, _)] => (
                            "R8.alt_holds",
                            format!(
                                "`{full}` holds {}, but the cause is {}",
                                self.tn(t),
                                self.tn(c)
                            ),
                        ),
                        _ => (
                            "R8.alt_values",
                            format!(
                                "`{full}` has {} values, but the cause is one",
                                v.fields.len()
                            ),
                        ),
                    };
                    let hint = "handle the error with switch: case ok(…): … case err(…): …";
                    self.err(id, o.alt.pos, msg, Some(hint.into()));
                    return;
                }
            }
        }
        self.keep_some(&o.alt, false);
        self.at_place(f, &o.alt, None);
    }

    /// The removed `or err(E e): w` (R12) at `err`. Only `w` = `F.V(e)`, a variant constructor
    /// with the bound name as its one argument, is the short form `or F.V`: hint and fix. A
    /// method or function call (`w.make(e)`, `wrap(e)`) is not; then the hint is `switch`.
    /// `w` is not checked further: its names come from the removed binding.
    fn or_err_bind(&mut self, at: Pos, name: &str, alt: &'a Expr) {
        let d = Diag::new("R12.or_err_bind", at, "`or err(…): …` does not exist");
        let ctor = match &alt.kind {
            ExprKind::Call(f, args) if matches!(&args[..], [Expr { kind: ExprKind::Ident(n), .. }] if n == name) =>
            {
                let variant = self.short_variant(f).is_some_and(|(eid, v)| {
                    matches!(&self.types[eid as usize].kind, Kind::Enum(vs) if vs.iter().any(|x| x.name == v))
                });
                variant.then_some(f)
            }
            _ => None,
        };
        let d = match ctor {
            Some(f) => {
                let text = self.text(f);
                d.hint(format!("or {text}")).fix(at.offset, alt.end, text)
            }
            None => d.hint("handle the error with switch: case ok(…): … case err(…): …"),
        };
        self.diags.push(d);
    }

    /// `E.V` written without parentheses: the enum and the variant name.
    fn short_variant(&self, alt: &'a Expr) -> Option<(u32, &'a str)> {
        match &alt.kind {
            ExprKind::Field(base, name) => Some((self.enum_of(base)?, name.as_str())),
            _ => None,
        }
    }

    /// The rules of `try` for a value of type `xt`: the expression `try x`, or the
    /// elements of `for T x in try xs` (`e` is the `try` expression, for positions).
    fn try_with(
        &mut self,
        e: &'a Expr,
        xt: Ty,
        callee: Option<usize>,
        or: Option<&'a TryOr>,
    ) -> (Ty, Val) {
        let Some(value) = self.inner(xt) else {
            if xt != Ty::Err {
                let msg = format!(
                    "`try` needs a result of type T!E or ?T, found {}",
                    self.tn(xt)
                );
                self.err("R12.try_operand", e.pos, msg, Some("remove try".into()));
            }
            return (Ty::Err, Val::Runtime);
        };
        let ret = match self.around() {
            missing::Around::Test => None,
            missing::Around::Returns(Ty::Err) => return (Ty::Err, Val::Runtime),
            missing::Around::Returns(r) => Some(r),
            missing::Around::Nowhere => {
                let msg = "`try` hands a failure to the caller of a function, but this one is outside a function";
                self.err("R12.try_needs_result_fn", e.pos, msg, None);
                return (Ty::Err, Val::Runtime);
            }
        };
        if or.is_none() && self.try_fit(xt) == missing::Try::Plain {
            return (value, Val::Runtime);
        }
        let Some(ret) = ret else {
            // in a test any failure ends the test; there is no error type to translate to
            if let Some(o) = or {
                let msg = "`or` changes the error for the caller, but a test has none";
                self.err(
                    "R12.or_needs_result_fn",
                    o.pos,
                    msg,
                    Some("remove the or part".into()),
                );
                return (Ty::Err, Val::Runtime);
            }
            return (value, Val::Runtime);
        };
        let from = match xt {
            Ty::Res(i) => self.tn(self.ress[i as usize].1),
            _ => "none".to_string(),
        };
        match ret {
            Ty::Res(i) => {
                let f = self.ress[i as usize].1;
                match or {
                    Some(o) => {
                        self.try_or(o, xt, f);
                        self.last_callee = callee;
                    }
                    None => {
                        let msg = format!(
                            "`try` gives {from}, but the function returns {}",
                            self.tn(ret)
                        );
                        let cause = match xt {
                            Ty::Res(i) => Some(self.ress[i as usize].1),
                            _ => None,
                        };
                        let hint = self.translate_hint(self.text(e), cause, f);
                        self.err("R12.try_error_mismatch", e.pos, msg, Some(hint));
                        return (Ty::Err, Val::Runtime);
                    }
                }
            }
            Ty::Opt(i) => {
                if let Some(o) = or {
                    let msg = format!(
                        "`or` changes the error for the caller, but this function returns {}, without an error",
                        self.tn(ret)
                    );
                    let hint = match self.opts[i as usize] {
                        // no second `!` can be written
                        t @ Ty::Res(_) => {
                            format!("remove the or part, or return {}", self.code_ty(t))
                        }
                        Ty::Func(_) => "remove the or part".to_string(),
                        t => format!("remove the or part, or return {}!F", self.code_ty(t)),
                    };
                    self.err("R12.or_needs_result_fn", o.pos, msg, Some(hint));
                    return (Ty::Err, Val::Runtime);
                }
                if matches!(xt, Ty::Res(_)) {
                    let msg = format!(
                        "`try` gives {from}, but the function returns {}",
                        self.tn(ret)
                    );
                    let hint = "handle the error with ?? or switch".to_string();
                    self.err("R12.try_error_mismatch", e.pos, msg, Some(hint));
                    return (Ty::Err, Val::Runtime);
                }
            }
            _ => {
                let want = match xt {
                    Ty::Res(i) => self.result_of(ret, self.ress[i as usize].1),
                    // ?void does not exist
                    _ => (ret != Ty::Void).then(|| self.optional(ret)),
                };
                let gives = match ret {
                    Ty::Void => "nothing".to_string(),
                    ret => self.tn(ret),
                };
                let msg = format!(
                    "`try` hands a failure to the caller, but this function returns {gives}"
                );
                let hint = match want {
                    Some(want) => {
                        format!("change the return type to {want}, or use ?? or switch")
                    }
                    None => "use ?? or switch".to_string(),
                };
                self.err("R12.try_needs_result_fn", e.pos, msg, Some(hint));
                return (Ty::Err, Val::Runtime);
            }
        }
        (value, Val::Runtime)
    }

    fn outside_test(&self, name: &str) -> String {
        match self.cur {
            Some(id) => format!(
                "`{name}` is used in `{}`, but works only inside a test",
                self.fns[id].decl.name
            ),
            None => format!("`{name}` works only inside a test"),
        }
    }

    /// `expect_panic("text", void() { … })`: only in a test; the text is a plain, non-empty
    /// literal and the second argument a function without parameters and result (R18).
    fn expect_panic(&mut self, e: &'a Expr, f: &'a Expr, args: &'a [Expr]) -> (Ty, Val) {
        if !self.in_test {
            let hint = "in a program assert(cond) aborts".to_string();
            let msg = self.outside_test("expect_panic");
            self.err("R18.expect_panic_outside_test", f.pos, msg, Some(hint));
            return (Ty::Err, Val::Runtime);
        }
        let block = self.func_ty(Ty::Void, Vec::new());
        if args.len() != 2 && !self.block_fills(args.len(), 2, Some(block)) {
            let msg = format!("`expect_panic` takes 2 arguments, found {}", args.len());
            self.err("R8.arg_count", e.pos, msg, None);
            return (Ty::Void, Val::Runtime);
        }
        // `Some(true)`: a literal without text; `None`: not a plain literal
        let empty = match &args[0].kind {
            ExprKind::Str(segs) => segs.iter().try_fold(true, |all, s| match s {
                StrSeg::Lit(t) => Some(all && t.is_empty()),
                _ => None,
            }),
            _ => None,
        };
        match empty {
            Some(false) => {}
            Some(true) => {
                let hint = "give the part of the panic message to look for".to_string();
                let msg = "the text for expect_panic is empty";
                self.err("R18.panics_needs_text", args[0].pos, msg, Some(hint));
            }
            None => {
                let msg = format!(
                    "`{}` is not a fixed string, but expect_panic needs its text written out",
                    flat(self.text(&args[0]))
                );
                let hint = "write the text in quotes, without {…}";
                self.err("R18.expect_panic_text", args[0].pos, msg, Some(hint.into()));
            }
        }
        if let Some(lit) = args.get(1) {
            self.arg_value(e, block, lit);
        }
        (Ty::Void, Val::Runtime)
    }

    /// A `test` block (R18).
    fn test(&mut self, t: &'a TestDecl) {
        self.uses_2b = true;
        match self.tests.iter().find(|(n, _)| *n == t.name) {
            Some(&(_, first)) => {
                let msg = format!("test \"{}\" is declared twice", t.name);
                let hint = format!("first declared at {}", self.at(first));
                self.err("R18.test_twice", t.name_pos, msg, Some(hint));
            }
            None => self.tests.push((&t.name, t.name_pos)),
        }
        self.in_test = true;
        self.fn_locals.clear();
        let before = self.diags.len();
        self.block(&t.body);
        if self.derived.is_some() && self.diags.len() == before {
            self.moves.extend(live::moves(
                &t.body,
                &self.call_changes,
                &self.tried_once,
                &[],
            ));
            for (place, pos) in self.lost_in(&t.body, &[]) {
                if self
                    .fn_locals
                    .contains(place.split('.').next().unwrap_or(""))
                {
                    let msg = format!("`{place}` is changed but never read afterwards");
                    let hint = self
                        .lost_hints
                        .get(&pos.offset)
                        .cloned()
                        .unwrap_or_else(|| "use the value, or remove the change".to_string());
                    self.err("R6.dead_change", pos, msg, Some(hint));
                }
            }
        }
        self.in_test = false;
    }
}

/// The block after a call, which the parser reads as a last argument.
fn is_block(e: &Expr) -> bool {
    matches!(e.kind, ExprKind::BlockAfterCall)
}

fn is_int_op(op: &str) -> bool {
    matches!(
        op,
        "wrap_add" | "wrap_sub" | "wrap_mul" | "&" | "|" | "^" | "<<" | ">>"
    )
}

fn is_place(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Ident(_) | ExprKind::SelfRef => true,
        ExprKind::Field(b, _) | ExprKind::Index(b, _, _) => is_place(b),
        _ => false,
    }
}

/// The path of a place: root, fields, and indexes (`#n` for a constant index, `#?` for
/// one only known at run time).
fn path(e: &Expr) -> Vec<String> {
    match &e.kind {
        ExprKind::Ident(n) => vec![n.clone()],
        ExprKind::SelfRef => vec!["self".into()],
        ExprKind::Field(b, f) => {
            let mut p = path(b);
            p.push(f.clone());
            p
        }
        ExprKind::Index(b, i, _) => {
            let mut p = path(b);
            p.push(match &i.kind {
                ExprKind::Int(n) => format!("#{n}"),
                _ => "#?".into(),
            });
            p
        }
        _ => Vec::new(),
    }
}

/// Two places overlap when one path starts with the other (R6); `xs[0]` and `xs[1]` never
/// do, and two indexes of which one is only known at run time are checked there.
fn overlap(a: &Expr, b: &Expr) -> bool {
    let (pa, pb) = (path(a), path(b));
    let n = pa.len().min(pb.len());
    n > 0
        && pa[..n]
            .iter()
            .zip(&pb[..n])
            .all(|(x, y)| x == y && x != "#?")
}

/// Does every path through the block end in `return`? `complete` holds the
/// switches that cover every value (R8, R10).
fn terminates(b: &Block, complete: &HashSet<u32>) -> bool {
    match b.stmts.last() {
        Some(Stmt::Return(..) | Stmt::Gives(_)) => true,
        Some(Stmt::If {
            branches,
            otherwise: Some(o),
            ..
        }) => branches.iter().all(|(_, b)| terminates(b, complete)) && terminates(o, complete),
        Some(Stmt::Switch {
            cases,
            default,
            pos,
            ..
        }) => {
            complete.contains(&pos.offset)
                && cases.iter().all(|c| terminates(&c.body, complete))
                && default
                    .as_ref()
                    .is_none_or(|(d, _)| terminates(d, complete))
        }
        Some(Stmt::While { cond, body, .. }) => {
            matches!(cond.kind, ExprKind::Bool(true)) && !breaks(body)
        }
        _ => false,
    }
}

/// Does a `break` leave this loop body (not one of an inner loop)?
fn breaks(b: &Block) -> bool {
    b.stmts.iter().any(|s| match s {
        Stmt::Break(_) => true,
        Stmt::If {
            branches,
            otherwise,
            ..
        } => branches.iter().any(|(_, b)| breaks(b)) || otherwise.as_ref().is_some_and(breaks),
        Stmt::Switch { cases, default, .. } => {
            cases.iter().any(|c| breaks(&c.body))
                || default.as_ref().is_some_and(|(d, _)| breaks(d))
        }
        _ => false,
    })
}

/// The candidate with the smallest edit distance, if it is close enough.
pub(crate) fn closest<'b>(
    name: &str,
    candidates: impl Iterator<Item = &'b str>,
) -> Option<&'b str> {
    // short names are too ambiguous: `min` is not `main`
    let limit = match name.chars().count() {
        1 | 2 => 1,
        3 => 0,
        n => (n + 1) / 3,
    };
    candidates
        .filter(|c| *c != name && !c.contains(['[', '$']))
        .map(|c| (distance(&name.to_lowercase(), &c.to_lowercase()), c))
        .filter(|(d, _)| *d <= limit)
        .min()
        .map(|(_, c)| c)
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cur = row[j + 1];
            row[j + 1] = (prev + usize::from(ca != *cb)).min(row[j] + 1).min(cur + 1);
            prev = cur;
        }
    }
    row[b.len()]
}

/// Is `e` an `if` or a `switch` used as a value?
fn is_if_value(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Paren(x) => is_if_value(x),
        _ => matches!(e.kind, ExprKind::IfExpr(..) | ExprKind::SwitchExpr(_)),
    }
}

/// A number expression made of literals only: `7 / 2`, `-(1 + 2)`. At the place of a
/// `f64` it is computed in `f64` (R8).
fn lit_only(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(_) | ExprKind::Float(_) => true,
        ExprKind::Paren(x) | ExprKind::Unary("-", x) => lit_only(x),
        ExprKind::Binary("+" | "-" | "*" | "/" | "%", l, r, _) => lit_only(l) && lit_only(r),
        _ => false,
    }
}

/// A call over several lines as one line: each line break and the indentation after it is
/// one space (R13).
/// The message for the argument `a:` of `call` (R25).
fn by_name(call: &str, a: &Expr) -> String {
    let name = match &a.kind {
        ExprKind::Named(name, _) => name,
        _ => "…",
    };
    format!("{call} cannot take an argument by name (`{name}:`)")
}

pub(crate) fn flat(s: &str) -> String {
    s.split('\n')
        .enumerate()
        .map(|(i, l)| if i == 0 { l } else { l.trim_start() })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The methods that give the text of the removed format `spec` for a value of type `t`
/// (§1.4): `.2f` is `.fixed(2)`; a width pads numbers on the left and text on the right unless
/// `<` or `>` says otherwise, `0` fills an integer with zeros. `None` where no method gives the
/// same text (`g`, a width at an f64 without `.Nf`, other types, unknown formats).
fn format_methods(spec: &str, t: Ty) -> Option<String> {
    let (align, r) = match spec.strip_prefix(['<', '>']) {
        Some(r) => (spec.chars().next(), r),
        None => (None, spec),
    };
    let nd = r.bytes().take_while(u8::is_ascii_digit).count();
    let (w, conv) = r.split_at(nd);
    let (zero, w) = match w.strip_prefix('0') {
        Some(w) => (true, w),
        None => (false, w),
    };
    if w.starts_with('0') {
        return None;
    }
    let width = if w.is_empty() {
        None
    } else {
        Some(w.parse::<u32>().ok()?)
    };
    let mut out = String::new();
    if !conv.is_empty() {
        let d = conv.strip_prefix('.')?.strip_suffix('f')?;
        let n = d
            .parse::<u8>()
            .ok()
            .filter(|&n| n <= 20 && !d.starts_with('+'))?;
        if !t.is_float() {
            return None;
        }
        out = format!(".fixed({n})");
    } else if t.is_float() {
        return None;
    }
    let Some(w) = width else {
        return (!out.is_empty() && align.is_none() && !zero).then_some(out);
    };
    if zero {
        return (t.is_int() && align != Some('<')).then(|| format!(".pad({w}, '0')"));
    }
    let right = align.map_or(t.is_int() || t.is_float(), |a| a == '>');
    if t.is_int() {
        return right.then(|| format!(".pad({w}, ' ')"));
    }
    if t != Ty::Str && out.is_empty() {
        return None;
    }
    let side = if right { "left" } else { "right" };
    Some(format!("{out}.pad_{side}({w})"))
}

/// `ok` or `err` over `?T`, `some` or `none` over `T!E`.
fn of_the_other_form(pat: &Pattern, over: Ty) -> bool {
    let (Pattern::Result { kind, .. } | Pattern::Inside { kind, .. }) = pat else {
        return false;
    };
    match over {
        Ty::Opt(_) => matches!(*kind, "ok" | "err"),
        Ty::Res(_) => matches!(*kind, "some" | "none"),
        _ => false,
    }
}
