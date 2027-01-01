//! Options of functions (R25): a parameter with a default. A call leaves it out or writes it with
//! its name, behind the arguments.

use super::*;
use crate::doc::nearest;

/// What a call gives, in its order: the index of the parameter and the value.
pub(super) type Given<'a> = Vec<(usize, &'a Expr)>;

/// A function that is called, its name as messages write it, and the call.
struct Called<'c, 'a> {
    name: &'c str,
    f: &'a Func,
    e: &'a Expr,
    args: &'a [Expr],
    /// The indices of the parameters without and with a default.
    arguments: Vec<usize>,
    options: Vec<usize>,
}

impl<'c, 'a> Called<'c, 'a> {
    fn new(name: &'c str, f: &'a Func, e: &'a Expr, args: &'a [Expr]) -> Self {
        let (options, arguments) =
            (0..f.params.len()).partition(|&k| f.params[k].default.is_some());
        Called {
            name,
            f,
            e,
            args,
            arguments,
            options,
        }
    }
}

fn is_named(a: &Expr) -> bool {
    matches!(a.kind, ExprKind::Named(..))
}

fn start_of(p: &Param) -> u32 {
    p.mut_pos.map_or(p.ty.pos.offset, |m| m.offset)
}

fn end_of(p: &Param) -> u32 {
    match &p.default {
        Some(d) => d.end,
        None => p.pos.offset + p.name.len() as u32,
    }
}

/// `` `a`, `b` ``
fn quoted<'n>(names: impl Iterator<Item = &'n str>) -> String {
    let names: Vec<String> = names.map(|n| format!("`{n}`")).collect();
    names.join(", ")
}

pub(super) fn has_comment(text: &str) -> bool {
    text.contains("//")
}

/// Would a text that is written anew lose a comment or a line break?
pub(super) fn has_layout(text: &str) -> bool {
    text.contains('\n') || has_comment(text)
}

/// The declaration.
impl<'a> Checker<'a> {
    /// The defaults of `f`, read outside of its body: they see no parameter (R25).
    pub(super) fn declared_options(&mut self, id: usize, f: &'a Func) {
        self.argument_behind_option(f);
        let cur = self.cur.take();
        for (k, p) in f.params.iter().enumerate() {
            let Some(value) = &p.default else { continue };
            if let Some(at) = p.mut_pos {
                let msg = format!(
                    "`{}` is `mut`, so every call gives a variable for it and it cannot have a default",
                    p.name
                );
                let hint = format!("remove `mut` or the default of `{}`", p.name);
                self.err("R25.mut_option", at, msg, Some(hint));
                continue;
            }
            self.option = Some((id, f, p));
            self.default_value(self.fns[id].params[k].ty, value);
            self.option = None;
        }
        self.cur = cur;
    }

    fn argument_behind_option(&mut self, f: &Func) {
        let first = f.params.iter().position(|p| p.default.is_some());
        let Some(first) = first else { return };
        let late = f.params[first..].iter().find(|p| p.default.is_none());
        let Some(late) = late else { return };
        let (options, arguments): (Vec<&Param>, Vec<&Param>) =
            f.params.iter().partition(|p| p.default.is_some());
        let list = arguments.into_iter().chain(options);
        let list: Vec<&str> = list.map(|p| self.span(start_of(p), end_of(p))).collect();
        let (list, name) = (list.join(", "), generics::base_of(&f.name));
        let msg = format!(
            "the argument `{}` of `{name}` stands behind the option `{}`",
            late.name, f.params[first].name
        );
        let hint = format!("arguments come first: {name}({})", flat(&list));
        // No fix: in a call without names, the values would change places.
        let d = Diag::new("R25.option_order", late.pos, msg).hint(hint);
        self.diags.push(d);
    }

    /// `name` in the default of an option, where it can only mean a parameter of the function.
    pub(super) fn default_reads(&mut self, name: &str, pos: Pos) -> bool {
        let Some((_, f, p)) = self.option else {
            return false;
        };
        let is_self = name == "self" && f.recv.is_some();
        if !is_self && !f.params.iter().any(|q| q.name == name) {
            return false;
        }
        let msg = format!(
            "the default of `{}` reads `{name}`, but a default sees no parameter",
            p.name
        );
        let ty = self.spell(&p.ty.name);
        let hint = match ty.starts_with('?') {
            true => "choose the value in the body".to_string(),
            false => format!(
                "write `?{ty} {} = none` and choose the value in the body",
                p.name
            ),
        };
        self.err("R25.default_reads_param", pos, msg, Some(hint));
        true
    }

    /// The default of the option that is checked now calls `call`, which has an effect.
    pub(super) fn effect_in_option(&mut self, call: &Expr) -> bool {
        let Some((.., p)) = self.option else {
            return false;
        };
        let msg = format!(
            "the default of `{}` calls `{}`, which has an effect",
            p.name,
            flat(self.text(call))
        );
        let hint = format!(
            "remove the default, and write the value of `{}` in the call",
            p.name
        );
        self.err("R25.default_effect", call.pos, msg, Some(hint));
        true
    }
}

/// The call.
impl<'a> Checker<'a> {
    /// What the call `e` of `f` gives to which parameter, or `None` after an error.
    pub(super) fn given_by_call(
        &mut self,
        e: &'a Expr,
        name: &str,
        f: &'a Func,
        args: &'a [Expr],
        tys: &[(Ty, bool, String)],
    ) -> Option<Given<'a>> {
        let call = Called::new(name, f, e, args);
        if call.arguments.last() > call.options.first() && !call.options.is_empty() {
            return None; // reported at the declaration
        }
        let types: Vec<Ty> = call.arguments.iter().map(|&k| tys[k].0).collect();
        let is_param = |a: &Expr| matches!(&a.kind, ExprKind::Named(n, _) if f.params.iter().any(|p| p.name == *n));
        if !args.iter().any(is_param) && self.literal_without_types(Ty::Err, name, &types, args) {
            return None;
        }
        let mut given: Given<'a> = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let pair = match &a.kind {
                ExprKind::Named(n, v) => (self.option_called(&call, a, n, &given)?, &**v),
                _ => (self.argument_at(&call, i, tys)?, a),
            };
            given.push(pair);
        }
        let (found, n) = (args.iter().filter(|a| !is_named(a)).count(), types.len());
        if found < n && !self.block_fills(found, n, types.last().copied()) {
            self.missing_arguments(&call, found);
            return None;
        }
        // reported at the declaration
        let changed_option = |k: usize| f.params[k].mut_pos.is_some() && call.options.contains(&k);
        (!given.iter().any(|g| changed_option(g.0))).then_some(given)
    }

    /// A call of the generic function `f` that gives too few arguments to tell its types: reported
    /// if `f` has options, where the message names what is missing.
    pub(super) fn lacks_an_argument(&mut self, e: &'a Expr, f: &'a Func, args: &'a [Expr]) -> bool {
        let call = Called::new(&f.name, f, e, args);
        let found = args.iter().filter(|a| !is_named(a)).count();
        let lacks = !call.options.is_empty() && found < call.arguments.len();
        if lacks && self.block_slot.is_none() {
            self.missing_arguments(&call, found);
        }
        lacks && self.block_slot.is_none()
    }

    /// The parameter that `n: value` is for.
    fn option_called(
        &mut self,
        call: &Called<'_, 'a>,
        a: &'a Expr,
        n: &str,
        given: &Given<'a>,
    ) -> Option<usize> {
        let Some(k) = call.f.params.iter().position(|p| p.name == n) else {
            self.unknown_option(call, a, n);
            return None;
        };
        if call.arguments.contains(&k) {
            self.argument_with_name(call, a, n);
            return None;
        }
        if given.iter().any(|(j, _)| *j == k) {
            let first = call
                .args
                .iter()
                .find(|a| matches!(&a.kind, ExprKind::Named(m, _) if m == n));
            let first = self.at(first.map_or(a.pos, |a| a.pos));
            let msg = format!("the option `{n}` is given twice, first at {first}");
            let hint = format!("remove one of the two `{n}: …`");
            self.err("R25.option_twice", a.pos, msg, Some(hint));
            return None;
        }
        Some(k)
    }

    /// The parameter of the value without a name at place `i` of the call.
    fn argument_at(
        &mut self,
        call: &Called<'_, 'a>,
        i: usize,
        tys: &[(Ty, bool, String)],
    ) -> Option<usize> {
        let before = call.args[..i].iter().filter(|a| !is_named(a)).count();
        let Some(&k) = call.arguments.get(before) else {
            self.too_many_arguments(call, i, tys);
            return None;
        };
        let Some(option) = call.args[..i].iter().find(|a| is_named(a)) else {
            return Some(k);
        };
        let ExprKind::Named(option, _) = &option.kind else {
            return None;
        };
        let msg = format!(
            "`{}` is an argument of `{}`, but its value stands behind the option `{option}:`",
            call.f.params[k].name, call.name
        );
        let d = Diag::new("R25.option_first", call.args[i].pos, msg);
        let d = self.in_order(call, d);
        self.diags.push(d);
        None
    }

    fn unknown_option(&mut self, call: &Called<'_, 'a>, a: &Expr, n: &str) {
        let name = call.name;
        let options = call.options.iter().map(|&k| call.f.params[k].name.as_str());
        let options: Vec<&str> = options.collect();
        let hint = match nearest(n, &options) {
            Some(c) => format!("did you mean {c}?"),
            None if call.options.is_empty() => {
                format!("`{name}` has no options; arguments stand in their order, without a name")
            }
            None => format!("its options are {}", quoted(options.into_iter())),
        };
        let msg = format!("`{name}` has no option `{n}`");
        self.err("R25.unknown_option", a.pos, msg, Some(hint));
    }

    /// `host: "a.de"` for an argument. The fix removes the names if each value is at its place.
    fn argument_with_name(&mut self, call: &Called<'_, 'a>, a: &Expr, n: &str) {
        let mut in_place = true;
        let mut cuts = Vec::new();
        for (i, a) in call.args.iter().enumerate() {
            let ExprKind::Named(m, v) = &a.kind else {
                continue;
            };
            let k = (call.arguments.iter()).position(|&k| call.f.params[k].name == *m);
            let Some(k) = k else { continue };
            in_place &= k == i && !has_comment(self.span(a.pos.offset, v.pos.offset));
            cuts.push((a.pos.offset, v.pos.offset, ""));
        }
        let msg = format!(
            "`{n}` is an argument of `{}`, so its value stands without the name",
            call.name
        );
        let d = Diag::new("R25.named_argument", a.pos, msg);
        let d = match in_place {
            true => self.with_edits(call, d, &cuts),
            false => match self.ordered_list(call) {
                Some(list) => d.hint(self.call_with(call, &list)),
                None => {
                    let list = call
                        .arguments
                        .iter()
                        .map(|&k| call.f.params[k].name.as_str());
                    d.hint(format!("the order of the arguments is {}", quoted(list)))
                }
            },
        };
        self.diags.push(d);
    }

    /// More values without a name than arguments, the first of them at `i`: options without their
    /// names, if each value fits the option that the declaration has at its place.
    fn too_many_arguments(&mut self, call: &Called<'_, 'a>, i: usize, tys: &[(Ty, bool, String)]) {
        let (name, n) = (call.name, call.arguments.len());
        let found = call.args.iter().filter(|a| !is_named(a)).count();
        if call.options.is_empty() || found > call.f.params.len() {
            let s = if n == 1 { "" } else { "s" };
            let msg = format!("`{name}` takes {n} argument{s}, found {found}");
            let hint = self.names_needed(call);
            self.err("R8.arg_count", call.e.pos, msg, hint);
            return;
        }
        let values: Vec<&'a Expr> = call.args[i..].iter().filter(|a| !is_named(a)).collect();
        let taken = |k: usize| {
            let option = &call.f.params[k].name;
            call.args
                .iter()
                .any(|a| matches!(&a.kind, ExprKind::Named(m, _) if m == option))
        };
        let pairs: Vec<(usize, &'a Expr)> = call.options.iter().copied().zip(values).collect();
        let fit = (pairs.iter()).all(|&(k, a)| !taken(k) && self.fits_option(tys[k].0, a));
        let at = call.args[i].pos;
        if !fit {
            let msg = format!("this value is an option of `{name}`, so it needs the name of one");
            let hint = self.names_needed(call);
            self.err("R25.option_without_name", at, msg, hint);
            return;
        }
        let option = |k: usize| call.f.params[k].name.as_str();
        let names: Vec<String> = pairs.iter().map(|p| format!("{}: ", option(p.0))).collect();
        let edits: Vec<(u32, u32, &str)> = (pairs.iter().zip(&names))
            .map(|((_, a), n)| (a.pos.offset, a.pos.offset, n.as_str()))
            .collect();
        let msg = format!(
            "`{}` is an option of `{name}`, so its value needs the name",
            option(pairs[0].0)
        );
        let d = Diag::new("R25.option_without_name", at, msg);
        let d = self.with_edits(call, d, &edits);
        self.diags.push(d);
    }

    /// Has the value `a` the type `t`? An error inside of it says nothing about that.
    fn fits_option(&mut self, t: Ty, a: &'a Expr) -> bool {
        let (_, errors) = self.quiet(|c| c.at_place(t, a, None));
        !(errors.iter()).any(|d| d.pos == a.pos && d.id.starts_with("R8."))
    }

    fn names_needed(&self, call: &Called) -> Option<String> {
        let options = call.options.iter();
        let options: Vec<String> = options
            .map(|&k| format!("`{}: …`", call.f.params[k].name))
            .collect();
        (!options.is_empty())
            .then(|| format!("an option is written with its name: {}", options.join(", ")))
    }

    fn missing_arguments(&mut self, call: &Called, found: usize) {
        let (name, n) = (call.name, call.arguments.len());
        let (msg, hint) = if call.options.is_empty() {
            let s = if n == 1 { "" } else { "s" };
            (
                format!("`{name}` takes {n} argument{s}, found {found}"),
                None,
            )
        } else {
            let all = call.arguments.iter().map(|&k| &call.f.params[k]);
            let missing = quoted(all.clone().skip(found).map(|p| p.name.as_str()));
            let all: Vec<&str> = all.map(|p| self.span(start_of(p), end_of(p))).collect();
            (
                format!("this call of `{name}` gives no value for {missing}"),
                Some(format!(
                    "only options can be left out; the arguments are {}",
                    flat(&all.join(", "))
                )),
            )
        };
        self.err("R8.arg_count", call.e.pos, msg, hint);
    }

    /// `d` with the call after `edits` (from, to, new text) as its hint and its fix.
    fn with_edits(&self, call: &Called, d: Diag, edits: &[(u32, u32, &str)]) -> Diag {
        let [(from, ..), .., (_, to, _)] = edits else {
            let [(from, to, text)] = edits else { return d };
            return self.with_fix(call, d, (*from, *to, text.to_string()));
        };
        let (mut text, mut at) = (String::new(), *from);
        for (a, b, new) in edits {
            text += self.span(at, *a);
            text += new;
            at = *b;
        }
        self.with_fix(call, d, (*from, *to, text))
    }

    fn with_fix(&self, call: &Called, d: Diag, (from, to, text): (u32, u32, String)) -> Diag {
        let before = self.span(call.e.pos.offset, from);
        let hint = flat(&format!("{before}{text}{}", self.span(to, call.e.end)));
        d.hint(hint).fix(from, to, text)
    }

    /// `d` with the arguments in front of the options as hint and, if nothing is lost, as fix.
    fn in_order(&self, call: &Called, d: Diag) -> Diag {
        let (Some(list), [first, .., last]) = (self.ordered_list(call), call.args) else {
            return d.hint("the arguments stand in front of the options");
        };
        let (from, to) = (first.pos.offset, last.end);
        let d = d.hint(self.call_with(call, &list));
        match has_layout(self.span(from, to)) {
            true => d,
            false => d.fix(from, to, list),
        }
    }

    fn call_with(&self, call: &Called, list: &str) -> String {
        let first = call.args.first().map_or(call.e.end, |a| a.pos.offset);
        let head = self.span(call.e.pos.offset, first).trim_end();
        flat(&format!("{head}{list})"))
    }

    /// The arguments in the order of the declaration, then the options as they are written;
    /// `None` if it is not clear which value an argument has.
    fn ordered_list(&self, call: &Called) -> Option<String> {
        let mut slots: Vec<Option<&str>> = vec![None; call.arguments.len()];
        let mut options = Vec::new();
        for (i, a) in call.args.iter().enumerate() {
            let ExprKind::Named(n, v) = &a.kind else {
                let before = call.args[..i].iter().filter(|a| !is_named(a)).count();
                let free = slots.get_mut(before).filter(|s| s.is_none())?;
                *free = Some(self.text(a));
                continue;
            };
            let k = call.f.params.iter().position(|p| p.name == *n)?;
            match call.arguments.iter().position(|j| *j == k) {
                Some(j) if slots[j].is_none() => slots[j] = Some(self.text(v)),
                Some(_) => return None,
                None => options.push(self.text(a)),
            }
        }
        let arguments: Option<Vec<&str>> = slots.into_iter().collect();
        let all: Vec<&str> = arguments?.into_iter().chain(options).collect();
        Some(all.join(", "))
    }
}
