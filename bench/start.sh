#!/usr/bin/env bash
# How long `dif run` takes with gcc and with tcc, and how long what they built runs.
# Usage, on a quiet machine: bench/start.sh <dif program> <tcc program> <new empty work folder>
# Each time is the median of RUNS (5) runs in ms, from the start of the command to its end.
set -euo pipefail
here=$(dirname "$(realpath "$0")"); dif=$(realpath "$1"); tcc=$(realpath "$2"); runs=${RUNS:-5}
mkdir "$3"; cd "$3"

once() { # the program has no input, and a wrong exit code is not what is measured
	local start end
	start=$(date +%s%N); "$@" </dev/null >/dev/null 2>&1 || true; end=$(date +%s%N)
	echo $(((end - start) / 1000))
}
median() { sort -n | awk '{ms[NR] = $1 / 1000} END {printf "%.1f", ms[int((NR + 1) / 2)]}'; }
many() { for _ in $(seq "$runs"); do once "$@"; done | median; }
first() { # a new store for each run
	for _ in $(seq "$runs"); do XDG_CACHE_HOME=$(mktemp -d "$PWD/store.XXXX") once "$@"; done | median
}
again() {
	local store; store=$(mktemp -d "$PWD/store.XXXX")
	XDG_CACHE_HOME=$store once "$@" >/dev/null
	XDG_CACHE_HOME=$store many "$@"
}

cp "$here/../examples/kino.dif" "$here/../site/tutorial/8/robot.dif" "$here"/{fib,sieve,wc}.dif .
DIF=$dif "$here/build_time.sh" write 10000 "$PWD/big.dif" >/dev/null
awk 'BEGIN {
	srand(42)
	for (i = 0; i < 1000000; i++)
		printf "%c%c%c%s", 97 + int(rand() * 26), 97 + int(rand() * 26), 97 + int(rand() * 9), i % 10 == 9 ? "\n" : " "
}' > text.txt

for program in kino robot big; do
	for cc in gcc "$tcc"; do
		echo "$program $(basename "$cc"): first start $(CC=$cc first "$dif" run $program.dif), unchanged $(CC=$cc again "$dif" run $program.dif)"
	done
done
# the program itself, started by `dif run` from the store
for program in fib sieve wc; do
	for cc in gcc "$tcc"; do
		export CC=$cc XDG_CACHE_HOME=$PWD/kept
		input=/dev/null; [ $program != wc ] || input=text.txt
		"$dif" run $program.dif <$input >/dev/null
		echo "$program $(basename "$cc"): $(many bash -c '"$0" run "$1" <"$2"' "$dif" $program.dif $input)"
	done
done
