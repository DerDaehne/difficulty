//! `time.SECOND` and the other constants of `std.time` that `1s` replaced (spec §4.6b).

use super::*;
use crate::lexer::unit_size;

/// A removed constant and the unit that is written now.
const REMOVED: [(&str, &str); 5] = [
    ("MILLISECOND", "ms"),
    ("SECOND", "s"),
    ("MINUTE", "min"),
    ("HOUR", "h"),
    ("DAY", "d"),
];

impl<'a> Checker<'a> {
    /// `time.SECOND` alone is `1s`.
    pub(super) fn removed_unit(&mut self, e: &'a Expr) -> Option<(Ty, Val)> {
        let unit = self.named_unit(e)?;
        Some(self.write_span((e.pos, e.end), format!("1{unit}"), unit_size(unit).into()))
    }

    /// `case time.SECOND:` is `case 1s:`; the key of the case.
    pub(super) fn removed_unit_case(&mut self, name: &str, pos: Pos) -> Option<String> {
        let (module, constant) = name.split_once('.')?;
        let unit = self.unit_of(module, constant)?;
        let size = unit_size(unit);
        let end = pos.offset + name.len() as u32;
        self.write_span((pos, end), format!("1{unit}"), size.into());
        Some(size.to_string())
    }

    /// `5 * time.SECOND` and `time.SECOND * 5` are `5s`.
    pub(super) fn removed_product(&mut self, l: &'a Expr, r: &'a Expr) -> Option<(Ty, Val)> {
        let (number, constant) = match self.named_unit(r) {
            Some(_) => (l, r),
            None => (r, l),
        };
        let unit = self.named_unit(constant)?;
        // `-5 * time.SECOND`: the sign stays where it is
        let (digits, sign) = match &number.kind {
            ExprKind::Unary("-", x) if number.pos.offset < constant.pos.offset => (&**x, -1),
            _ => (number, 1),
        };
        let ExprKind::Int(n, None) = digits.kind else {
            return None;
        };
        let value = i128::try_from(n).ok()? * i128::from(unit_size(unit));
        let written = self.text(digits);
        let decimal = !written.starts_with("0x") && !written.starts_with("0b");
        let (from, to) = match digits.pos.offset < constant.pos.offset {
            true => (digits, constant),
            false => (constant, digits),
        };
        let commented = self.span(from.pos.offset, to.end).contains("//");
        if !decimal || commented || value > i64::MAX.into() {
            return None;
        }
        let right = format!("{}{unit}", written.trim_end_matches('_'));
        let (ty, _) = self.write_span((from.pos, to.end), right, value);
        Some((ty, Val::Int(sign * value)))
    }

    /// The unit for which `e` names a removed constant.
    fn named_unit(&self, e: &Expr) -> Option<&'static str> {
        let (module, name) = match &e.kind {
            ExprKind::Ident(n) => n.split_once('.')?,
            ExprKind::Field(base, name) => match &base.kind {
                ExprKind::Ident(module) => (module.as_str(), name.as_str()),
                _ => return None,
            },
            _ => return None,
        };
        self.unit_of(module, name)
    }

    fn unit_of(&self, module: &str, name: &str) -> Option<&'static str> {
        let (_, unit) = REMOVED.iter().find(|(old, _)| *old == name)?;
        let target = self.user_module(module)?.target?;
        let is_time = self.whole.files.list[target].std == Some("time");
        (is_time && self.local(module).is_none()).then_some(*unit)
    }

    /// The error at what goes from `from` to the offset `to`, which is `right` now.
    fn write_span(&mut self, (from, to): (Pos, u32), right: String, n: i128) -> (Ty, Val) {
        let old = flat(self.span(from.offset, to));
        let msg = format!("`{old}` does not exist: a span of time is a number with a unit");
        let hint = format!("write {right}");
        let d = Diag::new("R4.time_constant", from, msg).hint(hint);
        self.diags.push(d.fix(from.offset, to, right));
        (Ty::Int, Val::Int(n))
    }
}
