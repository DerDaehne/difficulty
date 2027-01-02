# Benchmarks

`run.sh` builds the three word-count programs (`wc.dif`, `wc.c`, `wc.py`) and `push.dif`,
generates a deterministic 10 MB text with `gen.py` (into a temp directory, never in the
repo), checks that the three outputs are byte-identical, and prints the median of 5 wall-clock runs.

It then compares three programs with the same program in C (best of 7 runs, in turns): `fib` (calls),
`sieve` (reads and writes in a list) and `orbit` (`f64`). Both must print the same.

```sh
nix develop -c nix shell nixpkgs#python3 -c bench/run.sh
```

A word is a run of ASCII letters, lower-cased; the top 20 are printed by count descending,
then alphabetically, followed by `total N distinct M`.

## Other languages and compilers

Each script says at its top how to call it; the results are in `docs/measurements.md`.

- `csv.sh`: 100 MB of CSV against Python and Go.
- `http.sh`: 1 and 100 requests to a server on the same machine against Python, curl and Go.
- `start.sh`: how long `dif run` takes with gcc and with tcc.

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
time and costs little speed, and they compile only the program's own code (below).

## What `dif run` and `dif test` compile

Only the program's own code. The runtime is compiled once with `-O2` when `dif` is built, and
linked (`DIF_RT_SHARED` in `rt/dif_rt.h`); only its few functions marked `DIF_HOT` are inlined into
the program. If that object does not fit, `dif` compiles the runtime along (`DIF_QUICK_BUILD`), the
"before" columns here. CPU time (user+sys) of the C compiler including the link step, in seconds,
median of 7 runs taking turns, with other work on the machine (load 6 to 8):

| Program | gcc before | gcc | clang before | clang |
|---|---|---|---|---|
| `examples/kino.dif` | 0.39 | 0.24 | 0.30 | 0.21 |
| `eval/tasks/records/ref.dif` | 0.32 | 0.17 | 0.27 | 0.18 |
| `examples/textparser.dif` | 0.33 | 0.21 | 0.26 | 0.19 |
| `examples/wordcount.dif` | 0.29 | 0.15 | 0.25 | 0.17 |

The whole `dif run` with gcc, wall time in the same runs: `kino.dif` 0.39 before, 0.24 now;
`wordcount.dif` 0.31 before, 0.16 now. Dense generated code (`build_time.sh`), median of 3:
346 lines 0.71 before, 0.42 now; 949 lines 1.26 before, 1.05 now.

Speed of the program built with gcc 16.2.0, `wc.dif` with 10 MB, wall time in ms, median of 7:
78 before, 73 now.

## Large programs in parts

From 40 KB of C on (the runtime not counted), about 220 dense lines, `dif run` and `dif test`
compile a program in 2, 4, 8 or 16 parts at the same time: at least 20 KB each, never more parts
than cores, and never more C compilers than cores in all. With its store `dif run` divides them in
another way, see below; the numbers here are without it. Files that `dif test` compiles at the same
time share the cores by their size. `dif build` compiles one file.

The whole `dif run` with gcc 16.2.0 on 8 cores with 16 threads, wall time and CPU time in seconds,
medians of 5 to 11 runs taking turns (10 871 lines before: one run). Other work used the machine: load
7 to 12, for 465 and 894 lines 19 to 23. At load 14 to 16, 2 941 lines took 0.57 s and 10 871 lines
1.67 s:

| Program | Lines | Parts | Wall before | Wall | CPU before | CPU |
|---|---|---|---|---|---|---|
| `examples/hello.dif` | 3 | 1 | 0.09 | 0.09 | 0.09 | 0.09 |
| `examples/kino.dif` | 206 | 1 | 0.25 | 0.26 | 0.25 | 0.25 |
| dense | 465 | 4 | 0.52 | 0.24 | 0.52 | 0.76 |
| dense | 894 | 8 | 0.88 | 0.29 | 0.87 | 1.62 |
| dense | 2 941 | 16 | 2.70 | 0.51 | 2.64 | 4.94 |
| dense | 10 871 | 16 | 9.77 | 1.34 | 9.68 | 14.5 |
| 1 000 small functions | 11 004 | 16 | 3.53 | 0.91 | 3.50 | 5.89 |

Why these numbers: reading the runtime costs every part about 0.06 s of CPU time. 465 lines take
0.33 s in 2 parts, 0.25 in 4 and 0.23 in 8, but 8 need half as much CPU time again. 10 871 lines took
2.0 s in 8 parts, 1.6 in 16 and 1.9 in 32 (load 15 to 18). `DIF_PARTS=<n>` sets the number for such measurements.

Peak memory of all C compilers together (PSS): 160 MB before and 371 MB now for 2 941 lines, 333 and
630 MB for 10 871 lines, 514 and 662 MB for `dif test` with four files of 2 945 lines.

How little of the C a small change of the program changes (10 871 dense lines, or six modules of
1 798 lines; 16 parts, 3 798 C functions without those of the runtime):

| Change | Functions before | Functions | Parts before | Parts |
|---|---|---|---|---|
| another constant in a function | 1 | 1 | 1 | 1 |
| a line in the middle | 425 | 1 | 16 | 2 |
| a comment line at the top | 946 | 0 | 16 | 1 |
| an unused struct at the top | 853, and 474 with a new name | 0 | 16 | 1 |
| a line in one of six modules | 338 | 1 | 16 | 2 |

The first part changes with every line: it has the table with the start of each declaration, from
which the C of a function counts its lines.

Speed of the program, one file and 16 parts, CPU time in ms, median of 5: `wc.dif` with 10 MB 71 and
71; 60 million rounds of small functions, methods and comparisons in different parts 240 and 237.

## An unchanged program

`dif run` keeps the finished program in the user's cache folder. The whole `dif run` with gcc
16.2.0, wall time in ms, medians of 40 runs taking turns (dense: 11), load 9 to 24:

| Program | Lines | Without the store | First run | Second run |
|---|---|---|---|---|
| `examples/hello.dif` | 3 | 88 | 93 | 3 |
| `examples/kino.dif` | 206 | 250 | 252 | 6 |
| dense | 10 871 | 1 498 | 1 542 | 84 |

The first run asks the C compiler for the files it uses, about 5 ms more than asking for the version.
What remains in the second run is checking and writing the C. `XDG_CACHE_HOME=/dev/null` turns the
store off for measurements.

## A small change

`dif run` also keeps the object file of each part of a program with 40 KB of C or more. The whole
C of a part is its key, so only parts with another text are compiled. A part is what has a hash of the
name with the same first bits, and it is divided when it has more than 32 KB of functions: no other
part moves. The whole `dif run` with gcc 16.2.0 on 8 cores with 16 threads, wall time in ms,
medians of 9 to 41 runs taking turns, load 6 to 15:

| Program | Lines | Files | First run before | First run | Change before | Body of a function | Line at the top | New function in the middle |
|---|---|---|---|---|---|---|---|---|
| `examples/hello.dif` | 3 | 1 | 81 | 81 | | | | |
| `examples/kino.dif` | 206 | 1 | 223 | 223 | | | | |
| dense | 894 | 9 | 253 | 257 | 242 | 204 | | |
| dense | 2 885 | 25 | 410 | 487 | 421 | 213 | | |
| dense | 10 871 | 90 | 1 227 | 1 592 | 1 222 | 319 | 181 | 307 |

The first run of a large program is slower because each part reads the runtime again: 20.0 s of
CPU time in place of 14.1. With at most 48 KB in a part the first run took 1.44 s and the change of a body
0.36 s, with 64 KB 1.33 and 0.41 (32 KB in the same runs: 1.54 and 0.33). Of the 319 ms about 80
are checking and writing the C, the rest is mostly the C compiler for one part, then linking. An unchanged
program takes 80 ms as before. The first run fills 22 MB of the store.

How many of the 89 parts of the dense program are compiled after one random change of it, besides
the small file with the lines and the names of the files:

| Change | Changes | Mean | More than two |
|---|---|---|---|
| another number in a function | 200 | 1.0 | 0 |
| an empty line in a function | 200 | 0.7 | 0 |
| a new statement in a function | 191 | 1.0 | 0 |
| a new function | 200 | 1.0 | 0 |
| a function moved to the end | 179 | 0.0 | 0 |
| a new struct with a function that prints it | 200 | 2.1 | 13 |
| a new field in a struct | 49 | 4.2 | 48 |
| two variants of an enum exchanged | 38 | 3.7 | 37 |

A function of up to 300 bytes of C is copied into each part that calls it. When such a function of
the whole program changes or gets longer, all these parts are compiled: 35 of 89 in one of 60 other
new statements.
