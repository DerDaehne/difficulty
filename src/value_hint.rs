//! The value a hint offers for a declaration without one, by its type (R2). The parser leaves a
//! `…` in the hint; `fill` replaces it once every file is read, because the type may be declared
//! further down or in another module.

use std::collections::HashSet;

use crate::ast::{Decl, Field};
use crate::diag::Pos;
use crate::files::C_KEY;
use crate::load::File;
use crate::parser::{grouped, unwrapped};

const UNKNOWN: &str = "…";

/// Deepest chain of typedefs that is followed; a longer one is a cycle.
const MAX_ALIASES: u32 = 32;

/// A hint waiting for its value, found again by the position of its diagnostic.
pub(crate) struct Unfilled {
    pub at: Pos,
    /// The hint up to the value.
    pub before: String,
    /// The type as the AST keys it; of a list written `T x[2][3]`, the element type.
    pub ty: String,
    /// The written lengths of that form, outermost first; empty for a plain declaration.
    pub lengths: Vec<String>,
    /// The struct whose field default this is: a value of it must not build that struct again.
    pub owner: Option<String>,
}

pub(crate) fn fill(files: &mut [File]) {
    for k in 0..files.len() {
        let hints: Vec<(u32, String)> = (files[k].unfilled.iter())
            .map(|u| (u.at.offset, hint(files, k, u)))
            .collect();
        for (offset, text) in hints {
            let waiting = files[k].diags.iter_mut().find(|d| d.pos.offset == offset);
            if let Some(d) = waiting {
                d.hint = Some(text);
            }
        }
    }
}

fn hint(files: &[File], file: usize, u: &Unfilled) -> String {
    let scope = Scope {
        files,
        file,
        prefix: String::new(),
    };
    let mut value = scope.value(&u.ty, 0);
    let own = u.owner.as_deref();
    if own.is_some_and(|owner| scope.builds(&u.ty, owner, &mut HashSet::new())) {
        value = UNKNOWN.to_string();
    }
    if !u.lengths.is_empty() {
        value = repeated(&value, &u.lengths);
    }
    format!("{}{value}", u.before)
}

/// `repeat(repeat(v, 4), 3)` for the lengths `[3][4]`; `[]` where `v` is not known.
fn repeated(element: &str, lengths: &[String]) -> String {
    if element.contains(UNKNOWN) {
        return "[]".to_string();
    }
    let wrap = |value, length: &String| format!("repeat({value}, {length})");
    lengths.iter().rev().fold(element.to_string(), wrap)
}

/// The declarations a type name is looked up in: those of `file`, which the file of the hint
/// writes with `prefix` in front.
struct Scope<'a> {
    files: &'a [File],
    file: usize,
    prefix: String,
}

impl<'a> Scope<'a> {
    fn value(&self, ty: &str, aliases: u32) -> String {
        if let Some(value) = plain_value(ty) {
            return value.to_string();
        }
        // the standard error type is an enum that no file of the program declares
        if let Some(std) = self.std_io().filter(|_| ty == "io.IoErr") {
            return format!("{std}.IoErr.{UNKNOWN}");
        }
        let base = ty.split('[').next().unwrap_or(ty);
        let Some((scope, decl)) = self.find(base) else {
            return UNKNOWN.to_string();
        };
        let written = format!("{}{}", scope.prefix, decl_name(decl));
        match decl {
            Decl::Struct(s) => literal(&written, &s.fields),
            Decl::Enum(_) => format!("{written}.{UNKNOWN}"),
            Decl::Typedef(t) if aliases < MAX_ALIASES => scope.value(&t.ty.name, aliases + 1),
            _ => UNKNOWN.to_string(),
        }
    }

    /// The type declaration `name` stands for. Another module shows only its `pub` types, and
    /// what such a type takes from a third module cannot be written here.
    fn find(&self, name: &str) -> Option<(Scope<'a>, &'a Decl)> {
        let (file, prefix, name) = match name.split_once('.') {
            None => (self.file, self.prefix.clone(), name),
            Some(_) if !self.prefix.is_empty() => return None,
            Some((module, name)) => (self.used(module)?, format!("{module}."), name),
        };
        let module = &self.files[file].module;
        if !prefix.is_empty() && !module.public.contains(name) {
            return None;
        }
        let is_type = |d: &&Decl| matches!(d, Decl::Struct(_) | Decl::Enum(_) | Decl::Typedef(_));
        let decl = (module.decls.iter())
            .filter(is_type)
            .find(|d| decl_name(d) == name)?;
        let scope = Scope {
            files: self.files,
            file,
            prefix,
        };
        Some((scope, decl))
    }

    /// What the file of the hint calls `std.io`.
    fn std_io(&self) -> Option<&'a str> {
        let decls = &self.files[self.file].module.decls;
        let own = self.prefix.is_empty();
        decls.iter().find_map(|d| match d {
            Decl::Use(u) if own && u.std_module() == Some("io") => Some(u.bound().0),
            _ => None,
        })
    }

    /// The file the module bound to `name` is.
    fn used(&self, name: &str) -> Option<usize> {
        let decls = &self.files[self.file].module.decls;
        decls.iter().find_map(|d| match d {
            Decl::Use(u) if u.bound().0 == name => u.target,
            _ => None,
        })
    }

    /// Whether a value of `ty` may construct the struct `owner` of this file.
    fn builds(&self, ty: &str, owner: &str, seen: &mut HashSet<&'a str>) -> bool {
        let words = ty.split(|c: char| !(c.is_alphanumeric() || c == '_'));
        let decls = &self.files[self.file].module.decls;
        words.into_iter().any(|word| {
            word == owner
                || decls.iter().any(|d| {
                    let name = decl_name(d);
                    name == word && seen.insert(name) && self.holds(d, owner, seen)
                })
        })
    }

    fn holds(&self, decl: &'a Decl, owner: &str, seen: &mut HashSet<&'a str>) -> bool {
        match decl {
            Decl::Struct(s) => s
                .fields
                .iter()
                .any(|f| self.builds(&f.ty.name, owner, seen)),
            Decl::Typedef(t) => self.builds(&t.ty.name, owner, seen),
            _ => false,
        }
    }
}

fn decl_name(decl: &Decl) -> &str {
    match decl {
        Decl::Struct(s) => &s.name,
        Decl::Enum(e) => &e.name,
        Decl::Typedef(t) => &t.name,
        _ => "",
    }
}

/// `Seat{}`, or with every field that has no default: `Seat{row: …}`.
fn literal(name: &str, fields: &[Field]) -> String {
    let required: Vec<String> = (fields.iter())
        .filter(|f| f.default.is_none())
        .map(|f| format!("{}: {UNKNOWN}", f.name))
        .collect();
    format!("{name}{{{}}}", required.join(", "))
}

/// The value of a type that names no declaration, `…` for one that has no obvious value.
fn plain_value(ty: &str) -> Option<&'static str> {
    if has_error_type(ty) {
        return Some(UNKNOWN);
    }
    let rest = unwrapped(ty);
    if rest.ends_with(')') && !grouped(rest) {
        return Some(UNKNOWN); // a function type
    }
    match ty {
        "int" | "i8" | "i16" | "i32" | "u8" | "u16" | "u32" | "u64" | "f64" => Some("0"),
        _ if ty.starts_with(C_KEY) => Some("0"),
        "bool" => Some("false"),
        "str" => Some("\"\""),
        "rune" => Some("' '"),
        _ if ty.starts_with('?') => Some("none"),
        _ if ty.starts_with("[]") => Some("[]"),
        _ if ty.starts_with("map[") => Some("{}"),
        _ => None,
    }
}

/// `T!E` itself, not one inside `[…]` or `(…)`.
fn has_error_type(ty: &str) -> bool {
    let mut depth = 0i32;
    ty.chars().any(|c| {
        depth += i32::from(matches!(c, '(' | '['));
        depth -= i32::from(matches!(c, ')' | ']'));
        c == '!' && depth == 0
    })
}
