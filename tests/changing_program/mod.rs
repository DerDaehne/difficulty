//! A program of many small units that changes at random, as somebody who works on it changes it.
//! Its last act is a panic, whose message has a line.

/// A generator whose numbers a seed decides.
struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 33) as usize % end
    }
}

#[derive(Clone)]
pub struct Unit {
    id: usize,
    /// In the body of one function.
    pub number: usize,
    constant: usize,
    fields: usize,
    variants: usize,
    /// How many values the function literals take from outside.
    captured: usize,
    /// What the generic functions are used with.
    type_argument: usize,
    lines: usize,
    name: &'static str,
}

const TYPES: [(&str, &str); 4] = [
    ("int", "4"),
    ("str", "\"four\""),
    ("[]int", "[4, 5]"),
    ("?str", "none"),
];
const NAMES: [&str; 3] = ["total", "sum_up", "whole_sum"];

pub struct Program {
    random: Random,
    pub units: Vec<Unit>,
    pub lines_above: usize,
    /// Of a struct that every fourth unit uses.
    pub shared_fields: usize,
    generic_body: usize,
    module_number: usize,
    next_id: usize,
    before: Option<Vec<Unit>>,
}

impl Program {
    pub fn new(seed: u64, units: usize) -> Program {
        let mut program = Program {
            random: Random(seed),
            units: Vec::new(),
            lines_above: 0,
            shared_fields: 1,
            generic_body: 0,
            module_number: 1,
            next_id: 0,
            before: None,
        };
        for _ in 0..units {
            let unit = program.new_unit();
            program.units.push(unit);
        }
        program
    }

    fn new_unit(&mut self) -> Unit {
        self.next_id += 1;
        let random = &mut self.random;
        Unit {
            id: self.next_id,
            number: random.below(100),
            constant: random.below(100),
            fields: random.below(4) + 1,
            variants: random.below(3) + 1,
            captured: random.below(3),
            type_argument: random.below(TYPES.len()),
            lines: 0,
            name: NAMES[random.below(NAMES.len())],
        }
    }

    /// Changes one thing and says which.
    pub fn change(&mut self) -> String {
        let old = self.units.clone();
        let place = self.random.below(self.units.len());
        let kind = self.random.below(18);
        let more = self.random.below(3) + 1;
        let unit = &mut self.units[place];
        let what = match kind {
            0 => turn("number", &mut unit.number, more, 1_000),
            1 => turn("constant", &mut unit.constant, more, 1_000),
            2 => turn("fields", &mut unit.fields, more, 5),
            3 => turn("variants", &mut unit.variants, more, 4),
            4 => turn("captured", &mut unit.captured, more, 4),
            5 => turn("type argument", &mut unit.type_argument, more, TYPES.len()),
            6 => turn("lines", &mut unit.lines, more, 4),
            7 => turn("lines above", &mut self.lines_above, more, 9),
            8 => turn("shared fields", &mut self.shared_fields, more, 5),
            9 => turn("generic body", &mut self.generic_body, more, 4),
            10 => turn("number in the module", &mut self.module_number, more, 50),
            11 | 12 => {
                let new = self.new_unit();
                self.units.insert(place, new);
                "new unit".into()
            }
            13 | 14 => {
                self.units.remove(place);
                "unit removed".into()
            }
            15 => {
                let other = self.random.below(self.units.len());
                self.units.swap(place, other);
                format!("swapped with {other}")
            }
            16 => {
                unit.name = NAMES[self.random.below(NAMES.len())];
                "function renamed".into()
            }
            _ => {
                self.units = self.before.take().unwrap_or(old.clone());
                "back to the units before".into()
            }
        };
        self.before = Some(old);
        format!("{what} at unit {place}")
    }

    /// The start file and its module.
    pub fn files(&self) -> Vec<(String, String)> {
        let mut main = "// a line\n".repeat(self.lines_above);
        main.push_str(&format!(
            "use shelf\n\nstruct Shared {{\n{}}}\n",
            fields(self.shared_fields)
        ));
        main.push_str(&generics(self.generic_body));
        self.units.iter().for_each(|u| main.push_str(&u.text()));
        main.push_str("\nvoid main() {\n");
        for u in &self.units {
            main.push_str(&format!("\tprint({}_{}({}))\n", u.name, u.id, u.id % 7));
        }
        main.push_str("\tprint(shelf.pick([1, 2], 7))\n}\n");
        let shelf = format!(
            "pub int pick([]int xs, int i) {{\n\tprint(i * {})\n\treturn xs[i]\n}}\n",
            self.module_number
        );
        vec![("main.dif".into(), main), ("shelf.dif".into(), shelf)]
    }
}

fn turn(name: &str, value: &mut usize, by: usize, end: usize) -> String {
    *value = (*value + by) % end;
    format!("{name} = {value}")
}

/// Of different types and with defaults: the place of each field in the struct changes.
fn fields(count: usize) -> String {
    let field = |k| match k % 3 {
        0 => format!("\tstr s{k} = \"s{k}\"\n"),
        1 => format!("\tint n{k} = {k}\n"),
        _ => format!("\tbool b{k} = true\n"),
    };
    (0..count).rev().map(field).collect::<String>() + "\tint last = 9\n"
}

fn generics(body: usize) -> String {
    format!(
        "
struct Box[T] {{
	[]T items
	int marks = {body}
}}

void Box[T].put(mut self, T x) {{
	self.items.push(x)
	self.marks += {body}
}}

T first_or[T]([]T xs, T other) {{
	if xs.len() <= {body} {{
		return other
	}}
	return xs[{body}]
}}
"
    )
}

impl Unit {
    fn text(&self) -> String {
        let (id, number) = (self.id, self.number);
        let (ty, value) = TYPES[self.type_argument % TYPES.len()];
        let variants: String = (0..=self.variants)
            .map(|k| format!("\tV{k}(int a{k}, str b{k})\n"))
            .collect();
        let cases: String = (0..=self.variants)
            .map(|k| {
                format!(
                    "\tcase Kind{id}.V{k}(a, b):\n\t\treturn a * {} + b.len()\n",
                    k + 2
                )
            })
            .collect();
        let captured: String = (0..self.captured)
            .map(|k| format!("\tint c{k} = x + {k}\n"))
            .collect();
        let sum: String = (0..self.captured).map(|k| format!(" + c{k}")).collect();
        let shared = if id % 4 == 0 {
            "\tprint(Shared{})\n"
        } else {
            ""
        };
        let empty = "\n".repeat(self.lines);
        format!(
            "
const int LIMIT{id} = {constant}

enum Kind{id} {{
	None
{variants}}}

struct Item{id} {{
{fields}	Kind{id} kind = Kind{id}.None
}}

int Kind{id}.weight() {{
	switch self {{
	case Kind{id}.None:
		return LIMIT{id}
{cases}	}}
}}

[]Item{id} items{id}(int x) {{
	[]Item{id} items = [Item{id}{{}}]
	for int i in range(x) {{
		items.push(Item{id}{{last: i * {number}, kind: Kind{id}.V0(i, \"unit {{i}}\")}})
	}}
	items.sort_by(bool(Item{id} a, Item{id} b) {{ return a.last > b.last }})
	return items
}}

str {name}_{id}(int x) {{
{empty}{captured}{shared}	int(int) add = int(int y) {{ return y + LIMIT{id}{sum} }}
	Box[{ty}] box = Box{{items: []}}
	box.put({value})
	{ty} first = first_or(box.items, {value})
	int sum = 0
	for Item{id} item in items{id}(x) {{
		sum += add(item.last) + item.kind.weight()
	}}
	return \"{{first}} {{box}} {{sum}} {{items{id}(2)}}\"
}}
",
            constant = self.constant,
            fields = fields(self.fields),
            name = self.name,
        )
    }
}
