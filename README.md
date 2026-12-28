<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg">
    <img src="assets/logo-light.svg" width="112" height="112" alt="difficulty: ein C, dessen offene Seite ein Strich schließt">
  </picture>
</p>

<h1 align="center">difficulty</h1>

<p align="center"><b>Schwierig ist nur der Name.</b><br>
Eine kompilierte Sprache, die sich schreibt wie ein angenehmeres C.</p>

difficulty sieht aus wie C: Typen stehen vorn, Blöcke in `{ }`, Programme werden über C11
zu kleinen nativen Binaries. Die Fallen von C fehlen. Es gibt keine Zeiger, sondern Werte, kein `null`, sondern `?T`. Fehler
stehen im Typ, Überlauf hält an, statt still weiterzurechnen. Ändert eine Funktion ein Argument,
steht `mut` am Aufruf; ändert eine Methode ihren Wert, steht `mut self` in ihrer Signatur. Der Compiler meldet jeden Fehler genau einmal, mit Regel, Stelle und einem
Vorschlag, wie es richtig geht.

Das Logo ist ein C, dessen offene Seite ein Strich schließt. Zusammen ergeben sie ein d.

## Rundgang

### Vertraut auf den ersten Blick

Typ vor dem Namen, keine Semikolons, keine Klammern um Bedingungen, `{…}` im Text.

```dif
const int LIMIT = 10

int square(int n) {
	return n * n
}

void main() {
	int total = 0
	for int i in range(1, LIMIT) {
		if i % 2 == 0 { continue }
		total += square(i)
	}
	print("Summe der ungeraden Quadrate unter {LIMIT}: {total}")
}
```

### Werte statt Zeiger, Änderungen mit `mut`

Zuweisen kopiert. Eine Funktion ändert ein Argument nur, wenn sie es als `mut` nimmt und der
Aufruf `mut` schreibt. Methoden sind Funktionen an einem `struct`, Klassen gibt es nicht.

```dif
struct Point {
	int x
	int y = 0
}

void shift(mut Point p, int dx) {
	p.x += dx
}

int Point.sum() {
	return self.x + self.y
}

void main() {
	Point a = Point{x: 1}
	Point b = a
	shift(mut b, 5)
	print("{a} {b} {b.sum()}")
}
```

Ausgabe: `Point{x: 1, y: 0} Point{x: 6, y: 0} 6`.

Fehlt das `mut` am Aufruf, sagt der Compiler, was zu schreiben ist:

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

### Kein `null`: was fehlen kann, steht im Typ

`?int` ist eine Zahl oder `none`. An den Wert kommt man nur, indem man den Fall behandelt.

```dif
?int half(int n) {
	if n % 2 != 0 { return none }
	return n / 2
}

void main() {
	print(half(8))
	print(half(7) ?? -1)
}
```

Ausgabe: `some(4)`, `-1`.

### Fehler stehen im Typ

`int!ParseErr` ist eine Zahl oder ein Fehler. `try` gibt den Fehler an den Aufrufer weiter,
`??` setzt einen Ersatzwert ein, `switch` unterscheidet beide Fälle. Ein Ergebnis, das niemand
ansieht, ist ein Compilerfehler.

```dif
enum ParseErr {
	Empty
	TooBig(int n)
}

int!ParseErr parse_amount(int raw) {
	if raw == 0 { return err(ParseErr.Empty) }
	if raw > 100 { return err(ParseErr.TooBig(raw)) }
	return raw
}

int!ParseErr total(int a, int b) {
	return try parse_amount(a) + try parse_amount(b)
}

void main() {
	print(total(5, 7))
	print(total(5, 0))
	switch parse_amount(200) {
	case ok(n):
		print("ok {n}")
	case err(e):
		print("Fehler: {e}")
	}
}
```

Ausgabe: `ok(12)`, `err(ParseErr.Empty)`, `Fehler: ParseErr.TooBig(200)`.

### Jeder Fall bedacht

Ein `enum` darf Werte tragen. `switch` muss jede Variante abdecken, sonst übersetzt das
Programm nicht. Durchfallen gibt es nicht.

```dif
enum Shape {
	Square(int side)
	Rect(int w, int h)
	Dot
}

int area(Shape s) {
	switch s {
	case Shape.Square(side):
		return side * side
	case Shape.Rect(w, h):
		return w * h
	case Shape.Dot:
		return 0
	}
}

void main() {
	print(area(Shape.Rect(3, 4)))
}
```

### Rechnen ohne Überraschung

Ein Überlauf hält das Programm an und nennt die Stelle. Wer modulo 2⁶⁴ rechnen will, schreibt
es hin: `a.wrap_add(b)`, `a.wrap_sub(b)`, `a.wrap_mul(b)`. Ausgewertet wird immer von links nach rechts.

```dif panic "integer overflow in +"
int big = 9223372036854775807
print(big.wrap_add(1))
print(big + 1)
```

```
-9223372036854775808
panic: integer overflow in +: 9223372036854775807 + 1 (main.dif:4:15)
```

### Der Compiler erklärt

Eine Meldung nennt die Regel (hier R13), die Stelle und eine Reparatur. Gewohnheiten aus
anderen Sprachen (`var x = 5`, `i++`, `elif`) bekommen einen Hinweis auf die Schreibweise von
difficulty. Mit `dif check --json` kommen die Meldungen maschinenlesbar, `dif fix` wendet
die Reparaturen an, die sie mitbringen.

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

### Tests gehören zur Sprache

`test`-Blöcke stehen neben dem Code. `dif test` startet jeden Test in einem eigenen Prozess
und zeigt bei einem Fehlschlag die Werte der Teilausdrücke; bestandene Tests zählt es nur
(`--all` listet auch sie).

```dif test
int add(int a, int b) {
	return a + b
}

test "addition" {
	expect(add(2, 3) == 5)
}

test "wrong sum" {
	int a = 2
	expect(a + 2 == 5)
}
```

```
FAIL main.dif:9 test "wrong sum"
    main.dif:11:2: expect failed: a + 2 == 5
        a + 2 = 4
test result: 1 passed, 1 failed
```

### Klein und nativ

Ein Programm wird über C11 mit gcc oder clang übersetzt. Es braucht keine VM und keinen Garbage
Collector, „Hallo, Welt“ ist gestrippt 14 KB groß (dynamisch gegen die libc gelinkt). Speicher verwaltet difficulty über Werte,
Referenzzählung und Copy-on-Write ([Messungen](docs/measurements.md)).

```sh
dif check main.dif          # Syntax, Namen, Typen
dif fix main.dif            # Fixes der Meldungen anwenden (alten Code umschreiben)
dif fmt main.dif            # in die eine Form bringen (--check prüft nur)
dif run main.dif [args]     # übersetzen und starten
dif build main.dif -o prog  # natives Programm
dif test                    # alle test-Blöcke unter .
```

`dif run` hebt fertige Programme in `~/.cache/dif` auf (mit gesetztem `XDG_CACHE_HOME` in
`$XDG_CACHE_HOME/dif`) und startet ein unverändertes Programm von dort, ohne den C-Compiler. Von
größeren Programmen hebt es auch die übersetzten Teile auf und übersetzt nach einer Änderung nur die
betroffenen neu. Der Ordner wird höchstens 200 MB groß, `dif` räumt ihn selbst auf, und er lässt sich jederzeit löschen.
Die anderen Befehle benutzen ihn nicht.

## Stand

Früh, aber benutzbar. Gebaut sind die Teile 1 bis 2d der [Spezifikation](docs/spec.md):
`int`, `bool`, `str`, `struct`, `enum` (auch rekursiv), Methoden, `mut`, `switch`, `if` als
Ausdruck, `?T`, `T!E`, `try`, `??`, Tests, dazu Listen und Maps als Werte
(Copy-on-Write), Zahlen von `i8` bis `u64` und `f64`, Text mit Unicode, Dateien und
Standardeingabe, mehrzeilige Raw-Strings in Backticks, Formatieren mit `n.pad(2, '0')` und `s.pad_right(10)`,
Funktionswerte (als Argument und gespeichert in Variablen, Feldern, Listen), Optionen als
struct mit Feld-Defaults, `typedef` für zweite Typnamen und eigene Generics für Funktionen, `struct`, `enum` und Methoden
(`T max[ordered T](T a, T b)`). Als Nächstes folgen die Standardbibliothek in difficulty selbst
und danach das direkte Einbinden von C-Bibliotheken. Der Fahrplan steht in [PLAN.md](PLAN.md).

## Entwickeln

Der Compiler `dif` ist in Rust geschrieben und hat keine Abhängigkeiten.

```sh
nix develop          # rustc, cargo, clippy, rustfmt, gcc
cargo test
cargo run -- run examples/fib.dif
cargo run -- test examples/ledger.dif
```

## Editoren

Syntax-Hervorhebung, Einrückung (ein Tab je Ebene) und `//`-Kommentare für `.dif`-Dateien in
Vim/Neovim, Emacs und VS Code. Die Befehle laufen im Wurzelordner des Repositorys.

Vim/Neovim und Emacs rufen zum Formatieren `dif fmt` auf; `dif` muss dafür im `PATH` liegen. In Vim/Neovim
formatiert `gq` die ganze Datei (auch bei `gqq`), in Emacs `M-x dif-format`, mit
`(setq dif-format-on-save t)` bei jedem Speichern. Bei einem Syntaxfehler bleibt der Text, wie er ist. In
VS Code gibt es dafür keinen Befehl; `dif fmt datei.dif` im Terminal formatiert die Datei.

Vim/Neovim, als Paket verlinkt (Vim: `~/.vim/pack` statt `~/.local/share/nvim/site/pack`):

```sh
mkdir -p ~/.local/share/nvim/site/pack/dif/start && ln -s "$PWD/editors/vim" ~/.local/share/nvim/site/pack/dif/start/dif
```

Mit lazy.nvim:

```lua
{ dir = "/pfad/zu/difficulty/editors/vim", ft = "dif", init = function() vim.filetype.add({ extension = { dif = "dif" } }) end }
```

Emacs, in der Konfiguration; entweder aus dem Klon

```elisp
(use-package dif-mode :load-path "/pfad/zu/difficulty/editors/emacs")
```

oder ab Emacs 29 als Paket:

```elisp
(package-vc-install '(dif-mode :url "https://github.com/DerDaehne/difficulty" :lisp-dir "editors/emacs"))
```

VS Code ([editors/vscode](editors/vscode/README.md), die Grammatik passt auch für Sublime Text und
JetBrains):

```sh
ln -s "$PWD/editors/vscode" ~/.vscode/extensions/difficulty.dif-0.1.0
```

### Tree-sitter: Neovim, Helix, Emacs, Zed

[editors/tree-sitter-dif](editors/tree-sitter-dif) zerlegt `.dif`-Dateien wirklich, statt nur Wörter zu
suchen, und färbt darum an einigen Stellen genauer. Der erzeugte Parser liegt bei; nötig ist nur ein
C-Compiler. Er hat die ABI 14, die auch Emacs 29 und 30 laden.

Neovim (statt `editors/vim` oder daneben):

```sh
site=~/.local/share/nvim/site
mkdir -p $site/parser $site/queries
cc -shared -fPIC -O2 -I editors/tree-sitter-dif/src editors/tree-sitter-dif/src/*.c -o $site/parser/dif.so
ln -s "$PWD/editors/tree-sitter-dif/queries" $site/queries/dif
```

```lua
vim.filetype.add({ extension = { dif = "dif" } })
vim.api.nvim_create_autocmd("FileType", { pattern = "dif", callback = function() vim.treesitter.start() end })
```

Helix, das einige Klassen anders nennt:

```sh
helix=~/.config/helix/runtime
mkdir -p $helix/grammars $helix/queries/dif
cc -shared -fPIC -O2 -I editors/tree-sitter-dif/src editors/tree-sitter-dif/src/*.c -o $helix/grammars/dif.so
sed 's/@module/@namespace/g; s/@number/@constant.numeric/g; s/@boolean/@constant.builtin.boolean/g
	s/@property/@variable.other.member/g; s/@string.escape/@constant.character.escape/g' \
	editors/tree-sitter-dif/queries/highlights.scm > $helix/queries/dif/highlights.scm
```

```toml
# ~/.config/helix/languages.toml
[[language]]
name = "dif"
scope = "source.dif"
file-types = ["dif"]
comment-token = "//"
indent = { tab-width = 4, unit = "\t" }
```

Emacs ab 29 lädt die Bibliothek für `treesit`. Einen eigenen Modus dafür gibt es noch nicht; zum
Färben bleibt `dif-mode`.

```sh
mkdir -p ~/.emacs.d/tree-sitter
cc -shared -fPIC -O2 -I editors/tree-sitter-dif/src editors/tree-sitter-dif/src/*.c -o ~/.emacs.d/tree-sitter/libtree-sitter-dif.so
```

Zed braucht eine Erweiterung, die noch fehlt: in `extension.toml` ein Abschnitt `[grammars.dif]` mit
`repository`, `rev` und `path = "editors/tree-sitter-dif"`, dazu `languages/dif/config.toml` und
`highlights.scm`. In Zed selbst ist das nicht geprüft.

### Prüfen

Alle werden gegen [dieselbe Beispieldatei](editors/sample/main.dif) geprüft, von Hand:

- Neovim: `nvim -u NONE --headless -l editors/check/nvim.lua`
- `gq` in Vim und Neovim (nach `cargo build`): `vim -Nu NONE -i NONE -es -S editors/check/format.vim`,
  `nvim -u NONE -i NONE --headless -S editors/check/format.vim`
- Emacs (nach `cargo build`): `emacs -Q --batch -l editors/check/emacs.el`
- TextMate: `node editors/check/textmate.js` (braucht `vscode-textmate` und `vscode-oniguruma`)
- Tree-sitter in Neovim: `nvim -u NONE --headless -l editors/check/tree-sitter.lua dif.so`
- Tree-sitter: `node editors/check/tree-sitter.js` (braucht die `tree-sitter`-CLI und `cargo build`)
  prüft, dass der Parser zu `grammar.js` passt und jedes gültige Programm des Repositorys zerlegt.
  Nach einer Änderung an `grammar.js`: `tree-sitter generate --abi 14` in `editors/tree-sitter-dif`.

## Für Werkzeuge und KI-Agenten

Weil es für jede Sache eine Schreibweise gibt und jede Meldung einen Reparaturvorschlag hat,
eignet sich difficulty auch für Werkzeuge. [llms.txt](llms.txt) beschreibt die Sprache auf
wenigen Seiten. `eval/` misst, wie gut Sprachmodelle damit Aufgaben lösen
([eval/README.md](eval/README.md)).

Lizenz: [MIT](LICENSE).
