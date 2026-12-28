#!/usr/bin/env bash
# Times the steps of `dif build` and `dif run` on generated programs. No compiler change needed.
#   nix develop -c bench/build_time.sh [lines...]      (default: 1 1000 3000 10900)
#   nix develop -c nix shell nixpkgs#python3 -c bench/build_time.sh runtime
#   bench/build_time.sh write LINES FILE          (only writes the program)
# CC picks the C compiler, RUNS the runs per step (5), DIF the compiler binary, KEEP=<dir> keeps the programs.
# Output per step: first run, minimum, median (ms), (median-minimum)/minimum in percent.
set -eu -o pipefail
cd "$(dirname "$0")/.."
DIF=$(realpath "${DIF:-target/release/dif}")
CC=${CC:-cc}
RUNS=${RUNS:-5}
T=$(mktemp -d)
trap 'rm -rf -- "$T"' EXIT
export TMPDIR=$T

# Four kinds of units, used in turn; names and constants differ per unit, so every unit is new code
# and every generic is instantiated with a new type.
inventory() {
	cat <<DIF

enum Grade$1 {
	Low
	Mid(int score)
	High(int score, str note)
}

struct Item$1 {
	str name
	int amount
	[]str tags = []
}

int Item$1.weight() {
	return self.amount * $(($1 % 7 + 2)) + self.name.len()
}

Grade$1 grade$1(int score) {
	if score < $(($1 % 13 + 5)) {
		return Grade$1.Low
	}
	if score < $(($1 % 17 + 40)) {
		return Grade$1.Mid(score)
	}
	return Grade$1.High(score, "top $1")
}

Item$1!ParseErr parse$1(str line) {
	[]str parts = line.split(" ")
	if parts.len() != 2 {
		return err(ParseErr.BadLine(line))
	}
	int amount = try parts[1].parse_int() or ParseErr.BadAmount(parts[1])
	return Item$1{name: parts[0], amount: amount}
}

int unit$1(int seed) {
	map[str]int sums = {}
	for str line in ["apple {seed}", "pear $1", "apple 4", "broken"] {
		switch parse$1(line) {
		case ok(item):
			sums.add(item.name, item.weight())
		case err(e):
			sums.add("errors", 1)
		}
	}
	[]Item$1 items = []
	for str name, int amount in sums {
		items.push(Item$1{name: name, amount: amount})
	}
	items.sort_by(bool(Item$1 a, Item$1 b) { return a.amount > b.amount })
	Stack[Item$1] stack = Stack{items: items}
	int total = 0
	while stack.size() > 0 {
		Item$1 top = stack.pop() ?? Item$1{name: "none", amount: 0}
		switch grade$1(top.amount) {
		case Grade$1.Low:
			total += 1
		case Grade$1.Mid(score):
			total += score % 100
		case Grade$1.High(score, note):
			total += note.len() + score % 10
		}
	}
	return total
}
DIF
}

geometry() {
	cat <<DIF

enum Shape$1 {
	Square(f64 side)
	Rect(f64 w, f64 h)
	Circle(f64 radius)
	Dot
}

struct Point$1 {
	int x
	int y = $(($1 % 5))
}

Point$1 Point$1.moved(int dx, int dy) {
	Point$1 q = self
	q.x += dx
	q.y += dy
	return q
}

void Point$1.scale(mut self, int factor) {
	self.x *= factor
	self.y *= factor
}

f64 area$1(Shape$1 s) {
	switch s {
	case Shape$1.Square(side):
		return side * side
	case Shape$1.Rect(w, h):
		return w * h
	case Shape$1.Circle(radius):
		return radius * radius * 3.14159
	case Shape$1.Dot:
		return 0
	}
}

int unit$1(int seed) {
	[]Shape$1 shapes = [Shape$1.Square(2.5), Shape$1.Dot]
	[]Point$1 path = []
	for int i in range(8) {
		shapes.push(Shape$1.Rect(f64(i), $(($1 % 9 + 1))))
		shapes.push(Shape$1.Circle(f64(seed % 10 + i)))
		Point$1 p = Point$1{x: i}
		p.scale(i % 3 + 1)
		path.push(p.moved(seed % 4, $(($1 % 11))))
	}
	f64 sum = 0
	for Shape$1 s in shapes {
		sum += area$1(s)
	}
	Pair[int, str] best = Pair{first: 0, second: "none"}
	for int i, Point$1 p in path {
		int dist = p.x * p.x + p.y * p.y
		if dist > best.first {
			best = Pair{first: dist, second: "point {i} of $1"}
		}
	}
	[]Point$1 far = path.filter(bool(Point$1 p) { return p.x > $(($1 % 6)) })
	print_if(sum < 0, "{best} {far}")
	return int(sum.floor()) % 1000 + best.first + far.len()
}
DIF
}

words() {
	cat <<DIF

struct Report$1 {
	str title
	map[str]int counts
	int longest = 0
}

bool is_word$1(rune r) {
	return (r >= 'a' && r <= 'z') || (r >= 'A' && r <= 'Z') || r == '_'
}

[]str split_words$1(str text) {
	[]str found = []
	str word = ""
	for rune r in text.runes() {
		if is_word$1(r) {
			word += str(r)
		} else if word != "" {
			found.push(word.lower())
			word = ""
		}
	}
	if word != "" {
		found.push(word.lower())
	}
	return found
}

Report$1 analyse$1(str text) {
	Report$1 report = Report$1{title: "text $1", counts: {}}
	for str w in split_words$1(text) {
		report.counts.add(w, 1)
		report.longest = report.longest.max(w.len())
	}
	return report
}

int unit$1(int seed) {
	Report$1 r = analyse$1("the quick fox_$1 jumps over the lazy dog, {seed} times; The End")
	[]str keys = r.counts.keys()
	keys.sort()
	[]str lines = []
	for str k in keys {
		lines.push("{k.pad_right(12)} {r.counts[k] ?? 0}")
	}
	str joined = lines.join(", ").upper()
	Stack[str] seen = Stack{items: keys}
	seen.push(joined.slice(0, (10).min(joined.len())))
	?str last = seen.pop()
	if joined.contains("FOX") && joined.starts_with("$(($1 % 10))") {
		print("{r} {last}")
	}
	return r.longest + seen.size() + joined.len() % 97
}
DIF
}

jobs() {
	cat <<DIF

enum State$1 {
	Waiting
	Running(int left)
	Done(str result)
}

struct Job$1 {
	int id
	State$1 state = State$1.Waiting
	int(int) cost
}

State$1 step$1(State$1 s, int budget) {
	switch s {
	case State$1.Waiting:
		return State$1.Running(budget)
	case State$1.Running(left):
		if left <= $(($1 % 4 + 1)) {
			return State$1.Done("ok after $1")
		}
		return State$1.Running(left / 2)
	case State$1.Done(result):
		return s
	}
}

int apply$1([]Job$1 jobs, int start) {
	int total = start
	for Job$1 job in jobs {
		total += job.cost(job.id)
	}
	return total
}

int unit$1(int seed) {
	int factor = seed % 5 + $(($1 % 3))
	[]Job$1 queue = []
	for int i in range(6) {
		queue.push(Job$1{id: i, cost: int(int x) { return x * factor }})
	}
	int rounds = 0
	int i = 0
	while i < queue.len() {
		queue[i].state = step$1(queue[i].state, $(($1 % 50 + 20)))
		switch queue[i].state {
		case State$1.Done(result):
			i += 1
		default:
			rounds += 1
		}
	}
	Pair[int, int] both = Pair{first: rounds, second: apply$1(queue, $1)}
	return both.first + both.second % 1000
}
DIF
}

# program LINES FILE: whole units until the next one would pass LINES; 1 gives a one-line program.
program() {
	if [ "$1" -le 1 ]; then
		echo 'void main() { print("x") }' >"$2"
		return
	fi
	cat >"$2" <<'DIF'
// Generated by bench/build_time.sh.
enum ParseErr {
	BadLine(str line)
	BadAmount(str text)
}

struct Pair[A, B] {
	A first
	B second
}

struct Stack[T] {
	[]T items
}

void Stack[T].push(mut self, T x) {
	self.items.push(x)
}

?T Stack[T].pop(mut self) {
	return self.items.pop()
}

int Stack[T].size() {
	return self.items.len()
}

void print_if(bool yes, str text) {
	if yes {
		print(text)
	}
}
DIF
	local n=0 kinds=(inventory geometry words jobs) lines
	lines=$(wc -l <"$2")
	while :; do
		"${kinds[n % 4]}" "$n" >"$T/unit"
		# +1 for the call in main, +6 for main itself
		if [ $((lines + $(wc -l <"$T/unit") + n + 7)) -gt "$1" ] && [ "$n" -gt 0 ]; then break; fi
		cat "$T/unit" >>"$2"
		lines=$((lines + $(wc -l <"$T/unit")))
		n=$((n + 1))
	done
	{
		printf '\nvoid main() {\n\tint total = 0\n'
		for ((i = 0; i < n; i++)); do printf '\ttotal += unit%d(%d)\n' "$i" "$i"; done
		printf '\tprint(total)\n}\n'
	} >>"$2"
}

if [ "${1:-}" = write ]; then
	program "$2" "$3"
	exit
fi

now() { echo "${EPOCHREALTIME/[.,]/}"; }

# measure NAME COMMAND...: RUNS runs, output discarded, a failing run stops the script.
measure() {
	local name=$1 times=() s i
	shift
	for ((i = 0; i < RUNS; i++)); do
		s=$(now)
		"$@" >/dev/null
		times+=($(($(now) - s)))
	done
	printf '%s\n' "${times[@]:1}" "${times[0]}" | awk -v lines="$lines" -v name="$name" '
		{ v[NR] = $1 }
		END {
			first = v[NR]
			for (i = 2; i <= NR; i++) for (j = i; j > 1 && v[j] < v[j-1]; j--) { t = v[j]; v[j] = v[j-1]; v[j-1] = t }
			med = v[int((NR + 1) / 2)]
			printf "%s\t%s\t%.1f\t%.1f\t%.1f\t%.0f\n", lines, name, first / 1000, v[1] / 1000, med / 1000, 100 * (med - v[1]) / v[1]
		}'
}

# A "C compiler" that only keeps the C file: `dif build` then stops after writing C.
cat >"$T/keep-c" <<'SH'
#!/bin/sh
[ "$1" = --version ] && exit 0
while [ $# -gt 0 ]; do
	case $1 in -o) out=$2; shift ;; *.c) c=$1 ;; esac
	shift
done
cp "$c" "$out"
SH
# The real compiler with another optimisation level in place of the one `dif` picks.
for o in 0 1 2; do
	cat >"$T/cc-O$o" <<SH
#!/usr/bin/env bash
exec "$CC" "\${@/#-O[012]/-O$o}"
SH
done
chmod +x "$T/keep-c" "$T"/cc-O[012]

# `runtime`: how fast the built program is at each level (needs python3 for the input of wc.dif).
if [ "${1:-}" = runtime ]; then
	lines=-
	printf 'int fib(int n) {\n\tif n < 2 {\n\t\treturn n\n\t}\n\treturn fib(n - 1) + fib(n - 2)\n}\n\nvoid main() {\n\tprint(fib(30))\n}\n' >"$T/fib.dif"
	python3 bench/gen.py 10000000 >"$T/text.txt"
	for o in 2 1 0; do
		CC="$T/cc-O$o" "$DIF" build bench/wc.dif -o "$T/wc$o"
		CC="$T/cc-O$o" "$DIF" build "$T/fib.dif" -o "$T/fib$o"
		measure "wc.dif -O$o" sh -c "$T/wc$o <$T/text.txt"
		measure "fib(30) -O$o" "$T/fib$o"
	done
	exit
fi

flags=(-std=c11 -fno-strict-aliasing -ffp-contract=off)
printf 'lines\tstep\tfirst\tmin\tmedian\tspread%%\n'
for size in "${@:-1 1000 3000 10900}"; do
	for n in $size; do
		program "$n" "$T/p$n.dif"
		lines=$(wc -l <"$T/p$n.dif")
		[ -z "${KEEP:-}" ] || cp "$T/p$n.dif" "$KEEP/"
		measure "check" "$DIF" check "$T/p$n.dif"
		measure "check+emit C" env CC="$T/keep-c" "$DIF" build "$T/p$n.dif" -o "$T/p.c"
		echo "# C: $(wc -l <"$T/p.c") lines, $(wc -c <"$T/p.c") bytes"
		for o in 2 1 0; do
			measure "cc -O$o" "$CC" "${flags[@]}" "-O$o" -c -o "$T/p$o.o" "$T/p.c"
			measure "link -O$o" "$CC" -s -o "$T/exe$o" "$T/p$o.o" -lm
			measure "start -O$o" "$T/exe$o"
		done
		for o in 2 1 0; do
			measure "dif run -O$o" env XDG_CACHE_HOME=/dev/null CC="$T/cc-O$o" "$DIF" run "$T/p$n.dif"
		done
		measure "dif build" env CC="$CC" "$DIF" build "$T/p$n.dif" -o "$T/out"
	done
done
