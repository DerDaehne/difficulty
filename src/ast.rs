//! Syntax tree of a module. Every node keeps its start position; expressions also
//! keep the byte offset of their end so diagnostics can quote the source.

use crate::diag::Pos;
use crate::lexer::Unit;
use crate::std_text;

#[derive(Debug, Clone, Default)]
pub struct Module {
    pub decls: Vec<Decl>,
    /// The top-level names declared `pub` (R16).
    pub public: std::collections::HashSet<String>,
    /// One for each `extern` block (R17); its functions are among `decls`.
    pub headers: Vec<CHeader>,
    /// The modules whose types the file names without a `use` line (R16).
    pub missing: std::collections::HashSet<String>,
    /// `typedef` and `type Name = T`, which are gone (R2).
    pub second_names: Vec<SecondName>,
}

/// `"math.h"` of an `extern` block (R17).
#[derive(Debug, Clone)]
pub struct CHeader {
    pub name: String,
    pub pos: Pos,
}

#[derive(Debug, Clone)]
pub enum Decl {
    Const(VarDecl),
    Func(Func),
    Struct(StructDecl),
    Enum(EnumDecl),
    Test(TestDecl),
    Use(UseDecl),
}

/// `typedef T Name` or `type Name = T`, which are gone (R2): a second name for the type `T`.
#[derive(Debug, Clone)]
pub struct SecondName {
    pub ty: TypeRef,
    pub ty_end: u32,
    pub name: String,
    /// From `pub` on, if it has one.
    pub start: Pos,
    pub end: u32,
    pub is_pub: bool,
    pub is_typedef: bool,
    pub has_parameters: bool,
}

/// `use std.io`, `use net.http as h` (R16).
#[derive(Debug, Clone)]
pub struct UseDecl {
    /// The parts between the dots, `std` included.
    pub path: Vec<String>,
    /// Position of the first part.
    pub path_pos: Pos,
    /// Position of the last part.
    pub name_pos: Pos,
    pub alias: Option<(String, Pos)>,
    /// Position of the word `use`.
    pub pos: Pos,
    /// Index of the file a module of the program names, set by the loader.
    pub target: Option<usize>,
}

impl UseDecl {
    /// `io` of `use std.io`: a standard module with functions that the compiler provides.
    pub fn std_module(&self) -> Option<&str> {
        self.standard().filter(|m| !std_text::is_whole(m))
    }

    /// `fs` of `use std.fs`: a standard module that is a file, with `target` like one of the
    /// program.
    pub fn std_file(&self) -> Option<&str> {
        self.standard().filter(|m| std_text::is_whole(m))
    }

    fn standard(&self) -> Option<&str> {
        match self.path.as_slice() {
            [first, name] if first == "std" => Some(name),
            _ => None,
        }
    }

    /// The name the file calls the module by, and where it is written.
    pub fn bound(&self) -> (&str, Pos) {
        match &self.alias {
            Some((name, pos)) => (name, *pos),
            None => (self.path.last().map_or("", |p| p), self.name_pos),
        }
    }
}

/// `test "name" { … }` (R18).
#[derive(Debug, Clone)]
pub struct TestDecl {
    pub name: String,
    /// Position of the name string.
    pub name_pos: Pos,
    pub body: Block,
    /// Position of the word `test`.
    pub pos: Pos,
}

/// A written type; `name` is its text without spaces: `int`, `?int`, `int|AgeErr`, `void|E`.
#[derive(Debug, Clone)]
pub struct TypeRef {
    pub name: String,
    pub pos: Pos,
}

/// A parameter, a loop variable or a field of an enum variant.
#[derive(Debug, Clone)]
pub struct Param {
    pub ty: TypeRef,
    pub name: String,
    pub pos: Pos,
    /// Position of `mut` before the type (parameters only).
    pub mut_pos: Option<Pos>,
    /// `= value` after the name (function parameters only, R25).
    pub default: Option<Box<Expr>>,
}

/// A name bound by a `case` pattern (R10): `n`. `int n`, the removed form, is read for the
/// checker to report and for `dif fmt` to rewrite; the type is that of the variant (R2).
#[derive(Debug, Clone)]
pub struct Bind {
    pub ty: Option<TypeRef>,
    pub name: String,
    pub pos: Pos,
}

/// A type parameter `[ordered T]` (R27): the word before the name is its constraint.
#[derive(Debug, Clone)]
pub struct TParam {
    pub name: String,
    pub pos: Pos,
    pub bound: Option<(String, Pos)>,
}

/// Whether a declaration was generated for an instance (R27); `false` for the text of the program
/// and for the copy that stands for a generic declaration itself, whose diagnostics count.
#[derive(Debug, Clone, Copy, Default)]
pub struct Inst {
    pub copy: bool,
}

/// A function, or a method `R T.name(…)` when `recv` names the type.
#[derive(Debug, Clone)]
pub struct Func {
    pub ret: TypeRef,
    pub recv: Option<TypeRef>,
    pub name: String,
    pub pos: Pos,
    /// Position of `mut self` (methods only).
    pub mut_self: Option<Pos>,
    pub params: Vec<Param>,
    pub body: Block,
    /// `[T, ordered U]` after the name (R27).
    pub tparams: Vec<TParam>,
    pub inst: Inst,
    /// The C header that declares a function of an `extern` block (R17); its `body` is empty.
    pub header: Option<String>,
}

#[derive(Debug, Clone)]
pub struct StructDecl {
    pub name: String,
    pub pos: Pos,
    pub fields: Vec<Field>,
    pub tparams: Vec<TParam>,
    /// The name messages use for an instance (`Pair[int, str]`; `name` is its key).
    pub display: Option<String>,
    pub inst: Inst,
}

#[derive(Debug, Clone)]
pub struct Field {
    pub ty: TypeRef,
    pub name: String,
    pub pos: Pos,
    pub default: Option<Expr>,
}

#[derive(Debug, Clone)]
pub struct EnumDecl {
    pub name: String,
    pub pos: Pos,
    pub variants: Vec<Variant>,
    pub tparams: Vec<TParam>,
    pub display: Option<String>,
    pub inst: Inst,
}

#[derive(Debug, Clone)]
pub struct Variant {
    pub name: String,
    pub pos: Pos,
    pub fields: Vec<Param>,
}

#[derive(Debug, Clone)]
pub struct Case<B = Block> {
    pub pats: Vec<Pattern>,
    pub body: B,
    pub pos: Pos,
}

/// `switch` as a value: every case gives one, or leaves with `return`, `break` or `continue`.
#[derive(Debug, Clone)]
pub struct ValueSwitch {
    pub subject: Expr,
    pub cases: Vec<Case<ValueBlock>>,
    pub default: Option<(ValueBlock, Pos)>,
}

impl ValueSwitch {
    pub fn blocks(&self) -> impl Iterator<Item = &ValueBlock> {
        let last = self.default.iter().map(|(b, _)| b);
        self.cases.iter().map(|c| &c.body).chain(last)
    }
}

/// The `or` part of `try`: the position of `or` and the value (R12). `bind` is the removed
/// `err(E e):` before the value, kept for the checker's message: where `err` stands and the name.
#[derive(Debug, Clone)]
pub struct TryOr {
    pub pos: Pos,
    pub alt: Box<Expr>,
    pub bind: Option<(Pos, String)>,
}

#[derive(Debug, Clone)]
pub enum Pattern {
    /// An integer literal, already negated for `-5`.
    Int(i128, Unit, Pos),
    Str(String, Pos),
    Rune(u32, Pos),
    /// A `const` name, or an unqualified variant (an error the checker reports).
    Name(String, Pos),
    /// `E.V`, or `E.V(T a, _)` with bindings (`None` is `_`).
    Variant {
        /// Empty for `V(a, _)`: the enum the switch is over.
        ty: String,
        name: String,
        binds: Option<Vec<Option<Bind>>>,
        pos: Pos,
    },
    /// `ok`, `err`, `some`, `none` with an optional binding: the outer `None` means no
    /// parentheses, `Some(None)` means `(_)`.
    Result {
        kind: &'static str,
        bind: Option<Option<Bind>>,
        pos: Pos,
    },
    /// `ok`, `err` or `some` with a variant of what it holds: `err BadLine(line)`.
    Inside {
        kind: &'static str,
        inner: Box<Pattern>,
        pos: Pos,
    },
}

impl Pattern {
    /// The names it binds.
    pub fn binds(&self) -> Vec<&Bind> {
        match self {
            Pattern::Variant { binds, .. } => binds.iter().flatten().flatten().collect(),
            Pattern::Result { bind, .. } => bind.iter().flatten().collect(),
            Pattern::Inside { inner, .. } => inner.binds(),
            Pattern::Int(..) | Pattern::Str(..) | Pattern::Rune(..) | Pattern::Name(..) => {
                Vec::new()
            }
        }
    }
}

/// May `name` stand for a variant without its enum? In a pattern it always does, so a new name
/// starts with a lower case letter (R10).
pub fn could_be_variant(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
}

/// A branch of `if` as a value: statements, then the value. A branch that ends in
/// `return`, `break` or `continue` never arrives and has no value (R15).
#[derive(Debug, Clone)]
pub struct ValueBlock {
    pub stmts: Vec<Stmt>,
    pub value: Option<Expr>,
    pub pos: Pos,
}

#[derive(Debug, Clone)]
pub struct FieldInit {
    pub name: String,
    pub pos: Pos,
    pub value: Expr,
}

/// `[const] T name = value`. A declaration written in foreign style (`var x = 5`)
/// keeps the type the parser could derive, or `?` when it could not.
#[derive(Debug, Clone)]
pub struct VarDecl {
    pub is_const: bool,
    pub ty: TypeRef,
    pub name: String,
    pub pos: Pos,
    pub value: Expr,
}

#[derive(Debug, Clone)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub pos: Pos,
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Var(VarDecl),
    Assign {
        place: Expr,
        op: &'static str,
        value: Expr,
        pos: Pos,
    },
    If {
        branches: Vec<(Expr, Block)>,
        otherwise: Option<Block>,
        pos: Pos,
    },
    While {
        cond: Expr,
        body: Block,
        pos: Pos,
    },
    /// `for T x in e` has one variable; `for int i, T x in e` has two (index first).
    For {
        vars: Vec<Param>,
        iter: Expr,
        body: Block,
        pos: Pos,
    },
    Switch {
        subject: Expr,
        cases: Vec<Case>,
        default: Option<(Block, Pos)>,
        pos: Pos,
    },
    Break(Pos),
    Continue(Pos),
    Return(Option<Expr>, Pos),
    /// The expression behind a `:` where a value or a call may stand: the value that is returned,
    /// or a call if nothing is returned there.
    Gives(Expr),
    Call(Expr),
    Discard(Expr, Pos),
    /// `defer X`: a `Call` or a `Discard` that runs at the end of the block (R23).
    Defer(Box<Stmt>, Pos),
}

impl Stmt {
    /// The expression of a `Call` or `Discard` without parentheses around it.
    pub fn called(&self) -> Option<&Expr> {
        let (Stmt::Call(e) | Stmt::Discard(e, _)) = self else {
            return None;
        };
        Some(e.without_parens())
    }
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub kind: ExprKind,
    pub pos: Pos,
    pub end: u32,
}

impl Expr {
    pub fn without_parens(&self) -> &Expr {
        let mut inner = self;
        while let ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        inner
    }
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    Int(u128, Unit),
    Float(String),
    /// A rune literal: one code point.
    Rune(u32),
    Bool(bool),
    Str(Vec<StrSeg>),
    Ident(String),
    Unary(&'static str, Box<Expr>),
    /// The last field is the position of the operator.
    Binary(&'static str, Box<Expr>, Box<Expr>, Pos),
    Call(Box<Expr>, Vec<Expr>),
    Index(Box<Expr>, Box<Expr>, Pos),
    Field(Box<Expr>, String),
    Paren(Box<Expr>),
    SelfRef,
    /// `a <= b < c`: comparisons in one direction; each operand is evaluated once and only as
    /// long as the comparisons before it hold. One operator with its position between two operands.
    Chain(Vec<Expr>, Vec<(&'static str, Pos)>),
    /// `T{f: v, …}`; the position of each name is kept for diagnostics.
    StructLit(String, Vec<FieldInit>),
    /// `if c { … } else if … else { … }` as a value.
    IfExpr(Vec<(Expr, ValueBlock)>, Box<ValueBlock>),
    SwitchExpr(Box<ValueSwitch>),
    /// `name: value` as an argument (R25); the position is the name.
    Named(String, Box<Expr>),
    /// `mut place` as an argument (R6).
    Mut(Box<Expr>),
    /// `none`
    NoneVal,
    /// `some(x)`
    SomeVal(Box<Expr>),
    /// `err(e)`
    ErrVal(Box<Expr>),
    /// `ok(x)` or `ok`: only a pattern (R12), kept so the checker can report it.
    OkVal(Option<Box<Expr>>),
    /// `try x`, or `try x or e`.
    Try(Box<Expr>, Option<TryOr>),
    /// `[a, b]`
    ListLit(Vec<Expr>),
    /// `{k: v, …}`
    MapLit(Vec<(Expr, Expr)>),
    /// A function literal (R26).
    FuncLit(Box<FuncLit>),
    /// `max[int]`, `Tree[int]`: a generic name with its type arguments (R27).
    TypeApp(Box<Expr>, Vec<TypeRef>),
    /// Placeholder after an error that was already reported.
    Missing,
    /// A block `{ … }` on the line of a call's `)`, the last of its arguments: the removed
    /// form of a function literal argument (R26). Only its span is kept; the checker reports it.
    BlockAfterCall,
}

/// `R(T x) { … }`. `alt` is the call `Name() { … }` that the same text means when `Name` is a
/// function, not a type: the checker decides by the name.
#[derive(Debug, Clone)]
pub struct FuncLit {
    /// Not written in `T x: value` and `T x { … }`: the place tells it, or else the body.
    pub ret: Option<TypeRef>,
    pub params: Vec<Param>,
    pub body: Block,
    pub alt: Option<Box<Expr>>,
}

#[derive(Debug, Clone)]
pub enum StrSeg {
    Lit(String),
    Expr(Expr),
    /// The removed `{x:spec}` (§1.4), kept for the checker's `S1.format_spec`.
    Fmt(Expr, crate::lexer::Fmt),
}

/// The index expressions in a place (`xs[i].rows[j]`: `i`, `j`), left to right.
pub fn place_indices(place: &Expr) -> Vec<&Expr> {
    match &place.kind {
        ExprKind::Paren(x) | ExprKind::Field(x, _) => place_indices(x),
        ExprKind::Index(b, i, _) => {
            let mut all = place_indices(b);
            all.push(i);
            all
        }
        _ => Vec::new(),
    }
}

/// The variable or the value that the place `e` starts from.
pub fn place_start(e: &Expr) -> &Expr {
    match &e.kind {
        ExprKind::Paren(x) | ExprKind::Field(x, _) | ExprKind::Index(x, ..) => place_start(x),
        _ => e,
    }
}
