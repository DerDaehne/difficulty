# Changelog

Before 1.0, a new version may ask you to change your code. `dif fix` makes many of these changes for
you; what is left, the compiler reports with a hint.

## Unreleased

**Change your code**

`dif fix <folder>` makes the changes marked with ✓ in all files of your program. The others are yours to change.

- ✓ `assert` is the one way to check something, in a test as in the rest of the program: `expect(a == 3)` is `assert(a == 3)`, and
  `expect_panic("text", (): f(1))` is `assert_panic("text", (): f(1))`. A function of yours called `assert_panic` needs another
  name, which you choose.
- ✓ `some` is only a pattern (`case some n:`). Write the value alone: `?int x = some(3)` is `?int x = 3`, and `x == some 3` is
  `x == 3`. By hand where nothing else tells the type: for `print(some 3)` declare a variable first, `?int x = 3`.
- ✓ A function literal never names its return type: `[]int ys = xs.map(int(int x) { return x + 1 })` is
  `[]int ys = xs.map(int x { return x + 1 })`, or short `xs.map(int x: x + 1)`. By hand where nothing else tells the type: for
  `print(xs.map(f64(int x) { return 1 }))` declare a variable first, `[]f64 a = xs.map(int x: 1)`.
- ✓ A type with an error is written with `|`, which means "or" everywhere: `int!AgeErr` is `int|AgeErr`, `void!AppErr` is
  `void|AppErr`. `!` only means "not" now.
- ✓ The error type of `std.io` is called `io.Err`, like `csv.Err`, `json.Err` and the others: `io.IoErr` is `io.Err`, and
  `case io.IoErr.NotFound(path)` is `case io.Err.NotFound(path)`. An enum of yours called `IoErr` stays. By hand if a module of
  yours is called `io` too and has a public type `Err`: next to `use std.io as …` it needs another name, `use io as mine`.
- ✓ `typedef` is gone, a type has one name: with `typedef int(int) Step`, `map[str]Step` is now `map[str](int(int))`. `dif fix`
  with one file alone keeps a `pub typedef`, because another file may use it. By hand where the type cannot stand, as in
  `?Name` for a `?int`.
- ✓ `const` stands only outside of functions: inside, `const int K = 3` is `int K = 3`. By hand where the compiler calculated with
  the value beyond its type, as in `big + 1 - 1` with the largest `int`: a variable would overflow, so move the `const` out of
  the function.
- ✓ The constants of `std.time` are gone, a span of time is a number with a unit: `5 * time.SECOND` is `5s`, `time.SECOND` is
  `1s`, and `n * time.SECOND` is `n * 1s`. The same goes for `MILLISECOND`, `MINUTE`, `HOUR` and `DAY`.
- ✓ `process.Command` is gone: `process.Command{args: ["sort"], input: text}.run()` is `process.output(["sort"], input: text)`. By
  hand where the command is in a variable, or where its `limit` comes from one. This program

  ```dif snippet
  process.Command sort = process.Command{args: ["sort"], input: text, limit: 60 * time.SECOND}
  process.Output output = try sort.run() or NoAnswer
  ```

  becomes

  ```dif snippet
  process.Output output = try process.output(["sort"], input: text, limit: 60s) or NoAnswer
  ```

  No limit is now no `limit`; 0 ends the program with an error.
- `case Rect(height, width)` is an error where the enum says `Rect(f64 width, f64 height)`, because it gave each name the other
  value without a word. Write `case Rect(width, height)`. A name that no other value of the variant has is free, as before.
- A program that builds an `fs.Info` itself also gives its new field: `fs.Info{kind, size, mtime, mode: 0o644}`.
- **Results change** without a message: numbers written next to an `f64` are calculated as `f64`. `celsius * (9 / 5) + 32` gave
  132 for 100 degrees, because `9 / 5` was calculated as `int`; now it is 212. The same holds for `9 / 5 * celsius`,
  `half == 1 / 2`, `x *= 1 / 2`, `[half, 1 / 2]` and `9 / 5 * 1.0`. If you want the whole number, calculate it in an `int`
  variable first. An `int` variable next to an `f64` is an error as before.
- **Results change** without a message: an `io.Err` that a program prints is `Err.NotFound("a.txt")`, it was
  `IoErr.NotFound("a.txt")`. The sentence of `e.text()` stays as it was.
- **Results change** without a message when you compile: `io.copy_file(from, to)` no longer overwrites. If `to` is there, it stays
  and the call gives the error `File exists; replace: true overwrites it`. To overwrite as before, write
  `io.copy_file(from, to, replace: true)`. `dif fix` cannot do this for you: the old call is still valid, and nothing in a
  program says which of the two it means.
- `dif fmt` writes some functions shorter than before (see below), so `dif fmt --check` may fail until you run `dif fmt` once.

**The language**

- Functions have options: a parameter with a default may be left out of a call, or is written with its name.

  ```dif
  str connect(str host, int port = 443, bool tls = true): "{host}:{port} {tls}"

  connect("a.de")
  connect("a.de", tls: false)
  ```

  Arguments come first and have no name, so there is one way to write each call; `dif fix` adds and removes names.
- A span of time is a number with a unit: `time.sleep(20ms)`, `limit: 2min`, `span / 1ms`. The units are `ns`, `us`, `ms`, `s`,
  `min`, `h` and `d`, the value is an `int` in nanoseconds as before, and no `use std.time` is needed for it. A span that
  does not fit into an `int` is an error when you compile. Slips such as `5sec`, `5m`, `1.5s` or `2min30s` get the right form.
- A string may stand inside the `{…}` of a string, and so may braces: `"{xs.join(", ")}"`, `"{names.map(str n: "<{n}>").join("")}"`.
  Before, this needed a variable. `"{", x, "}"` stays an error: for the characters write `\{` and `\}`. A quote or a brace too
  many or too few in such a string is reported where it stands.
- Octal numbers are written with `0o`: `0o755`. `0755` stays an error, and its hint names both readings.
- A program whose output cannot be written says so and ends with exit code 1: `error: cannot write to stdout: No space left on
  device`. Before, the text was lost and the exit code was 0. A pipe that is closed (`| head`) ends the program as before.
- `case Rect(w, h): w * h` is a product also where the enum stands on one line, `enum Shape { Rect(int w, int h), Dot }`. It was
  read as the declaration of a pointer.
- The place tells a function literal what it returns also through `map` and through your own generic functions:
  `[]f64 a = xs.map(int x: 1)`. Before, this was a list of `int` and an error.
- `assert` works the same in a test and in a function that several tests share. A failed check in a test says
  `assertion failed: a + 2 == 5`, shows every value in full, and has the kind `assert` in `dif test --json`; the test ends there,
  as `expect` did.
- `x == 3` works where `x` may be missing (`?int`) or an error (`int!E`), in both orders: it is true only if there is a value
  and it is 3. A list or map literal takes its type from the other side: `xs == [1, none]`, or `xs == [1, 2]` for a `[]f64`.
- A `switch` can be the whole body of a function without a result: `void show(Shape s): switch s {`. `dif fmt` writes it so, and
  where every case only returns a value it writes `int area(Shape s): switch s {` with `case Dot: 0` instead of `case Dot: return 0`.

- An example in the comment right above a function is checked: `dif test` runs `// worth(3, 2.5) == 7.5` like a test and says how
  many examples there were. It is one line with one call and one value; for a method the value stands in front, as in
  `// Point{x: 1}.len() == 1`. A line that starts like an example and cannot be checked is an error of `dif test`, so none is
  skipped in silence. A call with the wrong number or type of arguments shows the first example of the function:
  `example: worth(3, 2.5) == 7.5`, or `"example"` in `dif check --json`. In `dif test --json` every entry has a `kind` now, `test` or `example`.

**Looking things up**

- `dif doc` lists the built-in types and the modules of the standard library, `dif doc json` shows all of one with signatures,
  comments and an example, `dif doc str.split` one entry. A wrong name gets a suggestion: ``there is no `jsn`; did you mean `json`?``
- `dif llms` prints the guide for language models that belongs to this compiler. It is shorter now: for the modules of the
  standard library it points to `dif doc`.

**The standard library**

- `std.http` gets data from the web and sends it: `str page = try http.get(url)` is the text, `Weather now = try http.get(url)` reads
  JSON, and `Answer a = try http.post(url, question, token: key, limit: 5s)` sends a value as JSON. Every request has a time limit
  for everything together, a status of 400 and above is an error, and no token or header follows a redirect to another server. It
  needs no program and no library.
- `https://` works in `std.http` with nothing to install: TLS 1.2 and 1.3 by Mbed TLS, which `dif` brings along. The certificate of
  the server is always checked, and its name; no option turns that off. What is wrong with it stands in the error, like `its
  certificate has expired`, and nothing of the request was sent then. Only programs with `std.http` contain the library, about
  250 KB. If the server refuses the connection, the error says so in words where its answer allows that. Its licence is Apache-2.0, the text is in the archive. A certificate that its issuer has revoked is not noticed.
- `std.csv` reads tables straight into a struct and writes them: `[]Sale sales = try csv.decode(text)`, `csv.encode(sales)`. The first
  row names the columns, `First Name` is the field `first_name`. `csv.parse` and `csv.write` have rows of texts. Every function
  takes another separator, for example for files from a German Excel: `csv.decode(text, separator: ';')`. Every error names its
  line and column.
- `json.decode(text, strict: true)` and `csv.decode(text, strict: true)` refuse a name that the type does not have, which is good
  for files that people write: ``line 1, column 17: `User` has no field "agee"; did you mean `age`?`` Without it such a name is
  skipped, as before, so a service may add fields.
- `std.cli` reads the command line into a struct and writes the help: `Options options = cli.options()`. A field without a default
  is an argument, one with a default is an option: `int max_size = 10` is `--max-size 5`. The comments above the fields are the
  text of `--help`. A wrong call ends with exit code 2 and one line that names the way out: ``there is no option `--lmit`; did
  you mean `--limit`?`` With an enum, each variant is a command with options of its own:
  `tasks add "buy milk" --urgent`. A field that no command line can fill is an error when you compile.
- `process.run` takes an input and a time limit: `try process.run(["sort"], input: text, limit: 5s)`. `process.output` takes the
  same and gives both outputs, stdout and stderr.
- `io.write_file` and `io.write_lines` set who may read and write the file: `io.write_file("key", key, mode: 0o600)`. Nobody else
  can read it at any moment, not even while it is written. `mode: 644` is an error, and `dif fix` writes `0o644`. `fs.info` tells
  the mode of a file: `info.mode == 0o600`.
- `fs.real_path` gives the absolute path without links, `.` and `..`: `try fs.real_path("../link")`. Two paths that lead to the
  same file give the same text.
- `fs.read_link` tells where a link points, also if nothing is there: `try fs.read_link("current")`.
- `std.secret` has a type for passwords and keys that is never printed: `secret.Text key = secret.env("API_KEY") ?? …`.
  `print(key)`, `"{key}"`, `assert` and every error show `***`, and `json`, `csv` and `cli` refuse the type when you compile. The
  text itself is `key.plain`. A failed `assert(key.plain == other)` hides both sides. What it does not do: a copy of `key.plain`
  is an ordinary `str`, the memory is not wiped, and other users of the computer can see the arguments of a program.
- `io.copy_file` never overwrites anything unless you write `replace: true`, not even a file that another program makes at the
  same moment.

**Messages**

- A method written inside its struct or enum, as in Java, C++ or Python, gets a message that shows the finished head,
  `int Cart.total()`, and `dif fix` moves it behind the struct with its comment. A `;` behind a field goes away too.
- The hints for `x == ok 3` now name a way that compiles, `assert` without parentheses says so (and `dif fix` adds them), and types of the standard library are written as the program writes them.
- `elif` in an `if` used as a value now gets the same message as in a statement, and `dif fix` writes `else if`.
- Where `try` cannot pass an error on, the hint now names a variant of your error type and the line to write, instead of `E.V(…)`; without a fitting variant it says what to add.
- Forms of other languages get the right form as a hint, and `dif fix` writes it: `Point{x: 1}` for `Point(x: 1)` and for
  `Point p = {x: 1}`, `xs.push(4)` for `xs.append(4)`, `xs.add(4)` and `xs += [4]`, and braces for `if c: a() else: b()`.
- `Cell(v: 1)` for a generic struct gets the hint `write Cell{v: 1}`, as other structs do; it was called an unknown name.
- A failed `assert` leaves out what only repeats the source: for `assert(xs == [1, 3])` there is the line `xs = [5]`, but no
  longer `[1, 3] = [1, 3]`.
- `dif test`, `dif doc` and the other commands say when their text cannot be written and end with exit code 1: `dif: cannot write
  to stdout: No space left on device`. Before, `dif doc` ended with 0 and `dif test` with 101.
- The status line no longer flashes up again below the result or the error of a command.

**C compilers**

- `CC=tcc dif run main.dif` compiles with tcc: a changed program starts sooner, but runs slower, up to
  about eight times where it computes a lot. gcc and clang stay the default.

**Speed**

- Turning an `f64` into text is 30 times faster and more: about 0.1 µs per number instead of 2 to 20 µs. The text is the same.
  `print`, `"{x}"` and `json.encode` all gain.
- Programs built with `dif build` are faster where they call small functions or write into lists: a prime sieve takes about
  half the time. Larger programs also get smaller and build faster.
- `case List(xs):` no longer copies the list or map inside the value if nothing reads the value afterwards. Taking a list out
  of a `map[str]Value`, appending to it and putting it back 20 000 times takes 3 ms instead of 790. Put an empty value into
  the map before you change the one you took out, or the map still holds the list and it is copied.

## 0.3.0

**The standard library**

- `json.decode` reads JSON straight into a type of your program, and `json.encode` writes it: `User user = try json.decode(text)`.
  Structs, enums, lists, maps and `?T` work, nested as you like. A missing field takes its default value, unknown fields are
  skipped, and an error names the place: `users[2].age: expected a whole number, found "x"`. A type that cannot be JSON, like
  a struct with a function in it, is an error when you compile.

**Speed**

- A method or function that only reads `self` or a parameter no longer pays for a copy: a call used to count every text, list
  and map in the value up and down. A `peek()` for each character of a text of 10 MB is now about 30 times faster.

## 0.2.0

**The standard library**

- `process` starts other programs: `process.run(["git", "status"])` gives the output. `process.Command` also takes
  a text as input and a time limit. Every way to fail is an error value of its own, and there is no shell in between.
- `json` reads and writes JSON: `json.parse(text)` gives a `json.Value`, `json.write(value)` the text. `value.at(["user", "name"])`
  reads a value deep inside, `value.set(…)` changes it. Reading is strict, and an error names line, column and reason.

**The language**

- The type on the left reaches a generic call behind `try` and before `??`: with `[]T!str decode[T](str text)`,
  `[]User users = try decode(text)` works, and so does `decode(text) ?? []`. `return`, arguments and fields count too.

**Running programs**

- No memory is lost any more when `try`, `return`, `break` or `continue` leaves in the middle of a statement:
  `m["key {n}"] = try f(n)`, `["a {n}", try f(n)]` and `f(n) ?? try g(n)` kept a text or an error for good each time
  they failed, and a loop with `continue` could keep one per round.
- A map literal in a loop no longer keeps entries of an earlier round that `continue` left in the middle:
  `{"key {i}": 1, "z": if i == 0: continue else: 2}` had `key 0` in the next round too.

**Messages**

- Where nothing names the type of a generic call, the hint is a line that compiles:
  `declare a variable with the type first, for example []int xs = try decode(text)`.
- `time.sleep(5)` and `limit: 5` of a `process.Command` are errors: a number below a million without a unit is
  nanoseconds, and surely meant otherwise. The hint names `5 * time.SECOND` and `5 * time.MILLISECOND`.
- After `rob = Robot{…}` without a type, only the missing type is reported, no longer every use of `rob`.
- `var rob = Robot{…}` gets the hint with its type, and `dif fix` writes it.
- The hint for a text in single quotes keeps `{w}` as an inserted value: `'say "{w}"'` becomes `"say \"{w}\""`.
- `case NotFound(_)` says that the `(_)` is not needed.
- An `io.Err` that ends `main` is a sentence: `error: memory.txt was not found: no such file or folder`. So is
  a `process.Err`: `error: git ended with exit code 3: no such branch`.
- Your own error types can do the same: with a method `str E.text()`, `main` ends with its text. Without one, the
  source form stays, as it does for `print` and `"{err}"`. `io.Err`, `process.Err` and `json.Err` have `text()` too.

## 0.1.0

The first release.

**The language**

- Values instead of pointers: assignment copies. `mut` shows every change of an argument.
- `struct`, `enum` with values, methods, and a `switch` that has to cover every case.
- `?T` for what may be missing, `T!E` for what may fail, with `try`, `??` and `switch`. There is no `null`.
- Integers from `i8` to `u64`, `f64`, and text in Unicode. An overflow or an index past the end stops the
  program and names the place and the values.
- Lists and maps are values too; a copy costs nothing until one side changes.
- Functions as values, generics, `typedef`, `defer`, modules, and `:` as the short form of a body.
- `test` blocks next to the code; a failed `expect` shows the value of each part.
- `extern` calls C functions that take and return numbers and `bool`.

**The standard library**

- `io` and `os`: files, standard input, arguments, environment. `io.write(x)` prints without a new line.
- `fs`: list, make, rename, inspect and remove files and folders.
- `time`, `random`, `math`: clock, waiting, UTC dates, random numbers you can repeat, roots and angles.
- `text.slice(from)` gives the rest of a text or list, `text.split_once(sep)` the parts around the first separator.

**The tools**

- `dif check`, `fix`, `fmt`, `run`, `build`, `test` in one program. `check` and `test` also write JSON.
- Highlighting and indentation for Vim, Neovim, Emacs and VS Code, and a Tree-sitter grammar.
- Archives for Linux on x86_64 and aarch64 that run on old and new systems, and a Nix package.

**What is missing**

- `dif` needs gcc or clang on your machine.
- Only Linux is tested.
- No network, no JSON, no starting of other programs, no threads.
- C libraries that work with pointers cannot be used yet.
