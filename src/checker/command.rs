//! `process.Command`, the struct that the options of `process.output` replaced (spec §4.6e).

use super::options::{has_comment, has_layout};
use super::*;

const ID: &str = "R4.process_command";

/// `process.Command{…}.run()`.
struct OldRun<'a> {
    /// The name that the file binds the module to.
    module: &'a str,
    call: &'a Expr,
    literal: &'a Expr,
    fields: &'a [FieldInit],
}

impl<'a> OldRun<'a> {
    fn field(&self, name: &str) -> Option<&'a FieldInit> {
        self.fields.iter().find(|i| i.name == name)
    }

    /// Does it compile in the old form, as far as the names of the fields go?
    fn is_whole(&self) -> bool {
        let is_field = |i: &FieldInit| matches!(&*i.name, "args" | "input" | "limit");
        let is_once = |i: &FieldInit| self.fields.iter().filter(|j| j.name == i.name).count() == 1;
        self.field("args").is_some() && self.fields.iter().all(|i| is_field(i) && is_once(i))
    }
}

impl<'a> Checker<'a> {
    /// The error and the fix for `base.name(args)`, if it runs a literal of the removed struct.
    pub(super) fn removed_command_run(
        &mut self,
        call: &'a Expr,
        base: &'a Expr,
        name: &str,
        args: &[Expr],
    ) -> Option<(Ty, Val)> {
        let mut literal = base;
        while let ExprKind::Paren(inner) = &literal.kind {
            literal = inner;
        }
        let ExprKind::StructLit(written, fields) = &literal.kind else {
            return None;
        };
        let (module, ty) = written.split_once('.')?;
        let target = self.user_module(module)?.target?;
        if name != "run" || !args.is_empty() || !self.is_removed_command(target, ty) {
            return None;
        }
        let run = OldRun {
            module,
            call,
            literal,
            fields,
        };
        let limit = self.old_values(fields);
        self.report_run(&run, limit);
        self.last_callee = None;
        self.last_effect = Some(true);
        Some((Ty::Err, Val::Runtime))
    }

    pub(super) fn is_removed_command(&self, target: usize, name: &str) -> bool {
        name == "Command" && self.whole.files.list[target].std == Some("process")
    }

    /// `process.Command` as a type, or as a value that does not run at once.
    pub(super) fn removed_command(&mut self, written: &str, pos: Pos) {
        let module = written.split('.').next().unwrap_or(written);
        let msg = format!("`{written}` does not exist: a call of `{module}.output` runs a program");
        let hint = format!("write {}", pattern(module));
        self.err(ID, pos, msg, Some(hint));
    }

    /// Checks the values of the fields and gives the one of `limit`.
    fn old_values(&mut self, fields: &'a [FieldInit]) -> Option<Val> {
        let mut limit = None;
        for i in fields {
            if self.field_without_variable(i) {
                continue;
            }
            let ty = match &*i.name {
                "args" => self.list(Ty::Str),
                "input" => Ty::Str,
                "limit" => Ty::Int,
                _ => Ty::Err,
            };
            let (_, value) = self.at_place(ty, &i.value, None);
            if i.name == "limit" {
                limit = Some(value);
            }
        }
        limit
    }

    fn report_run(&mut self, run: &OldRun<'a>, limit: Option<Val>) {
        let msg = format!(
            "`{0}.Command` does not exist: `{0}.output` takes `input` and `limit` in the call",
            run.module
        );
        let d = Diag::new(ID, run.call.pos, msg);
        if !run.is_whole() {
            self.diags
                .push(d.hint(format!("write {}", pattern(run.module))));
            return;
        }
        // 0 was no limit, and no limit is left out now
        let is_endless = matches!(limit, Some(Val::Int(0)));
        let hint = flat(&self.new_call(run, is_endless));
        let d = match limit {
            None | Some(Val::Int(_)) => d.hint(hint),
            _ => d.hint(format!(
                "{hint}; a `limit` of 0 aborts, leave it out for no limit"
            )),
        };
        let is_known = matches!(limit, None | Some(Val::Int(_)));
        let text = is_known.then(|| self.kept_run(run, is_endless)).flatten();
        self.diags.push(match text {
            Some(text) => d.fix(run.call.pos.offset, run.call.end, text),
            None => d,
        });
    }

    /// The new call, if it does the same and keeps every comment and line.
    fn kept_run(&self, run: &OldRun<'a>, is_endless: bool) -> Option<String> {
        let (call, literal) = (run.call, run.literal);
        let around = [
            self.span(call.pos.offset, literal.pos.offset),
            self.span(literal.end, call.end),
        ];
        if around.into_iter().any(has_layout) {
            return None;
        }
        let first = run.fields.first()?;
        if first.name == "args" && !is_endless {
            return self.in_place(run);
        }
        // the values are computed in the order in which they are written
        let before = run.fields.iter().position(|i| i.name == "args")?;
        let moved = &run.fields[..=before];
        let keeps_order = before == 0 || moved.iter().all(|i| self.has_no_effect(&i.value));
        let is_plain = !has_layout(self.text(literal));
        (keeps_order && is_plain).then(|| self.new_call(run, is_endless))
    }

    /// The call on one line, the program first.
    fn new_call(&self, run: &OldRun<'a>, is_endless: bool) -> String {
        let program = run.field("args").map(|i| self.text(&i.value).to_string());
        let options = run.fields.iter().filter(|i| i.name != "args");
        let options = options.filter(|i| i.name != "limit" || !is_endless);
        let options = options.map(|i| format!("{}: {}", i.name, self.text(&i.value)));
        let list: Vec<String> = program.into_iter().chain(options).collect();
        format!("{}.output({})", run.module, list.join(", "))
    }

    /// The literal with `args` in front as a call, everything between the fields as it was.
    fn in_place(&self, run: &OldRun<'a>) -> Option<String> {
        let (first, literal) = (run.fields.first()?, run.literal);
        if has_comment(self.span(first.pos.offset, first.value.pos.offset)) {
            return None;
        }
        let (_, open) = self
            .span(literal.pos.offset, first.pos.offset)
            .split_once('{')?;
        let mut text = format!("{}.output({open}{}", run.module, self.text(&first.value));
        let mut at = first.value.end;
        for i in &run.fields[1..] {
            text += self.span(at, i.pos.offset);
            if i.pos.offset == i.value.pos.offset {
                text += &format!("{}: ", i.name);
            }
            text += self.span(i.pos.offset, i.value.end);
            at = i.value.end;
        }
        text += self.span(at, literal.end - 1);
        Some(text + ")")
    }
}

fn pattern(module: &str) -> String {
    format!("{module}.output(args, input: text, limit: 5s); both options can be left out")
}
