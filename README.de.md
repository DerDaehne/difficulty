<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg">
    <img src="assets/logo-light.svg" width="112" height="112" alt="difficulty: ein C, dessen offene Seite ein Strich schließt">
  </picture>
</p>

<h1 align="center">difficulty</h1>

<p align="center"><b>Schwierig ist nur der Name.</b><br>
Eine kompilierte Sprache, die sich schreibt wie ein angenehmeres C.</p>

<p align="center"><a href="https://github.com/DerDaehne/difficulty/actions/workflows/test.yml?query=branch%3Amain"><img src="https://github.com/DerDaehne/difficulty/actions/workflows/test.yml/badge.svg?branch=main" alt="Tests auf main"></a></p>

<p align="center"><a href="https://derdaehne.github.io/difficulty/">Webseite</a> ·
<a href="https://derdaehne.github.io/difficulty/tutorial/">Tutorial: ein kleiner Roboter</a> ·
<a href="README.md">English</a></p>

difficulty sieht aus wie C: Typen stehen vorn, Blöcke in `{ }`, Programme werden über C11
zu kleinen nativen Binaries. Die Fallen von C fehlen: Es gibt keine Zeiger, sondern Werte, kein `null`,
sondern `?T`. Fehler stehen im Typ, Überlauf hält an, statt still weiterzurechnen. Ändert eine Funktion
ein Argument, steht `mut` am Aufruf; ändert eine Methode ihren Wert, steht `mut self` in ihrer Signatur.
Jede Meldung des Compilers nennt die Regel und die Stelle, und die meisten sagen, was stattdessen zu
schreiben ist.

Das Logo ist ein C, dessen offene Seite ein Strich schließt. Zusammen ergeben sie ein d.

## Installieren

difficulty läuft unter Linux. Es macht aus deinem Programm C und braucht darum gcc oder clang:
`sudo apt install gcc libc6-dev` unter Debian und Ubuntu, `sudo dnf install gcc` unter Fedora,
`sudo pacman -S gcc` unter Arch. Mit Nix ist nichts weiter nötig.

Einen dritten Compiler, tcc, nimmt `dif` nur auf Wunsch: `CC=tcc dif run main.dif`. Er optimiert nicht.
Ein geändertes Programm startet damit früher, läuft dann aber länger, bei viel Rechnerei bis etwa
achtmal so lang. Das lohnt sich beim Schreiben und Ausprobieren; das fertige Programm baust du mit gcc oder clang.

### Aus dem Archiv

Für x86_64; auf einem Rechner mit 64-Bit-ARM steht `aarch64` statt `x86_64`.

```sh
curl -LO https://github.com/DerDaehne/difficulty/releases/download/v0.3.0/dif-0.3.0-x86_64-linux.tar.gz
curl -LO https://github.com/DerDaehne/difficulty/releases/download/v0.3.0/SHA256SUMS
sha256sum --check --ignore-missing SHA256SUMS
tar xzf dif-0.3.0-x86_64-linux.tar.gz
install -D dif-0.3.0-x86_64-linux/dif ~/.local/bin/dif
```

`dif` ist eine einzige Datei. Findet das Terminal sie danach nicht, nimm `~/.local/bin` in deinen `PATH` auf:
`export PATH="$HOME/.local/bin:$PATH"`, auch in der Startdatei deiner Shell.

### Mit Nix

Ein Programm starten (`hello.dif` kommt weiter unten), ohne `dif` zu installieren:

```sh
nix run github:DerDaehne/difficulty -- run hello.dif
```

Installieren:

```sh
nix profile install github:DerDaehne/difficulty
```

Dafür müssen Flakes eingeschaltet sein (`experimental-features = nix-command flakes`). Fehlt ein
C-Compiler, nimmt das Paket sein eigenes gcc.

### Aus dem Quelltext

Mit einem aktuellen Rust:

```sh
git clone https://github.com/DerDaehne/difficulty
cd difficulty
cargo build --release
install -D target/release/dif ~/.local/bin/dif
```

## Das erste Programm

Schreibe eine Datei `hello.dif` und starte sie:

```sh
echo 'void main(): print("hello")' > hello.dif
dif run hello.dif               # übersetzen und starten
dif build hello.dif -o hello    # ein natives Programm schreiben
./hello
```

Das [Tutorial](https://derdaehne.github.io/difficulty/de/tutorial/) macht hier weiter: ein
kleiner Roboter in sechs Kapiteln, etwa eine halbe Stunde. In [Teil 2](https://derdaehne.github.io/difficulty/de/tutorial/ask/) fragt er eine KI.

## Rundgang

### Vertraut auf den ersten Blick

Typ vor dem Namen, keine Semikolons, keine Klammern um Bedingungen, `{…}` im Text.

```dif
const int LIMIT = 10

int square(int n): n * n

void main() {
	int total = 0
	for int i in range(1, LIMIT) {
		if i % 2 == 0: continue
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

void shift(mut Point p, int dx): p.x += dx

int Point.sum(): self.x + self.y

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
	if n % 2 != 0: return none
	return n / 2
}

void main() {
	print(half(8))
	print(half(7) ?? -1)
}
```

Ausgabe: `some(4)`, `-1`.

### Fehler stehen im Typ

`int|ParseErr` ist eine Zahl oder ein Fehler. `try` gibt den Fehler an den Aufrufer weiter,
`??` setzt einen Ersatzwert ein, `switch` unterscheidet beide Fälle. Ein Ergebnis, das niemand
ansieht, ist ein Compilerfehler.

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
	case err e: print("Fehler: {e}")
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

int area(Shape s): switch s {
case Square(side): side * side
case Rect(w, h): w * h
case Dot: 0
}

void main(): print(area(Rect(3, 4)))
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
panic: integer overflow in +: 9223372036854775807 + 1 (main.dif:4:12)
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
dif doc json                # Modul, Typ oder Methode nachschlagen (`dif doc` zählt sie auf)
```

`dif run` hebt fertige Programme in `~/.cache/dif` auf (mit gesetztem `XDG_CACHE_HOME` in
`$XDG_CACHE_HOME/dif`) und startet ein unverändertes Programm von dort, ohne den C-Compiler. Von
größeren Programmen hebt es auch die übersetzten Teile auf und übersetzt nach einer Änderung nur die
betroffenen neu. Der Ordner wird höchstens 200 MB groß, `dif` räumt ihn selbst auf, und er lässt sich jederzeit löschen.
Die anderen Befehle benutzen ihn nicht.

## Stand

Früh, aber benutzbar. Vor 1.0 kann eine neue Version Änderungen an deinem Code verlangen; viele davon
macht `dif fix`. Was da ist, steht im [Changelog](CHANGELOG.md) (auf Englisch).

- **Sprache:** alles aus dem Rundgang, dazu Listen, Maps, Ganzzahlen von `i8` bis `u64`, `f64`, Text mit
  Unicode, eigene Generics, Funktionen als Werte, Module und einfache C-Funktionen mit `extern`.
- **Standardbibliothek:** Dateien und Standardeingabe (`io`, `os`), Ordner (`fs`), andere Programme (`process`), JSON (`json`),
  Tabellen (`csv`), Optionen und Hilfe eines Programms (`cli`),
  Uhrzeit und Datum (`time`), Zufall (`random`),
  Daten aus dem Netz holen und senden (`http`, auch mit https; ein vor Ablauf widerrufenes Zertifikat erkennt es nicht), Geheimnisse, die nie gedruckt werden (`secret`),
  Mathematik (`math` und die Methoden von `f64`).
  100 MB CSV in Structs zu lesen dauerte 0,5 s, in Python 2,7 s ([Messungen](docs/measurements.md)).
- **Es fehlen:** Server und Sockets, Threads und C-Bibliotheken, die mit
  Zeigern arbeiten.
- **Systeme:** Linux auf x86_64 und aarch64. Andere hat niemand geprüft.

Als Nächstes kommen die Tasten des Terminals, danach C-Bibliotheken über ihre Header-Dateien.
Verbindlich ist die [Spezifikation](docs/spec.md), der Fahrplan steht in
[PLAN.md](PLAN.md).

## Entwickeln

Der Compiler `dif` ist in Rust geschrieben und hat keine Abhängigkeiten.

```sh
nix develop          # rustc, cargo, clippy, rustfmt, gcc, clang, tcc
cargo test
cargo run -- run examples/fib.dif
cargo run -- test examples/ledger.dif
```

## Editoren

Farben, Einrückung und Kommentare für Vim, Neovim, Emacs und VS Code, dazu eine Tree-sitter-Grammatik
für Neovim, Helix und Emacs: Die Befehle stehen in [editors/README.md](editors/README.md) (auf Englisch).

## Für Werkzeuge und KI-Agenten

Weil es für jede Sache eine Schreibweise gibt und die meisten Meldungen eine Reparatur mitbringen,
eignet sich difficulty auch für Werkzeuge. [llms.txt](llms.txt) beschreibt die Sprache auf
wenigen Seiten; `dif llms` gibt die Fassung aus, die zum eigenen Compiler gehört. `dif doc json.decode`
zeigt eine Signatur mit ihrem Kommentar, so muss niemand einen Namen raten. `eval/` misst, wie gut Sprachmodelle damit Aufgaben lösen
([eval/README.md](eval/README.md)).

Lizenz: [MIT](LICENSE). `dif` enthält Teile von [Mbed TLS](mbedtls/README.md) unter
[Apache-2.0](mbedtls/src/LICENSE), ebenso jedes Programm mit `std.http`: diesen Text dann mitgeben.
