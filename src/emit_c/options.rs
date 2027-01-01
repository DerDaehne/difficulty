//! Options of functions (R25). A default that is more than a literal or a constant is a C function
//! of its own, which a call without the option calls: so it is computed for every call, with the
//! names of the file of the declaration.

use super::*;

/// The operands of a call in the order in which they run, and for each its place among the
/// C arguments.
pub(super) struct Operands<'a> {
    pub items: Vec<Arg<'a>>,
    slots: Vec<usize>,
}

impl Operands<'_> {
    /// The values of `items` in the order of the parameters.
    pub(super) fn in_slots(&self, values: Vec<String>) -> Vec<String> {
        let mut placed: Vec<(usize, String)> = self.slots.iter().copied().zip(values).collect();
        placed.sort_by_key(|p| p.0);
        placed.into_iter().map(|p| p.1).collect()
    }
}

/// The parameter of `f` that the argument at place `k` of a call is for, and its value.
pub(super) fn parameter_of<'e>(f: &Func, k: usize, a: &'e Expr) -> (usize, &'e Expr) {
    match &a.kind {
        ExprKind::Named(n, v) => (f.params.iter().position(|p| p.name == *n).unwrap_or(k), v),
        _ => (k, a),
    }
}

impl<'a> Emitter<'a> {
    /// The operands of a call of `func`: what it writes, then the defaults of the options it leaves
    /// out. A `mut` parameter takes the place after `mut`.
    pub(super) fn args_of(
        &self,
        func: &'a Func,
        args: &'a [Expr],
        recv: Option<Arg<'a>>,
    ) -> Operands<'a> {
        let first = usize::from(recv.is_some());
        let mut items: Vec<Arg<'a>> = recv.into_iter().collect();
        let mut slots: Vec<usize> = (0..first).collect();
        for (k, a) in args.iter().enumerate() {
            let (k, a) = parameter_of(func, k, a);
            let p = &func.params[k];
            items.push(match (&a.kind, p.mut_pos) {
                (ExprKind::Mut(x), Some(_)) => Arg::Addr(x),
                _ => self.operand_for(func, k + 1, a, self.ty_of(&p.ty)),
            });
            slots.push(first + k);
        }
        for (k, p) in func.params.iter().enumerate() {
            let Some(d) = p
                .default
                .as_deref()
                .filter(|_| !slots.contains(&(first + k)))
            else {
                continue;
            };
            items.push(match self.plain(d) {
                true => self.operand_for(func, k + 1, d, self.ty_of(&p.ty)),
                false => Arg::Default(func, k),
            });
            slots.push(first + k);
        }
        Operands { items, slots }
    }

    /// The C value of option `k` of `func` in a call that leaves it out, and what runs before the
    /// call. `early`: the operands go into temporaries in their order.
    pub(super) fn left_out(&mut self, func: &Func, k: usize, early: bool) -> (String, String) {
        let t = self.ty_of(&func.params[k].ty);
        let v = format!("{}()", self.default_name(func, k));
        if !self.managed(t) {
            if !early {
                return (String::new(), v);
            }
            let name = self.temp(self.c_ty(t), "t");
            return (format!("{name} = {v}, "), name);
        }
        let lent = self.borrows(func, k + 1);
        if !early && !lent {
            return (String::new(), v);
        }
        let m = self.mtemp(t);
        if !lent {
            return (format!("{m} = {v}, "), Self::take_temp(&m));
        }
        let step = format!("{}, {m} = {v}", self.drop_e(t, &m));
        match early {
            true => (format!("{step}, "), m),
            false => (String::new(), format!("({step})")),
        }
    }

    /// `dv4_port_d_connect`: the length keeps the names of two options apart.
    fn default_name(&self, f: &Func, k: usize) -> String {
        let option = &f.params[k].name;
        format!("dv{}_{option}_{}", option.len(), self.cname(f))
    }

    /// The C value of the default of option `k` of `f`.
    pub(super) fn default_value(&mut self, f: &'a Func, k: usize) -> String {
        let p = &f.params[k];
        match p.default.as_deref().filter(|d| self.plain(d)) {
            Some(d) => self.at(self.ty_of(&p.ty), d),
            None => format!("{}()", self.default_name(f, k)),
        }
    }

    /// The options of `f` whose defaults are C functions, with the headers of these.
    pub(super) fn default_headers(&self, f: &'a Func) -> Vec<(usize, &'a Expr, String)> {
        let computed = f.params.iter().enumerate().filter_map(|(k, p)| {
            let d = p.default.as_deref().filter(|d| !self.plain(d))?;
            let ty = self.c_ty(self.ty_of(&p.ty));
            let header = format!("static {ty} {}(void)", self.default_name(f, k));
            Some((k, d, header))
        });
        computed.collect()
    }

    /// The C function of the default `d` of option `k` of `f`, with its name.
    pub(super) fn default_fn(
        &mut self,
        f: &'a Func,
        (k, d, header): (usize, &'a Expr, String),
    ) -> (String, String) {
        let name = self.default_name(f, k);
        self.own(name.clone());
        let t = self.ty_of(&f.params[k].ty);
        self.start_fn(t, false);
        let body = self.single_value(t, d);
        (name, format!("{header} {{\n{body}\n}}\n"))
    }
}
