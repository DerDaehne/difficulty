<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg">
    <img src="assets/logo-light.svg" width="112" height="112" alt="difficulty: a C whose open side is closed by a stroke">
  </picture>
</p>

<h1 align="center">difficulty</h1>

<p align="center"><b>Only the name is difficult.</b><br>
A small compiled language that reads like C and tells you what went wrong.</p>

<p align="center"><a href="https://github.com/DerDaehne/difficulty/actions/workflows/test.yml?query=branch%3Amain"><img src="https://github.com/DerDaehne/difficulty/actions/workflows/test.yml/badge.svg?branch=main" alt="Tests on main"></a></p>

<p align="center"><a href="https://derdaehne.github.io/difficulty/">Web page</a> ·
<a href="https://derdaehne.github.io/difficulty/tutorial/">Tutorial: a small robot</a> ·
<a href="README.de.md">Deutsch</a></p>

difficulty looks like C: the type comes first, blocks stand in `{ }`, and what you build is one small
native program. There are no pointers but values, and no `null` but `?T`. Errors are part of the type.
A number that grows too big stops the program instead of wrapping around. A call that changes an
argument says `mut`, and so does a method that changes its value. Each message of the compiler names
the rule and the place, and most say what to write instead.

## Install

difficulty runs on Linux. It turns your program into C, so it needs gcc or clang:
`sudo apt install gcc libc6-dev` on Debian and Ubuntu, `sudo dnf install gcc` on Fedora,
`sudo pacman -S gcc` on Arch. With Nix you need nothing else.

A third compiler, tcc, is used only if you ask for it: `CC=tcc dif run main.dif`. It does not optimise, so
a changed program starts sooner but then runs slower, up to about eight times where it computes a lot.
That is worth it while you write and try things out; build the finished program with gcc or clang.

### From the archive

For x86_64; on a 64-bit ARM machine write `aarch64` in place of `x86_64`.

```sh
curl -LO https://github.com/DerDaehne/difficulty/releases/download/v0.4.0/dif-0.4.0-x86_64-linux.tar.gz
curl -LO https://github.com/DerDaehne/difficulty/releases/download/v0.4.0/SHA256SUMS
sha256sum --check --ignore-missing SHA256SUMS
tar xzf dif-0.4.0-x86_64-linux.tar.gz
install -D dif-0.4.0-x86_64-linux/dif ~/.local/bin/dif
```

`dif` is a single file. If the terminal does not find it afterwards, add `~/.local/bin` to your `PATH`:
`export PATH="$HOME/.local/bin:$PATH"`, also in the start file of your shell.

### With Nix

Run a program (`hello.dif` comes below) without installing `dif`:

```sh
nix run github:DerDaehne/difficulty -- run hello.dif
```

Install it:

```sh
nix profile install github:DerDaehne/difficulty
```

This needs flakes (`experimental-features = nix-command flakes`). If you have no C compiler, the package
uses its own gcc.

### From source

With a current Rust:

```sh
git clone https://github.com/DerDaehne/difficulty
cd difficulty
cargo build --release
install -D target/release/dif ~/.local/bin/dif
```

## Your first program

Write a file `hello.dif` and start it:

```sh
echo 'void main(): print("hello")' > hello.dif
dif run hello.dif               # compile and start
dif build hello.dif -o hello    # write a native program
./hello
```

The [tutorial](https://derdaehne.github.io/difficulty/tutorial/) goes on from here: a small robot in
six chapters, about half an hour. In [part 2](https://derdaehne.github.io/difficulty/tutorial/ask/) it asks an AI.

## A tour

### Familiar at first sight

The type stands before the name. No semicolons, no parentheses around conditions, `{…}` inside text.

```dif
const int LIMIT = 10

int square(int n): n * n

void main() {
	int total = 0
	for int i in range(1, LIMIT) {
		if i % 2 == 0: continue
		total += square(i)
	}
	print("sum of odd squares below {LIMIT}: {total}")
}
```

### Values, not pointers; changes say `mut`

Assignment copies. A function changes an argument only if it takes it as `mut` and the call says
`mut`. Methods are functions that belong to a `struct`; there are no classes.

```dif
struct Point {
	int x
	int y = 0
}

void shift(mut Point p, int dx): p.x += dx

int Point.sum(): self.x + self.y

void main() {
	Point a = Point{x: 1}
	Point b = a
	shift(mut b, 5)
	print("{a} {b} {b.sum()}")
}
```

Output: `Point{x: 1, y: 0} Point{x: 6, y: 0} 6`.

If the call lacks the `mut`, the compiler shows what to write:

```dif error R6
struct Point {
	int x
}

void shift(mut Point p, int dx) {
	p.x += dx
}

void main() {
	Point b = Point{x: 1}
	shift(b, 5)
	print(b)
}
```

```
main.dif:11:8: error[R6]: `shift` changes its `p`; pass it as mut
  hint: shift(mut b, 5)
```

### No `null`: what may be missing says so in its type

`?int` is a number or `none`. You reach the number only by dealing with the other case.

```dif
?int half(int n) {
	if n % 2 != 0: return none
	return n / 2
}

void main() {
	print(half(8))
	print(half(7) ?? -1)
}
```

Output: `some(4)`, `-1`.

### Errors are part of the type

`int|ParseErr` is a number or an error. `try` hands the error to the caller, `??` puts a value in its
place, `switch` handles both cases. Ignoring such a result does not compile.

```dif
enum ParseErr {
	Empty
	TooBig(int n)
}

int|ParseErr parse_amount(int raw) {
	if raw == 0: return err Empty
	if raw > 100: return err TooBig(raw)
	return raw
}

int|ParseErr total(int a, int b): try parse_amount(a) + try parse_amount(b)

void main() {
	print(total(5, 7))
	print(total(5, 0))
	switch parse_amount(200) {
	case ok n: print("ok {n}")
	case err e: print("error: {e}")
	}
}
```

Output: `ok(12)`, `err(ParseErr.Empty)`, `error: ParseErr.TooBig(200)`.

### Every case is covered

An `enum` may carry values. A `switch` has to cover every variant, or the program does not compile.
A case never falls through into the next one.

```dif
enum Shape {
	Square(int side)
	Rect(int w, int h)
	Dot
}

int area(Shape s): switch s {
case Square(side): side * side
case Rect(w, h): w * h
case Dot: 0
}

void main(): print(area(Rect(3, 4)))
```

### It stops instead of guessing

An overflow ends the program and names the place. If you want to count modulo 2⁶⁴, you write so:
`a.wrap_add(b)`, `a.wrap_sub(b)`, `a.wrap_mul(b)`. Expressions always run from left to right.

```dif panic "integer overflow in +"
int big = 9223372036854775807
print(big.wrap_add(1))
print(big + 1)
```

```
-9223372036854775808
panic: integer overflow in +: 9223372036854775807 + 1 (main.dif:4:12)
```

### Messages that end in a fix

A message names the rule (here R13), the place and a way out. Habits from other languages (`var x = 5`,
`i++`, `elif`) get a hint with the spelling of difficulty. `dif fix` applies the fixes that a message
brings along, and `dif check --json` writes the messages for programs.

```dif error R13
int square(int n) {
	return n * n
}

void main() {
	square(3)
}
```

```
main.dif:6:2: error[R13]: result of `square(3)` is never used
  hint: use it, or discard it explicitly with `_ = square(3)`
```

### Tests are part of the language

A `test` stands next to the code it checks. `dif test` runs each one in a process of its own and shows
the value of each part when it fails. Tests that pass are only counted (`--all` lists them too).

```dif test
int add(int a, int b): a + b

test "addition" {
	assert(add(2, 3) == 5)
}

test "wrong sum" {
	int a = 2
	assert(a + 2 == 5)
}
```

```
FAIL main.dif:7 test "wrong sum"
    main.dif:9:2: assertion failed: a + 2 == 5
        a + 2 = 4
test result: 1 passed, 1 failed
```

### Small and native

gcc or clang turns the generated C11 into a native program, without a virtual machine and without a
garbage collector. "Hello, world" has 14 KB (stripped, linked against the libc of the system). Memory is
handled by values, reference counts and copy-on-write ([measurements](docs/measurements.md), in German).

## Commands

```sh
dif check main.dif          # syntax, names, types
dif fix main.dif            # apply the fixes of the messages (also rewrites older code)
dif fmt main.dif            # bring it into the one layout (--check only looks)
dif run main.dif [args]     # compile and start
dif build main.dif -o prog  # write a native program
dif test                    # run all test blocks below the current folder
dif doc json                # look up a module, a type or a method (`dif doc` lists them)
```

`dif run` keeps finished programs in `~/.cache/dif` (or `$XDG_CACHE_HOME/dif`) and starts an unchanged
program from there, without the C compiler. Of larger programs it also keeps the compiled parts, and
after a change it compiles only the parts that changed. The folder grows to 200 MB at most, `dif` cleans
it up itself, and you can delete it at any time. The other commands do not use it.

## State

Early, but usable. Before 1.0, a new version may ask you to change your code; `dif fix` makes many of
these changes. The [changelog](CHANGELOG.md) lists what is there.

- **The language:** everything in the tour, and lists, maps, integers from `i8` to `u64`, `f64`, Unicode
  text, generics, functions as values, modules, and simple C functions through `extern`.
- **The standard library:** files and standard input (`io`, `os`), folders (`fs`), other programs (`process`), JSON (`json`),
  tables (`csv`), options and help of a program (`cli`), clock and dates (`time`), random numbers (`random`),
  data from the web and to it (`http`, with https; it does not notice a certificate that was revoked before it expires),
  secrets that are never printed (`secret`), maths (`math` and the methods of `f64`).
  Reading 100 MB of CSV into structs took 0.5 s, and 2.7 s in Python ([measurements](docs/measurements.md), in German).
- **Missing:** servers and sockets, threads, and C libraries that work with pointers.
- **Systems:** Linux on x86_64 and aarch64. Nobody has checked others.

Next come the keys of the terminal, then C libraries through their header
files. The specification ([docs/spec.md](docs/spec.md)) and the roadmap ([PLAN.md](PLAN.md)) are in German.

## Editors

Highlighting, indentation and comments for Vim, Neovim, Emacs and VS Code, and a Tree-sitter grammar for
Neovim, Helix and Emacs: [editors/README.md](editors/README.md) has the commands.

## For tools and AI agents

There is one way to write each thing, and most messages bring a fix. [llms.txt](llms.txt) describes the
language on a few pages, short enough for a prompt; `dif llms` prints the one that belongs to your compiler.
`dif doc json.decode` shows a signature with its comment, so no name has to be guessed. `eval/` measures how well language models solve
tasks with it ([eval/README.md](eval/README.md)).

## Working on the compiler

`dif` is written in Rust and has no dependencies.

```sh
nix develop          # rustc, cargo, clippy, rustfmt, gcc, clang, tcc
cargo test
cargo run -- run examples/fib.dif
cargo run -- test examples/ledger.dif
```

The logo is a C whose open side is closed by a stroke. Together they make a d.

License: [MIT](LICENSE). `dif` contains parts of [Mbed TLS](mbedtls/README.md) under
[Apache-2.0](mbedtls/src/LICENSE), and so does every program with `std.http`: pass that text on with it.
