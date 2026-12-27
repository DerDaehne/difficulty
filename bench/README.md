# Benchmarks

`run.sh` builds the three word-count programs (`wc.dif`, `wc.c`, `wc.py`) and `push.dif`,
generates a deterministic 10 MB text with `gen.py` (into a temp directory, never in the
repo), checks that the three outputs are byte-identical, and prints the median of 5 wall-clock runs.

```sh
nix develop -c nix shell nixpkgs#python3 -c bench/run.sh
```

A word is a run of ASCII letters, lower-cased; the top 20 are printed by count descending,
then alphabetically, followed by `total N distinct M`.

## Build time

`build_time.sh` generates programs of a fixed shape (structs, enums, generics, lists, maps, text,
function literals; every unit is new code) and times the steps of `dif build` and `dif run`:

```sh
nix develop -c bench/build_time.sh 1 100 500 1000 3000 10900
nix develop -c nix shell nixpkgs#python3 -c bench/build_time.sh runtime
```

gcc 16.2.0, 16 cores, median of 5 runs in ms. The two largest sizes ran while other work used
the machine (load 5 to 17), so read them as rough values.

| Lines | `check` | check and write C | C compiler `-O2` | `-O1` | `-O0` | link |
|---|---|---|---|---|---|---|
| 1 | 2 | 10 | 65 | 66 | 99 | 36 |
| 104 | 2 | 11 | 510 | 323 | 189 | 32 |
| 465 | 4 | 13 | 1 092 | 682 | 300 | 31 |
| 949 | 6 | 17 | 1 895 | 1 106 | 446 | 30 |
| 2 941 | 15 | 30 | 4 487 | 2 822 | 1 180 | 32 |
| 10 871 | 67 | 127 | 17 414 | 11 118 | 3 874 | 38 |

The code is dense: a program of 10 900 lines with 1 000 small functions builds in 1.8 s
(`docs/measurements.md`, "Eigene Module"). The checked-in programs, `dif build` as a whole:

| Program | Lines | `-O2` | `-O1` | `-O0` |
|---|---|---|---|---|
| `examples/hello.dif` | 3 | 97 | 95 | 136 |
| `examples/shapes.dif` | 62 | 246 | 190 | 142 |
| `examples/wordcount.dif` | 72 | 824 | 453 | 190 |
| `examples/ledger.dif` | 85 | 293 | 268 | 158 |
| `eval/tasks/records/ref.dif` | 104 | 1 018 | 516 | 208 |
| `examples/textparser.dif` | 129 | 855 | 555 | 216 |
| `eval/tasks/calc/ref.dif` | 153 | 782 | 468 | 196 |
| `examples/kino.dif` | 206 | 858 | 558 | 255 |

Speed of the built program:

| Program | `-O2` | `-O1` | `-O0` |
|---|---|---|---|
| `wc.dif`, 10 MB | 64 | 69 | 188 |
| fib(30) | 4.7 | 5.4 | 6.6 |

`dif build` uses `-O2`; `dif run` and `dif test` use `-O1`, which saves about a third of the
time and costs little speed, and they also inline less (below).

## What `dif run` and `dif test` compile

They set `DIF_QUICK_BUILD`, so the runtime inlines only the few functions marked `DIF_HOT` in
`rt/dif_rt.h`. CPU time (user+sys) of the C compiler alone (`-c`), in seconds, median of 21 runs
taking turns, with other work on the machine (load 4 to 12):

| Program | gcc `-O1` | gcc as `dif run` | clang `-O1` | clang as `dif run` |
|---|---|---|---|---|
| `examples/kino.dif` | 0.51 | 0.34 | 0.31 | 0.25 |
| `eval/tasks/records/ref.dif` | 0.45 | 0.28 | 0.25 | 0.21 |
| `examples/textparser.dif` | 0.53 | 0.29 | 0.24 | 0.21 |
| `examples/wordcount.dif` | 0.42 | 0.25 | 0.24 | 0.20 |

Speed of the program built with gcc 16.2.0, wall time in ms, median of 11:

| Program | `-O1` | as `dif run` |
|---|---|---|
| `wc.dif`, 10 MB | 69 | 74 |
| fib(38) | 154 | 140 |
| sieve of Eratosthenes up to 3 000 000 | 39 | 37 |
