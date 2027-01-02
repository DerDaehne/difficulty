//! A method written inside its struct or enum, as in Java, C++ or Python (R7): one message with
//! the finished head, and one fix per type that moves every method it is sure about.

use super::*;
use crate::lexer::comments;

/// Words other languages put in front of a method.
const IN_FRONT: &[&str] = &[
    "public",
    "private",
    "protected",
    "internal",
    "virtual",
    "override",
    "final",
    "abstract",
    "async",
    "inline",
    "static",
];

/// Words C++ puts behind the parameters, next to `const`.
const BEHIND: &[&str] = &["override", "final", "noexcept"];

/// The struct or enum around the methods.
pub(super) struct Around<'n> {
    pub word: &'static str,
    pub name: &'n str,
    pub tparams: &'n [TParam],
    /// The `{`.
    pub open: Pos,
}

#[derive(PartialEq)]
enum Form {
    Method,
    Constructor,
    /// Without a `self`: a function.
    Static,
}

/// Token indices of a method, and how it is written.
pub(super) struct Inner {
    /// The first token, a word such as `public` included.
    first: usize,
    /// Behind the last token.
    end: usize,
    name: usize,
    /// The `(` and its `)`.
    params: (usize, usize),
    /// The `{` or `:`.
    body: usize,
    form: Form,
    /// The type of the result, `None` if the head does not tell it.
    ret: Option<String>,
    /// Written in the order of this language, so that only the head changes.
    ours: bool,
}

/// What a method does with `self`.
#[derive(Clone, Copy, PartialEq)]
enum Change {
    No,
    Yes,
    /// It calls a method that nobody here can look up.
    Unknown,
}

/// A name declared in a body.
struct Local<'n> {
    name: &'n str,
    depth: usize,
    /// Of a loop, a literal or a case: it ends with its block or line.
    head: Option<Head>,
}

#[derive(PartialEq)]
enum Head {
    Line,
    Block,
    Case,
}

impl<'a> Parser<'a> {
    /// The methods between the braces of `around`, without consuming a token.
    pub(super) fn inner_methods(&self, around: &Around) -> Vec<Inner> {
        let mut found: Vec<Inner> = Vec::new();
        let mut depth = 0usize;
        let mut k = self.i;
        let mut starts = true;
        let close = self.closes(self.token_at(around.open));
        let close = close.unwrap_or(self.t.len() - 1);
        while k < close {
            if starts && depth == 0 {
                if let Some(m) = self.inner_method(k, around) {
                    k = m.end;
                    found.push(m);
                    continue;
                }
            }
            starts = matches!(self.t[k].tok, Tok::Nl | Tok::Semi);
            match self.t[k].tok {
                Tok::Op("{" | "(" | "[") => depth += 1,
                Tok::Op("}" | ")" | "]") if depth == 0 => break,
                Tok::Op("}" | ")" | "]") => depth -= 1,
                _ => {}
            }
            k += 1;
        }
        found
    }

    /// Steps over the method that starts here.
    pub(super) fn past_inner(&mut self, methods: &[Inner]) -> bool {
        let Some(m) = methods.iter().find(|m| m.first == self.i) else {
            return false;
        };
        self.i = m.end;
        self.last_end = self.t[m.end - 1].end;
        self.skip_nl();
        true
    }

    fn op_at(&self, k: usize, op: &str) -> bool {
        matches!(self.t.get(k), Some(t) if matches!(t.tok, Tok::Op(o) if o == op))
    }

    fn ident_at(&self, k: usize) -> Option<&'a str> {
        match &self.t.get(k)?.tok {
            Tok::Ident(n) => Some(n),
            _ => None,
        }
    }

    fn inner_method(&self, first: usize, around: &Around) -> Option<Inner> {
        let in_front = |t: &&Token| match &t.tok {
            Tok::Ident(word) => IN_FRONT.contains(&word.as_str()),
            t => *t == Tok::Kw("pub"),
        };
        let k = first + self.t[first..].iter().take_while(in_front).count();
        let is_static = (first..k).any(|k| self.ident_at(k) == Some("static"));
        let keyword = self.ident_at(k).filter(|w| FOREIGN_FUNC.contains(w));
        let typed = || self.typed_name(k, around.name);
        let (name, mut ret) = if let Some(word) = keyword.filter(|_| self.ident_at(k + 1).is_some())
        {
            (k + 1, (word == "fn").then(|| "void".to_string()))
        } else if let Some(typed) = typed() {
            typed
        } else {
            self.ident_at(k)?;
            (k, None)
        };
        if !self.op_at(name + 1, "(") {
            return None;
        }
        let close = self.closes(name + 1)?;
        let untyped = name == k;
        let has_self = self.self_param(name + 2).is_some();
        let form = match keyword {
            _ if untyped && self.ident_at(name) == Some(around.name) => Form::Constructor,
            _ if is_static => Form::Static,
            Some("fn" | "def") if !has_self => Form::Static,
            _ => Form::Method,
        };
        // `A(int x)` is a variant
        if untyped && around.word == "enum" && form != Form::Constructor {
            return None;
        }
        let behind = |t: &&Token| match &t.tok {
            Tok::Ident(word) => BEHIND.contains(&word.as_str()),
            t => *t == Tok::Kw("const"),
        };
        let mut body = close + 1;
        body += self.t[body..].iter().take_while(behind).count();
        if keyword.is_some() && self.op_at(body, "-") && self.op_at(body + 1, ">") {
            let end = self.type_end(body + 2 - self.i)? + self.i;
            ret = Some(self.between(body + 2, end));
            body = end;
        }
        let end = self.inner_end(&mut body, name)?;
        let below = self.op_at(body, ":") && self.t[body + 1].tok == Tok::Nl;
        Some(Inner {
            first,
            end,
            name,
            params: (name + 1, close),
            body,
            ours: keyword.is_none() && ret.is_some() && !below,
            form,
            ret,
        })
    }

    /// `T name(` or `T C.name(` at `k`, where `C` is `of`: where the name stands, and the type.
    fn typed_name(&self, k: usize, of: &str) -> Option<(usize, Option<String>)> {
        let after = self.type_end(k - self.i)? + self.i;
        self.ident_at(after)?;
        let dot = self
            .type_end(after - self.i)
            .map_or(after + 1, |e| e + self.i);
        let name = match self.op_at(dot, ".") {
            true if self.ident_at(after) == Some(of) => dot + 1,
            _ => after,
        };
        self.ident_at(name)
            .filter(|_| self.op_at(name + 1, "("))
            .map(|_| (name, Some(self.between(k, after))))
    }

    /// The source of the tokens `[from, to)` on one line.
    fn between(&self, from: usize, to: usize) -> String {
        if from == to {
            return String::new();
        }
        let text = self.text(self.t[from].pos.offset, self.t[to - 1].end);
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// The bracket that closes the one at `open`; brackets of another kind do not count.
    fn closes(&self, open: usize) -> Option<usize> {
        let (opening, closing) = match self.t[open].tok {
            Tok::Op("(") => ("(", ")"),
            Tok::Op("[") => ("[", "]"),
            _ => ("{", "}"),
        };
        let mut depth = 0usize;
        for (k, t) in self.t.iter().enumerate().skip(open) {
            match t.tok {
                Tok::Op(o) if o == opening => depth += 1,
                Tok::Op(o) if o == closing => depth -= 1,
                _ => continue,
            }
            if depth == 0 {
                return Some(k);
            }
        }
        None
    }

    /// Behind the last token of the body at `body`, which moves to a `{` on the next line.
    fn inner_end(&self, body: &mut usize, name: usize) -> Option<usize> {
        let mut open = *body;
        while self.t[open].tok == Tok::Nl {
            open += 1;
        }
        if self.op_at(open, "{") {
            *body = open;
            return Some(self.closes(open).map_or(self.t.len() - 1, |k| k + 1));
        }
        if !self.op_at(*body, ":") {
            return None;
        }
        let mut k = self.line_end(*body);
        // Python: the indented lines below
        let head = self.indent(self.t[name].pos.offset);
        let below = k == *body + 1;
        while below && self.t[k].tok == Tok::Nl && self.indent(self.t[k + 1].pos.offset) > head {
            k = self.line_end(k + 1);
        }
        Some(k)
    }

    fn line_end(&self, mut k: usize) -> usize {
        loop {
            match self.t[k].tok {
                Tok::Nl | Tok::Eof | Tok::Op("}") => return k,
                Tok::Op("(" | "[" | "{") => match self.closes(k) {
                    Some(close) => k = close + 1,
                    None => return self.t.len() - 1,
                },
                _ => k += 1,
            }
        }
    }

    /// `self`, `&mut self`, `C self` or `self: C` at the start of the parameters at `k`: behind
    /// it and its comma, and whether it says `mut`.
    fn self_param(&self, mut k: usize) -> Option<(usize, bool)> {
        k += usize::from(self.op_at(k, "&"));
        let is_mut = self.t[k].tok == Tok::Kw("mut");
        k += usize::from(is_mut);
        let is_self =
            |k: usize| self.t[k].tok == Tok::Kw("self") || self.ident_at(k) == Some("this");
        if !is_self(k) {
            k = self.type_end(k - self.i)? + self.i;
        }
        if !is_self(k) {
            return None;
        }
        k += 1;
        if self.op_at(k, ":") {
            k = self.type_end(k + 1 - self.i)? + self.i;
        }
        match self.t[k].tok {
            Tok::Op(",") => Some((k + 1, is_mut)),
            Tok::Op(")") => Some((k, is_mut)),
            _ => None,
        }
    }
}

/// The messages.
impl<'a> Parser<'a> {
    /// Reports the `{` that is never closed, if the next declaration or the indentation of a
    /// method tells which one it is, and reads past everything: one cause, one message.
    pub(super) fn unclosed_around(&mut self, around: &Around, methods: &[Inner]) -> bool {
        let open = self.token_at(around.open);
        if self.closes(open).is_some() {
            return false;
        }
        let unclosed = methods.iter().find(|m| !self.ends_at_its_indent(m));
        let unclosed = unclosed.map(|m| (self.t[m.body].pos, m.first));
        let next = self.next_declaration(open, methods);
        let (at, hint) = match (unclosed, next) {
            (Some((at, first)), next) if next.is_none_or(|k| first < k) => (at, "add `}`".into()),
            (_, Some(k)) => {
                let line = self.t[k].pos.line;
                (around.open, format!("add `}}` before line {line}"))
            }
            _ => return false,
        };
        self.emit(Diag::new("S1.block_unclosed", at, "this block is never closed").hint(hint));
        self.skip_rest_of_block();
        true
    }

    fn token_at(&self, at: Pos) -> usize {
        self.t.partition_point(|t| t.pos.offset < at.offset)
    }

    fn ends_at_its_indent(&self, m: &Inner) -> bool {
        let indent = |k: usize| self.indent(self.t[k].pos.offset);
        !self.op_at(m.body, "{")
            || self.t[m.first].pos.line == self.t[m.end - 1].pos.line
            || self.op_at(m.end - 1, "}") && indent(m.end - 1) >= indent(m.first)
    }

    /// The first declaration below `open` that is not indented deeper.
    fn next_declaration(&self, open: usize, methods: &[Inner]) -> Option<usize> {
        let head = self.indent(self.t[open].pos.offset);
        let starts = |&k: &usize| {
            let word = matches!(
                self.t[k].tok,
                Tok::Kw("struct" | "enum" | "const" | "test" | "pub" | "extern")
            );
            (word || methods.iter().any(|m| m.first == k))
                && self.starts_line(k)
                && self.indent(self.t[k].pos.offset) <= head
        };
        (open + 1..self.t.len()).find(starts)
    }

    pub(super) fn report_inner(&mut self, around: &Around, methods: &[Inner]) {
        let fields = self.field_names(around, methods);
        let changes = self.changes(around.name, methods);
        let mut movable = Vec::new();
        let mut told = Vec::new();
        for (m, &change) in methods.iter().zip(&changes) {
            let (from, to) = (self.t[m.first].pos.offset, self.t[m.end - 1].end);
            if self.breaks.iter().any(|&b| b >= from && b < to) {
                continue;
            }
            let foreign = self.without_self(m, &fields, (around.name, methods));
            if m.form == Form::Method && m.ours && foreign.is_none() && change != Change::Unknown {
                movable.push((m, self.new_head(m, around, change)));
            }
            told.push((m, self.tell_inner(m, around, &fields, (change, foreign))));
        }
        let fix = (self.balanced && self.breaks.is_empty())
            .then(|| self.moved(around, &movable))
            .flatten();
        let first = movable.first().map(|(m, _)| m.first);
        for (m, d) in told {
            let d = match &fix {
                Some((from, to, text)) if first == Some(m.first) => d.fix(*from, *to, text),
                _ => d,
            };
            self.emit(d);
        }
    }

    fn tell_inner(
        &self,
        m: &Inner,
        around: &Around,
        fields: &[&str],
        (change, foreign): (Change, Option<String>),
    ) -> Diag {
        let (word, of) = (around.word, around.name);
        let name = self.ident_at(m.name).unwrap_or_default();
        let at = self.t[m.name].pos;
        let new = |id, msg: String, hint: String| Diag::new(id, at, msg).hint(hint);
        if m.form == Form::Constructor {
            let values: Vec<String> = fields.iter().map(|f| format!("{f}: …")).collect();
            let hint = match word {
                "enum" => format!("a value is one of the variants: {of}.…"),
                _ => format!(
                    "write the value where you need it: {of}{{{}}}",
                    values.join(", ")
                ),
            };
            let msg = format!(
                "`{name}(…)` inside the {word} `{of}` is a constructor, but there are none"
            );
            return new("R7.constructor", msg, hint);
        }
        let head = self.new_head(m, around, change);
        if m.form == Form::Static {
            let msg = format!(
                "`{name}` inside the {word} `{of}` has no `self`, so it is a function and belongs behind it"
            );
            let hint = format!(
                "move it behind the `}}` of `{of}` as a function and call it without `{of}.`: {head}"
            );
            return new("R7.static_method", msg, hint);
        }
        let msg = format!("the method `{name}` is inside the {word} `{of}`, but belongs behind it");
        let mut hint = format!("move it behind the `}}` of `{of}`: {head}");
        if m.ret.is_none() {
            hint.push_str(" with its return type for T");
        }
        if let Some(word) = foreign {
            let member = word.trim_start_matches("this.");
            hint.push_str(&format!("; in its body write self.{member}, not {word}"));
        } else if change == Change::Unknown {
            hint.push_str(", with mut self as first parameter if it changes self");
        }
        new("R7.method_inside", msg, hint)
    }

    /// `int C.twice(int k)`: the head behind the type.
    fn new_head(&self, m: &Inner, around: &Around, change: Change) -> String {
        let (open, close) = m.params;
        let ret = m.ret.as_deref().unwrap_or("T");
        let name = self.ident_at(m.name).unwrap_or_default();
        let (from, is_mut) = self.self_param(open + 1).unwrap_or((open + 1, false));
        let mut params = self.plain_params(from, close);
        if m.form == Form::Static {
            return format!("{ret} {name}({params})");
        }
        if is_mut || change == Change::Yes {
            let comma = if params.is_empty() { "" } else { ", " };
            params = format!("mut self{comma}{params}");
        }
        let names: Vec<&str> = around.tparams.iter().map(|t| t.name.as_str()).collect();
        let of = match names.as_slice() {
            [] => around.name.to_string(),
            names => format!("{}[{}]", around.name, names.join(", ")),
        };
        format!("{ret} {of}.{name}({params})")
    }

    /// The parameters in `[from, close)`, each `name: T` as `T name`.
    fn plain_params(&self, mut from: usize, close: usize) -> String {
        let mut all = Vec::new();
        while from < close {
            let mut end = from;
            while end < close && !self.op_at(end, ",") {
                end = match self.t[end].tok {
                    Tok::Op("(" | "[" | "{") => self.closes(end).map_or(close, |k| k + 1),
                    _ => end + 1,
                };
            }
            all.push(match self.ident_at(from) {
                Some(name) if self.op_at(from + 1, ":") => {
                    format!("{} {name}", self.between(from + 2, end))
                }
                _ => self.between(from, end),
            });
            from = end + 1;
        }
        all.join(", ")
    }

    fn field_names(&self, around: &Around, methods: &[Inner]) -> Vec<&'a str> {
        if around.word == "enum" {
            return Vec::new();
        }
        self.fields_of(methods)
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    }

    /// The fields between the braces at the cursor, each with the first token of its type.
    fn fields_of(&self, methods: &[Inner]) -> Vec<(&'a str, usize)> {
        let mut fields = Vec::new();
        let mut k = self.i;
        while !matches!(self.t[k].tok, Tok::Eof | Tok::Op("}" | ")" | "]")) {
            if let Some(m) = methods.iter().find(|m| m.first == k) {
                k = m.end;
                continue;
            }
            let name = self.type_end(k - self.i).map(|e| e + self.i);
            if let Some((name, at)) = name.and_then(|n| Some((self.ident_at(n)?, n))) {
                // `static int z` names no field `int`
                if self.ident_at(at + 1).is_none() {
                    fields.push((name, k));
                }
            }
            k = self.line_end(k).max(k);
            k += usize::from(self.t[k].tok == Tok::Nl);
        }
        fields
    }
}

/// What the body says.
impl<'a> Parser<'a> {
    /// The tokens `[from, to)`, those inside `"{…}"` too.
    fn all_tokens(&self, from: usize, to: usize) -> Vec<&'a Tok> {
        fn add<'t>(toks: &'t [Token], out: &mut Vec<&'t Tok>) {
            for t in toks {
                out.push(&t.tok);
                let Tok::Str(parts) = &t.tok else { continue };
                for part in parts {
                    if let StrPart::Expr(inner) | StrPart::Fmt(inner, _) = part {
                        add(inner, out);
                    }
                }
            }
        }
        let mut out = Vec::new();
        add(&self.t[from..to], &mut out);
        out
    }

    /// The first field or method of the type that the method names without `self`: `n`, `this.n`.
    fn without_self(
        &self,
        m: &Inner,
        fields: &[&str],
        (of, methods): (&str, &[Inner]),
    ) -> Option<String> {
        let (open, close) = m.params;
        let params = self.all_tokens(open, close + 1);
        let declares =
            |k: &usize| declared(&params, *k) || matches!(params.get(k + 1), Some(Tok::Op(":")));
        let params: Vec<&str> = (0..params.len())
            .filter(declares)
            .filter_map(|k| name_of(params[k]))
            .collect();
        let member = |name: &str| {
            let inner = || methods.iter().any(|o| self.ident_at(o.name) == Some(name));
            let method = || inner() || self.declared_change(of, name).is_some();
            !params.contains(&name) && (fields.contains(&name) || method())
        };
        // defaults of parameters are values too
        let from = self.self_param(open + 1).map_or(open + 1, |p| p.0);
        let toks = self.all_tokens(from, m.end);
        let mut locals: Vec<Local> = Vec::new();
        let mut depth = 0usize;
        let mut in_case = false;
        for (k, tok) in toks.iter().enumerate() {
            scope(&toks, k, &mut depth, &mut locals);
            match tok {
                Tok::Kw("case") => in_case = true,
                Tok::Op(":") | Tok::Nl => in_case = false,
                _ => {}
            }
            let Some(name) = name_of(tok) else { continue };
            let before = k.checked_sub(1).map(|k| toks[k]);
            if matches!(before, Some(Tok::Op("."))) {
                continue;
            }
            if name == "this" {
                let (path, _) = place(&toks, k + 1);
                return Some(path.first().map_or("this".into(), |n| format!("this.{n}")));
            }
            let binds =
                in_case && matches!(before, Some(Tok::Op("(" | ",") | Tok::Kw("some" | "err")));
            if binds || declared(&toks, k) {
                let head = head_of(&toks, k, binds);
                locals.push(Local { name, depth, head });
                continue;
            }
            if !is_label(&toks, k) && member(name) && !locals.iter().any(|l| l.name == name) {
                return Some(name.to_string());
            }
        }
        None
    }

    /// For each method, whether it changes `self`. A call of a neighbour counts as what that does.
    fn changes(&self, of: &str, methods: &[Inner]) -> Vec<Change> {
        let fields = self.fields_of(methods);
        let mut found: Vec<Change> = vec![Change::No; methods.len()];
        loop {
            let next: Vec<Change> = methods
                .iter()
                .map(|m| {
                    let says_mut = self.self_param(m.params.0 + 1).is_some_and(|p| p.1);
                    match says_mut {
                        true => Change::Yes,
                        false => self.change_in(m, &fields, (of, methods, &found)),
                    }
                })
                .collect();
            // a method only ever goes from `No` to another answer, or from `Unknown` to `Yes`
            if next == found {
                return found;
            }
            found = next;
        }
    }

    fn change_in(
        &self,
        m: &Inner,
        fields: &[(&str, usize)],
        known: (&str, &[Inner], &[Change]),
    ) -> Change {
        let toks = self.all_tokens(m.body, m.end);
        let mut change = Change::No;
        for k in (0..toks.len()).filter(|&k| *toks[k] == Tok::Kw("self")) {
            let before = k.checked_sub(1).map(|k| toks[k]);
            if matches!(before, Some(Tok::Kw("mut") | Tok::Op("++" | "--"))) {
                return Change::Yes;
            }
            let (path, end) = place(&toks, k + 1);
            match toks.get(end) {
                Some(Tok::Op(op)) if ASSIGN_OPS.contains(op) || matches!(*op, "++" | "--") => {
                    return Change::Yes
                }
                Some(Tok::Op("(")) => match self.call_changes(&path, fields, known) {
                    Change::Yes => return Change::Yes,
                    Change::Unknown => change = Change::Unknown,
                    Change::No => {}
                },
                _ => {}
            }
        }
        change
    }

    /// Does the call `self.<path>(…)` change `self`?
    fn call_changes(
        &self,
        path: &[&str],
        fields: &[(&str, usize)],
        (of, methods, known): (&str, &[Inner], &[Change]),
    ) -> Change {
        let Some((&called, holder)) = path.split_last() else {
            return Change::Unknown;
        };
        let Some(field) = holder.first() else {
            let neighbour = methods
                .iter()
                .position(|m| self.ident_at(m.name) == Some(called));
            let is_field = fields.iter().any(|f| f.0 == called);
            return match neighbour {
                Some(i) => known[i],
                None if is_field => Change::No,
                None => self.declared_change(of, called).unwrap_or(Change::Unknown),
            };
        };
        let Some(&(_, ty)) = fields.iter().find(|f| f.0 == *field) else {
            return Change::Unknown;
        };
        let built_in = crate::doc::changes_self(called);
        let holds_many = self.op_at(ty, "[") || self.ident_at(ty) == Some("map");
        let name_alone = self
            .ident_at(ty)
            .filter(|_| self.ident_at(ty + 1).is_some());
        if let Some(ty) = name_alone.filter(|t| holder.len() == 1 && self.types.contains(*t)) {
            return self.declared_change(ty, called).unwrap_or(Change::Unknown);
        }
        let simple = name_alone
            .is_some_and(|t| NUMBER_TYPES.contains(&t) || matches!(t, "str" | "bool" | "rune"));
        if !crate::doc::is_method(called) && !self.is_declared(called) {
            return Change::Unknown;
        }
        match holder.len() {
            1 if holds_many && built_in => Change::Yes,
            1 if (holds_many || simple) && !built_in => Change::No,
            _ if built_in || self.may_change(called) || self.uses_modules() => Change::Unknown,
            _ => Change::No,
        }
    }

    /// Whether the method `of.name` declared outside of a type takes `mut self`, if there is one.
    fn declared_change(&self, of: &str, name: &str) -> Option<Change> {
        let declares = |k: &usize| {
            self.ident_at(*k) == Some(name)
                && self.op_at(k - 1, ".")
                && self.op_at(k + 1, "(")
                && self.receiver_before(k - 1) == Some(of)
                && self.behind_a_type(k - 1)
        };
        let k = (2..self.t.len()).find(declares)?;
        Some(match self.t[k + 2].tok {
            Tok::Kw("mut") => Change::Yes,
            _ => Change::No,
        })
    }

    fn is_declared(&self, method: &str) -> bool {
        let mut names = (2..self.t.len()).filter(|&k| self.ident_at(k) == Some(method));
        names.any(|k| {
            let recv = || self.receiver_before(k - 1);
            self.op_at(k - 1, ".") && recv().is_some_and(|t| self.types.contains(t))
        })
    }

    /// `C` of `C.` and of `C[A, B].`, where the `.` stands at `dot`.
    fn receiver_before(&self, dot: usize) -> Option<&'a str> {
        self.ident_at(self.receiver_at(dot)?)
    }

    fn receiver_at(&self, dot: usize) -> Option<usize> {
        let mut k = dot - 1;
        while self.op_at(k, "]") {
            k = (0..k).rev().find(|&k| self.op_at(k, "["))?.checked_sub(1)?;
        }
        Some(k)
    }

    /// Does the receiver of the `.` at `dot` follow a type, as in `int C.twice()`? `Shape.Square(3)`
    /// in a value makes a variant and declares nothing.
    fn behind_a_type(&self, dot: usize) -> bool {
        let before = self.receiver_at(dot).and_then(|k| k.checked_sub(1));
        before.is_some_and(|k| {
            matches!(
                self.t[k].tok,
                Tok::Ident(_) | Tok::Kw("void") | Tok::Op("]" | ")")
            )
        })
    }

    fn uses_modules(&self) -> bool {
        !self.missing.is_empty() || self.t.iter().any(|t| t.tok == Tok::Kw("use"))
    }

    /// Is there a method of this name in the file that takes `mut self`, or one inside a type?
    fn may_change(&self, method: &str) -> bool {
        let named = |k: &usize| self.ident_at(*k) == Some(method) && self.op_at(k + 1, "(");
        let mut places = (1..self.t.len()).filter(named);
        places.any(|k| match self.t[k - 1].tok {
            Tok::Op(".") => self.t[k + 2].tok == Tok::Kw("mut"),
            _ => true,
        })
    }
}

/// The fix.
impl Parser<'_> {
    /// The body of the type without `methods` and the methods behind it: one edit from the line
    /// below the `{` to the end of the line with the `}`. `None` where code shares those lines.
    fn moved(&self, around: &Around, methods: &[(&Inner, String)]) -> Option<(u32, u32, String)> {
        let close = self.closes(self.token_at(around.open))?;
        let from = self.next_line(around.open.offset as usize);
        let brace = self.t[close].pos.offset as usize;
        let to = self.line_stop(brace);
        let alone = |k: usize| matches!(self.t[k].tok, Tok::Nl | Tok::Semi | Tok::Eof);
        if methods.is_empty() || !alone(close + 1) || !self.starts_line(close) {
            return None;
        }
        let comments = comments(self.src);
        let (mut kept, mut behind, mut at) = (String::new(), String::new(), from);
        for (m, head) in methods {
            if !self.starts_line(m.first) || !(alone(m.end) || m.end == close) || m.end == close {
                return None;
            }
            let first = self.t[m.first].pos.offset as usize;
            let start = self.with_comments(first, &comments);
            let stop = self.next_line(self.t[m.end - 1].end as usize);
            kept.push_str(&self.src[at..start]);
            at = stop;
            let params_end = self.t[m.params.1].end as usize;
            let open = self.t[m.body].pos.offset as usize;
            // a comment or line end before the `{` stays
            let words = self.t[m.params.1 + 1..m.body]
                .iter()
                .any(|t| t.tok != Tok::Nl);
            let gap = match words {
                true => " ",
                false => &self.src[params_end..open],
            };
            let head = format!("{head}{gap}");
            let body = &self.src[open..stop];
            let indent = &self.src[self.line_begin(first)..first];
            behind.push('\n');
            let whole = format!("{}{head}{body}", &self.src[start..first]);
            behind.push_str(&unindented(&whole, indent));
            kept = without_gap(kept, &self.src[at..brace]);
            if self.src[at..brace].trim().is_empty() {
                at = self.line_begin(brace);
            } else if kept.is_empty() {
                at += blank_lines(&self.src[at..brace]);
            }
        }
        kept.push_str(&self.src[at..to]);
        let mut text = format!("{kept}\n{}", behind.trim_end_matches(['\n', '\r']));
        let below = self.src[self.next_line(to)..].lines().next();
        if below.is_some_and(|l| !l.trim().is_empty()) {
            text.push('\n');
        }
        Some((from as u32, to as u32, text))
    }

    fn line_begin(&self, at: usize) -> usize {
        self.src[..at].rfind('\n').map_or(0, |i| i + 1)
    }

    /// The end of the line that holds `at`, before its line end.
    fn line_stop(&self, at: usize) -> usize {
        let rest = &self.src[at..];
        let line = rest.lines().next().unwrap_or_default();
        at + line.len()
    }

    fn next_line(&self, at: usize) -> usize {
        self.src[at..]
            .find('\n')
            .map_or(self.src.len(), |i| at + i + 1)
    }

    fn starts_line(&self, k: usize) -> bool {
        let at = self.t[k].pos.offset as usize;
        self.src[self.line_begin(at)..at].trim().is_empty()
    }

    /// The start of the lines with the comments directly above `at`, or of its own line.
    fn with_comments(&self, at: usize, comments: &[(usize, usize)]) -> usize {
        let mut start = self.line_begin(at);
        for &(from, to) in comments.iter().rev().skip_while(|c| c.1 > at) {
            let begin = self.line_begin(from);
            let directly = self.src[to..start].matches('\n').count() == 1
                && self.src[to..start].trim().is_empty();
            if !directly || !self.src[begin..from].trim().is_empty() {
                break;
            }
            start = begin;
        }
        start
    }
}

fn name_of(tok: &Tok) -> Option<&str> {
    match tok {
        Tok::Ident(name) => Some(name),
        _ => None,
    }
}

/// Does the name at `k` stand behind a type, or as the variable of a loop?
fn declared(toks: &[&Tok], k: usize) -> bool {
    let before = k.checked_sub(1).map(|k| toks[k]);
    name_of(toks[k]).is_some()
        && (matches!(before, Some(Tok::Ident(word)) if word != "assert")
            || matches!(before, Some(Tok::Op("]" | ")") | Tok::Kw("for")))
            || matches!(toks.get(k + 1), Some(Tok::Kw("in"))))
}

/// `n` of `C{n: 1}` and `f(n: 1)`.
fn is_label(toks: &[&Tok], k: usize) -> bool {
    let before = k.checked_sub(1).map(|k| toks[k]);
    matches!(toks.get(k + 1), Some(Tok::Op(":")))
        && matches!(before, Some(Tok::Op("(" | "," | "{") | Tok::Nl))
}

/// How long the name declared at `k` lives; `None` for a variable of its block.
fn head_of(toks: &[&Tok], k: usize, in_case: bool) -> Option<Head> {
    match toks.get(k + 1) {
        _ if in_case => Some(Head::Case),
        Some(Tok::Op("=") | Tok::Nl) => None,
        _ => Some(Head::Line),
    }
}

/// Follows the brackets and lines up to `k` and forgets the names that end there.
fn scope(toks: &[&Tok], k: usize, depth: &mut usize, locals: &mut Vec<Local>) {
    match toks[k] {
        Tok::Op("{") => {
            for l in locals.iter_mut() {
                if l.depth == *depth && l.head == Some(Head::Line) {
                    l.head = Some(Head::Block);
                }
            }
            *depth += 1;
        }
        Tok::Op("(" | "[") => *depth += 1,
        Tok::Op("}") => {
            *depth = depth.saturating_sub(1);
            let now = *depth;
            locals.retain(|l| l.depth < now || l.depth == now && l.head != Some(Head::Block));
        }
        Tok::Op(")" | "]") => {
            *depth = depth.saturating_sub(1);
            let now = *depth;
            // the parameters of a literal live on in its body
            if matches!(toks.get(k + 1), Some(Tok::Op(":" | "{"))) {
                locals
                    .iter_mut()
                    .filter(|l| l.depth > now)
                    .for_each(|l| l.depth = now);
            }
            locals.retain(|l| l.depth <= now);
        }
        Tok::Nl => locals.retain(|l| l.depth != *depth || l.head != Some(Head::Line)),
        Tok::Kw("case" | "default") => {
            locals.retain(|l| l.depth != *depth || l.head != Some(Head::Case))
        }
        _ => {}
    }
}

/// The names of `.a[i].b` from `k` on, and the token behind them.
fn place<'t>(toks: &[&'t Tok], mut k: usize) -> (Vec<&'t str>, usize) {
    let mut path = Vec::new();
    loop {
        match (toks.get(k), toks.get(k + 1)) {
            (Some(Tok::Op(".")), Some(Tok::Ident(name))) => {
                path.push(name.as_str());
                k += 2;
            }
            (Some(Tok::Op("[")), _) => {
                // an element is another type than its list
                path.push("[");
                let mut depth = 0usize;
                while k < toks.len() {
                    match toks[k] {
                        Tok::Op("[" | "(" | "{") => depth += 1,
                        Tok::Op("]" | ")" | "}") => depth -= 1,
                        _ => {}
                    }
                    k += 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
            _ => return (path, k),
        }
    }
}

/// Takes `indent` off the lines. A text over several lines in backticks keeps its content only if
/// all of its lines lose the same, so with a line that stands further left nothing moves.
fn unindented(text: &str, indent: &str) -> String {
    let moves = |l: &str| l.trim().is_empty() || l.starts_with(indent);
    if text.contains('`') && !text.split_inclusive('\n').all(moves) {
        return text.to_string();
    }
    let lines = text.split_inclusive('\n');
    lines.map(|l| l.strip_prefix(indent).unwrap_or(l)).collect()
}

/// `kept` without its blank lines at the end, where nothing needs them: at the `}` or before
/// other blank lines.
fn without_gap(kept: String, rest: &str) -> String {
    let next = rest.lines().next().unwrap_or_default();
    if !next.trim().is_empty() {
        return kept;
    }
    let end = kept.trim_end();
    match end.is_empty() {
        true => String::new(),
        false => format!("{end}\n"),
    }
}

fn blank_lines(text: &str) -> usize {
    let blank = text
        .split_inclusive('\n')
        .take_while(|l| l.trim().is_empty());
    blank.map(str::len).sum()
}
