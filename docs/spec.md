# difficulty — Spezifikation

Stand: 2026-11-25 · Version: v0, Teil 1 („Hallo, nativ“), Teil 2a (Daten), Teil 2b (Fehler und Tests), Teil 2c (Sammlungen, Zahlen, Text, Ein- und Ausgabe) und Teil 2d (Funktionsliterale) · Begründungen und Fahrplan: [PLAN.md](../PLAN.md)

Diese Spezifikation ist nach den Regeln R1–R31 gegliedert. Ausgearbeitet sind R1–R15, R18, R25–R31 und von R16 das Laden der Module (`use`, `as`) sowie Funktionen, `const` und Typen über Dateigrenzen (`pub`). Alle übrigen stehen mit ihrem vollständigen Wortlaut da und werden mit den nächsten Teilen ausgearbeitet.

## 0. Wie diese Spezifikation zu lesen ist

**Grammatik** steht in EBNF: `a b` Folge, `a | b` Auswahl, `[ a ]` optional, `{ a }` beliebig oft, `"x"` wörtlich, `NL` Zeilenende (siehe §1.3). Jede Produktion steht genau einmal; andere Abschnitte verweisen darauf.

**Kanonische Form.** Wo der Compiler mehrere Schreibweisen annimmt (Feldreihenfolge im Struct-Literal, die nur bleibt, wo ein Wert eine Wirkung haben oder abbrechen kann oder ein Kommentar im Literal steht, §0.3b; überflüssige Klammern um einen Elementtyp wie in `[](?int)`, abschließendes Komma in mehrzeiligen Listen, Trenner der `enum`-Varianten, `err x` statt `err(x)`, R12), legt `dif fmt` die eine kanonische Form fest; der Compiler meldet dafür keinen Fehler. Ein Rumpf aus einer Anweisung oder einem Wert steht hinter `:` in der Zeile seines Kopfs, wenn die Zeile dann höchstens 100 Zeichen lang ist (`if c: return e`, `int twice(int n): n * 2`, `case ok n: print(n)`), sonst mehrzeilig in Klammern; das gilt für `if` ohne `else`, `for`, `while`, Funktionen, Funktionsliterale, Fälle eines `switch` und `if` als Wert. Die Zweige einer `else`-Kette stehen alle in einer Zeile oder alle mehrzeilig; als Anweisung behält sie ihre Klammern (`if c { x = 1 } else { x = 2 }`), als Wert steht sie hinter `:` (`x = if c: 1 else: 2`). Die Zeile zählt in Zeichen, ein Tab als eines, ein Kommentar dahinter nicht; ein Kommentar im Rumpf hält ihn mehrzeilig. `err x` steht ohne Klammern, ein Feld mit der gleichnamigen Variablen ohne Wert (`Item{name}`), eine Variante ohne ihr `enum`, wo die Stelle es nennt (`Free` statt `Seat.Free`). Die Regeln im Einzelnen stehen in §0.3b. Der Compiler nimmt beide Formen an. Die Einrückung ist ein Tab je Ebene (wie `gofmt`); Leerzeichen stehen nur zum Ausrichten innerhalb einer Zeile. Der Compiler erzwingt die Einrückung nicht, das übernimmt `dif fmt`; die Regeln für Leerraum und Kommentare stehen in §0.3b.

### 0.1 Diagnosen

Ein Verstoß gegen eine Regel trägt deren Nummer: `error[R13]`. Schreibfehler, die keine Regel betreffen, tragen `L` (Lexik) oder `S` (Grammatik):

| Code | Bedeutung |
|---|---|
| `L1` | UTF-16, ungültiges UTF-8 oder ein Zeichen, das außerhalb von Strings und Kommentaren nicht vorkommen darf |
| `L2` | Blockkommentar `/* … */` oder Doku-Kommentar `///` |
| `L3` | `;` |
| `L4` | Ganzzahl-Literal größer als 2⁶⁴ − 1, Zeitspanne (`5s`) größer als 2⁶³ − 1 Nanosekunden |
| `L5` | String reicht über das Zeilenende; `"` zu viel oder zu wenig in einer Interpolation |
| `L6` | unbekannte Escape-Sequenz, `\u{…}` ohne gültigen Unicode-Codepoint, einzelnes `}` oder nicht geschlossenes `{` im String |
| `L7` | `++`, `--`, `+%`, `-%` oder `*%` |
| `L8` | Zahl-Literal in falscher Form: führende Null (`010`), Präfix `0X`/`0O`/`0B`, `_` direkt nach dem Präfix oder im Exponenten, fehlende oder falsche Ziffern (`0x`, `0b12`, `1e`), Buchstaben direkt nach der Zahl, die keine Einheit sind (`5k`), Zeitspanne in falscher Form (`5sec`, `1.5s`, `5 s`) |
| `L9` | rune-Literal in falscher Form: leer (`''`), mehr als ein Zeichen (`'ab'`) oder nicht geschlossen |
| `L10` | Raw-String in Backticks in falscher Form: einzeilig, nicht geschlossen, zu geringe Einrückung |
| `S1` | unerwartetes Token |
| `S2` | Vergleichskette, die ihre Richtung wechselt oder `==` und `!=` enthält; Operator hinter `some x` oder `err x` |
| `S3` | `&&` und `\|\|` gemischt ohne Klammern |
| `S4` | Ausdruck als Anweisung, der weder Aufruf noch Zuweisung ist |
| `H1` | Hinweis (kein Fehler, §0.1 „Hinweise“): `H1.param_copy`; nur mit `dif check --hints`, Severity `note`, Exit-Code bleibt 0 |
| `H2` | Hinweis wie `H1`: `H2.slice_to_end`, eine kürzere Form mit derselben Bedeutung |

**Hinweise.** Ein Hinweis ist eine Meldung, die kein Fehler ist: `dif check --hints` liefert sie zusätzlich, wenn die Datei fehlerfrei ist (ohne `--hints` gibt es keine). Ihr Code beginnt mit `H` (`H1`), sie hat dieselbe ID-Form wie ein Fehler, und die Zeile heißt `main.dif:1:18: note[H1]: …` statt `error[…]`; in `--json` ist `"severity"` `"note"`. Hinweise ändern den Exit-Code nicht (0, §0.4). Die Regeln des Programms ändern sie nie: ein Hinweis nennt nur, was das erzeugte Programm teurer macht als nötig (`H1`), oder eine kürzere Form derselben Methode (`H2`). Nur `H2` hat einen `fix`; ihn wendet `dif fix --hints` an.

Jede Meldung nennt Datei, Zeile und Spalte (beide ab 1; Spalten zählen Zeichen, also Unicode-Codepoints), eine Ursache und, wo möglich, einen Hinweis, der den Fehler behebt. `--json` liefert zusätzlich den Byte-Offset. Bei Operatoren zeigt die Position auf den Operator. Meldungen sind englisch.

**Wie eine Meldung geschrieben ist.** Sie sagt, was an dieser Stelle falsch ist, mit den Namen, Typen und Werten aus dem Quelltext, und nicht nur, welche Regel gilt: `` `x` has no type: `var` does not say which one `` statt „declarations name their type“. Ist der Grund nicht offensichtlich, nennt sie ihn. Sie ist ein Satz ohne Schlusspunkt und steht für sich, auch ohne Hinweis und Quellzeile. Der Hinweis hat höchstens zwei Sätze und zeigt, was zu schreiben ist, möglichst den Code des Benutzers in der richtigen Form. Der Compiler rät nicht: was er nicht weiß, lässt die Meldung weg. Dieselbe Sache heißt in allen Meldungen gleich, und Begriffe aus dem Innern des Compilers kommen nicht vor.

**Eine Ursache, eine Meldung.** Erkennt der Compiler eine Schreibweise aus einer anderen Sprache als Ganzes (C-Schleife `for (…;…;…)`, `var x = …`, `elif`, `function f(…)`), meldet er nur die Regel, deren Schreibweise sie ersetzt, mit dem passenden Hinweis; die Zeichen darin (etwa `;`) erzeugen keine weitere Meldung. Sonst wird der erste Fehler einer Anweisung gemeldet.

**`assert` ohne Klammern.** `assert x == 3` am Anfang einer Anweisung ist `S1`, Meldung `` `assert` needs parentheses around its condition ``, Hinweis `assert(x == 3)`, und `dif fix` setzt die Klammern; steht dahinter noch etwas (`, "text"`), gibt es keinen Fix. Der Compiler prüft die Bedingung wie den Aufruf. Nennt das Programm einen Typ `assert`, ist die Zeile eine Deklaration.

**Weiterlesen nach einem Fehler.** Der Parser überspringt den Rest der Anweisung bis zum Zeilenende auf derselben Klammerebene und einen dort direkt folgenden Block. Eine Deklaration in fremder Schreibweise (`var x = 5`) gilt danach als Deklaration mit dem abgeleiteten Typ, damit keine Folgefehler entstehen; ebenso ein reserviertes Wort als Name (`bool ok = true`), dessen spätere Benutzungen nicht erneut gemeldet werden.

- Jede Anweisung und jede Deklaration meldet höchstens einen Syntaxfehler. Die Anweisungen eines Blocks darin zählen für sich.
- Lexikfehler werden immer gemeldet. Zerreißt einer den Token-Strom (`L1`, `L5`), entfällt der Syntaxfehler, den er in seiner Anweisung auslöst.
- Fehlt eine `)` oder `]` und geht es in der nächsten Zeile weiter, steht die Meldung an der öffnenden Klammer.
- Beginnt in einem Block eine Funktionsdeklaration (`T name(`), ist es eine **verschachtelte Funktion**, wenn (a) die `{` der äußersten umgebenden Funktion oder des `test`-Blocks eine passende `}` hat, (b) die Zeile ihres Kopfs weiter eingerückt ist als dessen Kopfzeile und (c) nach der Parameterliste eine `{` folgt, auch in der nächsten Zeile. Das ist genau eine Meldung `S1.nested_function` am Namen, ohne Fix; die innere Funktion wird samt Rumpf gelesen (Fehler darin werden normal gemeldet), der äußere Block geht danach weiter. Das gilt auch in einem Funktionsliteral (der Hinweis nennt die umgebende benannte Funktion) und in einem `case`-Rumpf. Sonst fehlt davor eine `}`: gemeldet wird einmal am innersten offenen Block, die Funktion wird normal gelesen (in einem `case`-Rumpf wird sie wie eine Anweisung gelesen).
- Verschachtelung tiefer als 256 Ebenen (Blöcke und Ausdrücke) ist `S1`, ebenso ein Ausdruck mit mehr als 1024 binären Operatoren und eine Kette von mehr als 256 globalen `const`, die einander verwenden (dort `R4`).

```
fib.dif:6:5: error[R13]: result of `fib(3)` is never used
  hint: use it, or discard it explicitly with `_ = fib(3)`
```

### 0.2 Beispiele

Beispiele gibt es in sieben Arten, die `dif test` als Doc-Tests ausführt:

- ` ```dif ` — ein vollständiges, gültiges Modul.
- ` ```dif snippet ` — Anweisungen, die in `void main() { … }` eingebettet werden: Zeile 1 des Ausschnitts ist Zeile 2 der Datei, um einen Tab eingerückt. Positionen in Meldungen beziehen sich auf die Datei `main.dif`.
- ` ```dif error R4 ` — ein Modul, das genau diese Diagnose liefern muss (und keine andere). Geprüft wird wie mit `dif check`; ein fehlendes `main` zählt dort nicht.
- ` ```dif panic "message" ` — ein Ausschnitt wie bei `snippet`, der mit genau dieser Meldung abbrechen muss.
- ` ```dif fails "text" ` — ein Modul, dessen `void|E main()` mit einem Fehler endet, dessen Text (R12) genau `text` ist: Exit-Code 1, stderr `error: text`.
- ` ```dif test ` — ein Modul mit `test`-Blöcken (R18); `dif test main.dif` muss genau die Ausgabe des folgenden einfachen Blocks liefern.
- ` ```dif file net/http.dif ` — eine weitere Datei des folgenden Beispiels (Pfad relativ zur Startdatei); dieses ist `main.dif`.

### 0.3 Abbruch

Programmierfehler (R14) beenden das Programm sofort mit

```
panic: <message> (<file>:<line>:<column>)
```

auf stderr und Exit-Code 2. Ein Fehler, der aus `void|E main()` herauskommt, endet mit Exit-Code 1 (Format in R12).


### 0.3a Diagnosen als JSON und Meldungs-IDs

`dif check --json` schreibt je Diagnose ein JSON-Objekt in einer Zeile auf stdout. Das Format ist stabil (`"v":1`); neue Felder kommen nur hinzu. Die Felder:

- `"code"`: der Regelcode (`R15`, `L3`, `S1`, …), wie im Text.
- `"id"`: die **stabile Kennung der Meldungsart**, `<Code>.<name>` mit kleinen Buchstaben, Ziffern und `_` im Namen (`R15.if_needs_else`, `R6.mut_missing`, `L3.semicolon`). Eine ID bezeichnet genau eine Meldung (der Text ohne die eingesetzten Namen und Werte); sie ändert sich nicht, auch wenn der Wortlaut sich ändert. Werkzeuge schalten nach `id`, nicht nach dem Text; die Liste aller IDs steht in §0.5.
- `"severity"`, `"file"`, `"line"`, `"col"`, `"offset"` (Byte-Offset ab 0), `"message"` und, wo es einen gibt, `"hint"`. Bei einem falschen Aufruf `"example"`, das erste Beispiel der Funktion (R18).
- `"fix"` (nur wenn vorhanden): `{"offset": …, "end": …, "text": …}`. Er ersetzt die Bytes `[offset, end)` des Quelltexts durch `text`. Ein `fix` gibt es nur, wenn der Hinweis ein eindeutiger, reiner Ersatz ist (ohne `…`, ohne Wahl zwischen mehreren Möglichkeiten); sonst fehlt das Feld. Kein `fix` entfernt einen Kommentar oder macht Code zu Kommentar: kann der Ersatz einen Kommentar seines Bereichs nicht behalten (gleicher Text, hinter `//` folgt ein Zeilenende), fehlt das Feld, die Meldung mit Hinweis bleibt (Ausnahme `L2.doc_comment`: aus `///` wird `//`). Mehrere `fix` einer Datei verschiebt man von hinten nach vorn an; nach dem Anwenden prüft man die Datei neu, denn zuvor verdeckte Meldungen können erscheinen.

Die Textausgabe ändert sich dadurch nicht. Beispiel (`var x = 5` in Zeile 2 von `main.dif`):

```
{"v":1,"code":"R2","id":"R2.decl_needs_type","severity":"error","file":"main.dif","line":2,"col":5,"offset":18,"message":"`x` has no type: `var` does not say which one","hint":"the value is an int, so write int x = 5","fix":{"offset":18,"end":26,"text":"int x = "}}
```

**`dif fix [--hints] <datei.dif | ordner>`** wendet diese `fix` an. Ein Ordner wird rekursiv und sortiert nach `.dif`-Dateien durchsucht (wie `dif test`). Je Datei prüft `dif fix` wie `dif check`, schreibt alle `fix` von hinten nach vorn in den Text, prüft neu und wiederholt das, bis keine Diagnose mehr einen `fix` hat, höchstens 10 Runden. Überlappen sich zwei `fix` einer Runde (`offset` des zweiten liegt vor dem `end` des ersten, oder beide beginnen an derselben Stelle), gilt der mit dem kleineren `offset`, bei gleichem `offset` der mit dem kleineren `end`, bei beiden gleich der zuerst gemeldete; der andere kommt höchstens in einer späteren Runde zum Zug, wenn seine Meldung dann noch besteht. Ohne `--hints` gehen nur Fehler in die Prüfung, mit `--hints` auch die Hinweise (§0.1, sobald die Datei fehlerfrei ist). Ein `fix`, dessen Bereich nicht im Text liegt oder ein Zeichen zerschneidet, wird nicht angewandt. Die Datei wird nur geschrieben, wenn sich ihr Text ändert: in eine neue Temp-Datei im selben Ordner (ihr Name besteht schon, wird die Datei nie angefasst, sondern ein anderer Name genommen), auf die Platte geschrieben und dann umbenannt; sie behält die Zugriffsrechte der alten Datei. Eine Datei, die sich für den Benutzer nicht zum Schreiben öffnen lässt (Modus ohne Schreibrecht des Besitzers, fremde Datei, ACL), bleibt unverändert (Exit 2, Meldung `cannot write <datei>: file is read-only`). Ein symbolischer Link bleibt ein Link: geschrieben wird die Datei, auf die er zeigt (bei einem Link ins Leere ist die Datei nicht lesbar, Exit 2). Je geänderter Datei stehen auf stdout zuerst die geänderten Zeilen und dann `fixed <n> in <datei>` (`n` = Zahl der angewandten `fix`). Verglichen wird der Inhalt vor dem ersten Schreiben mit dem nach dem letzten, Zwischenrunden erscheinen nicht. Jeder Block benachbarter geänderter Zeilen ist eine Zeile `<datei>:<zeile>`, dann alle alten Zeilen hinter `  - `, dann alle neuen hinter `  + `, ganz, mit ihrer Einrückung und ohne Zeilenende; `<zeile>` zählt in der neuen Datei, und wurden nur Zeilen entfernt, ist es die Nummer der Zeile, die nun dort steht. Nichts wird gekürzt. Unterscheidet sich eine Datei nur in Zeilenenden, steht nur die `fixed`-Zeile. Danach folgen auf stderr die verbleibenden Diagnosen im Textformat von `dif check`. Eine Datei mit `L1.utf16` oder `L1.invalid_utf8` bleibt unverändert. Exit-Codes: §0.4. Beispiel: `dif fix main.dif` macht aus `var x = 5;` die Zeile `int x = 5` (`R2.decl_needs_type`, `L3.semicolon`), zeigt beide Zeilen und meldet `fixed 2 in main.dif`.

### 0.3b Anordnung des Quelltexts: `dif fmt`

**`dif fmt [--check] <datei.dif | ordner | ->`** bringt eine Datei in eine Form: ihren Leerraum und die Formen aus §0 (Rümpfe, Klammern, Kommas, Muster, `err`, Felder, Varianten). Sonst bleibt jedes Token, und jeder Kommentar bleibt, in derselben Reihenfolge. Das Programm bedeutet danach dasselbe. Der Compiler nimmt jede Anordnung an.

- **Rumpf hinter `:`.** Ein Rumpf aus einer Anweisung steht hinter `:`, wenn die ganze Zeile hineinpasst (§0); bei einer Funktion, einem Funktionsliteral und einem `if` als Wert fällt dabei das `return` vor dem Wert weg, wo er das Ergebnis des Rumpfs ist. Klammern über mehrere Zeilen bleiben oder entstehen, wenn
  - die Zeile länger als 100 Zeichen wäre; sie zählt vom ersten Tab bis zu ihrem nächsten Umbruch, mit allem, was hinter dem Rumpf folgt;
  - die Anweisung selbst einen Block hat, außer einem kurzen `if` ohne `else` hinter `for` und `while` (`for int x in xs: if x > 0: n += x`, genau eines, R3); ein `if` als Wert und ein Funktionsliteral hinter `:` zählen nicht als Block;
  - sie über mehrere Zeilen geht oder einen Raw-String hat, oder ein Kommentar im Rumpf steht;
  - der Kopf über der Zeile seines `{` beginnt (ein Umbruch im Kopf, ein mehrzeiliges Funktionsliteral, ein Raw-String).

  In einer Zeile, aber mit Klammern, stehen eine Deklaration, `defer` und ein `return` ohne Wert in einem Literal (`if a { int x = 1 }`), denn hinter `:` sind sie nicht erlaubt oder hätten keinen Nutzen, und ein Funktionsliteral in der alten Form mit Rückgabetyp (R26). Ein `test` und ein leerer Rumpf bleiben, wie sie sind.
- **`else`-Ketten** sind einheitlich: alle Zweige kurz oder alle mehrzeilig. Als Anweisung behalten sie immer Klammern (`if a { f() } else { g() }`); ein `if` darin ändert nie, zu welchem `if` ein `else` gehört. Als Wert steht jeder Zweig hinter `:`; endet ein Zweig vor dem letzten selbst mit einem `if` als Wert, behält die äußere Kette ihre Klammern. Reichte der letzte Zweig hinter `:` weiter als vorher, kommen Klammern um das `if`: `if c { 2 } else { 3 } * 4` wird `(if c: 2 else: 3) * 4`.
- **Fälle.** Jeder Fall wird für sich beurteilt: `case ok n: print(n)` oder die Anweisungen eine Ebene tiefer auf eigenen Zeilen. Ein Kommentar hinter dem `:` oder zwischen den Anweisungen hält den Fall mehrzeilig.
- **`switch` als ganzer Rumpf** einer Funktion oder als ganzer Wert eines Literals steht hinter dem `:`, auch über mehrere Zeilen: `int area(Shape s): switch s {`, `void show(Shape s): switch s {`. Ist in einer Funktion mit Rückgabewert jeder Fall nur ein `return` mit einem Wert, gibt der `switch` ihn selbst: aus `case Dot: return 0` wird `case Dot: 0`. Bei `void|E`, und wenn ein Fall mehr tut oder ein Funktionsliteral zurückgibt, bleiben die `return` stehen.
- **Von außen nach innen.** Ist eine Zeile zu lang, bricht zuerst der äußere Rumpf um, danach wird der innere neu beurteilt. Stehen mehrere nebeneinander in einer Zeile, etwa zwei Funktionsliterale in einem Aufruf, wird von links nach rechts beurteilt.

```
int sign(int n) {
	if n < 0: return -1
	// zero and more
	return if n == 0: 0 else: 1
}

str marks([]Seat row): row.map(Seat s: if s == Taken: "X" else: ".").join(" ")
```

- **`some` und `err`** verlieren ihre Klammern, wenn der Wert ohne sie derselbe bleibt: `err(E.V)` wird `err E.V`, `case ok(n):` wird `case ok n:`. Sie bleiben um einen Operator mit zwei Seiten, ein `if`, ein `try … or` und ein Funktionsliteral (`err(n + 1)`, denn `err n + 1` wäre `(err n) + 1`), um einen Umbruch oder Kommentar, vor `.` und `[`, und wo sie ein `{` im Kopf schützen.
- **Felder** mit der gleichnamigen Variablen stehen ohne Wert: `Item{name: name}` wird `Item{name}`.
- **Klammern** um eine ganze Kopfzeile (`if`, `while`, `for … in`, `switch`) und um einen Elementtyp entfallen, wenn sie nichts bewirken. Sie bleiben um ein `{`, um einen Zeilenumbruch, hinter dem Ende eines Raw-Strings, in `while (run) {}` (sonst das Literal `run{}`) und in `for ?int x in (try f()) {` (ohne sie gilt `try` jedem Element, R11). Klammern an anderer Stelle bleiben, auch überflüssige.
- **Kommas.** Steht die schließende Klammer von Argumenten, Parametern, Typparametern, einer Liste, eines Struct- oder Map-Literals am Anfang einer Zeile, steht hinter dem letzten Wert ein Komma, sonst keines. Die Varianten eines `enum` stehen in einer Zeile mit `, ` oder, sobald der Autor eine davon umbricht, jede auf ihrer Zeile ohne Komma.
- **Muster** verlieren ihre Typen, die der Compiler sonst als Fehler meldet (R10): `case Shape.Rect(int w, h):` wird `case Shape.Rect(w, h):` und mit Typen `case Rect(w, h):`. Hat ein Typ oder eine Klammer einen Kommentar in sich, bleibt die Stelle, wie sie ist.
- **Felder eines Struct-Literals** stehen in der Reihenfolge der Deklaration: `P{y: 2, x: 1}` wird `P{x: 1, y: 2}`, auch bei einem Struct aus einem Modul und bei einem generischen. Weil ein Literal von links nach rechts ausgewertet wird (R5), geschieht das nur, wenn kein Wert eine Wirkung haben oder abbrechen kann: alle sind Literale (auch mit Vorzeichen, Strings mit `{…}` und Funktionsliterale), Namen, Feldzugriffe oder daraus gebaute Listen, Maps, Struct-Literale und `err(…)`. Mit einem Aufruf (auch einer Variante mit Werten), einem Index, einer Rechnung, einem `if`, einem inneren Literal, dem ein Feld mit Vorgabewert fehlt, oder einem Kommentar im Literal bleibt die Reihenfolge.
- **Varianten** stehen ohne ihr `enum`, wo die Stelle es nennt (R9) und der Name allein nichts anderes bedeutet: `s = Seat.Free` wird `s = Free`, `case Seat.Held(n):` wird `case Held(n):`, auch rechts von `==`, in `err …`, in einem Zweig und in der Liste von `for Seat s in [Seat.Free]`. `Seat.Free` bleibt: ohne Stelle (`print(Seat.Free)`), links von `==`, im Argument eines generischen Aufrufs, das einen Typparameter bestimmt, im ersten Ergebnis eines Funktionsliterals, wo nur dieses seinen überflüssigen Rückgabetyp nennt (R26), neben einem Typ, einem Typparameter, einer Konstanten oder einem anderen Namen `Free` und bei einem kleingeschriebenen Namen.
- **Aufruf hinter `:`.** Ob `f()` als Rumpf eines Funktionsliterals oder einer Funktion mit `void|E` ein Ergebnis oder eine Anweisung ist, sagt nur sein Typ. Mit Typen wird aus einem zu langen Rumpf `{ return f() }` oder `{ f() }`; ohne sie bleibt er hinter dem `:`, gleich wie lang die Zeile ist.
- **Fehler in Namen, Typen und Modulen.** Die Reihenfolge der Felder, Varianten ohne `enum` und ein zu langer Aufruf hinter `:` brauchen die Typen des Programms; `dif fmt` lädt dafür die Module wie `dif check`. Hat das Programm einen Fehler oder fehlt ein Modul, entfallen nur sie, ohne Meldung und mit Exit 0: die lange Form bleibt. Im Code innerhalb von `{…}` eines Strings ändert `dif fmt` nichts. Ist der Fehler behoben, kann `dif fmt` dieselbe Datei deshalb noch einmal ändern.
- **Übrige Zeilenumbrüche** bleiben, wo sie stehen, auch in `( )`, `[ ]`, `{ }` und nach Operatoren; lange Zeilen bricht `dif fmt` nicht um.
- **Einrückung.** Ein Tab je Ebene. `case` und `default` stehen auf der Ebene ihres `switch`, die Anweisungen darunter eine tiefer. In einer mehrzeiligen Klammer stehen Werte eine Ebene tiefer als die Zeile mit der öffnenden Klammer, eine schließende am Zeilenanfang auf deren Ebene; öffnet eine Zeile mehrere Klammern, zählt das als eine Ebene. Eine Fortsetzungszeile (§1.3, oder mitten in einem Wert) steht eine Ebene tiefer als die Zeile, in der die Anweisung oder der Wert beginnt, auch die zweite und dritte. Der Block einer Anweisung richtet sich nach der Zeile, in der sie beginnt.
- **Abstände.** Ein Leerzeichen um binäre Operatoren und Zuweisungen, nach `,` und `:`, vor `{` und innen an den Klammern eines einzeiligen Blocks (`{ return x }`). Keines nach einem Vorzeichen (`-x`, `!a`, `~b`), um `.`, innen an `( )` und `[ ]`, vor `(` und `[` hinter einem Namen, im Typ (`[]?int`, `map[str]int`, `int|E`) und an den Klammern eines Struct- oder Map-Literals (`P{x: 1}`, `{"a": 1}`). Leere Klammern in einer Zeile sind `{}`. Wo zwei Tokens ohne Leerzeichen andere wären, bleibt eines: `- -x`, `5 .abs()`.
- **Leere Zeilen.** Höchstens eine hintereinander; keine am Anfang und Ende der Datei, nach einer öffnenden und vor einer schließenden Klammer. Leerraum am Zeilenende entfällt, auch hinter einem Kommentar. CR LF wird LF. Eine Datei endet mit genau einem Zeilenende, eine ohne Code und Kommentar ist leer.
- **Strings**, Raw-Strings, rune-Literale und der Text in `{…}` bleiben Byte für Byte, auch CR LF in einem Raw-String.
- **Kommentar auf eigener Zeile.** Er steht auf der Ebene des Codes darunter, vor einer schließenden Klammer auf der des Codes darüber. Vor `case` und `default` gilt die Spalte, die er vorher hatte: ist sie die von `case`, steht er wie `case`, sonst wie die Anweisungen darüber.
- **Kommentar hinter Code.** Ein Leerzeichen trennt ihn vom Code. Haben direkt aufeinanderfolgende Zeilen derselben Ebene alle Code und einen Kommentar dahinter, beginnen ihre Kommentare in derselben Spalte, ein Leerzeichen hinter der längsten dieser Zeilen. Eine Gruppe endet also an einer leeren Zeile, einer Zeile ohne Kommentar, einer Zeile nur mit Kommentar und einer Zeile anderer Ebene. Nie ausgerichtet wird die letzte Zeile von etwas Mehrzeiligem: eine, die mit `)`, `]` oder `}` beginnt oder auf der ein Raw-String endet. Die Breite zählt Zeichen wie die Spalten der Diagnosen (Codepoints); ein Zeichen, das ein Terminal doppelt breit zeigt, zählt eins.

```
int width = 3    // aligned with the next two lines
bool ok = true   // a
if width > 2 {   // b
	print(width) // another level, another group
} // the end of a block is never aligned
```

**Aufruf.** Ein Ordner wird wie bei `dif fix` durchsucht. Geschrieben wird nur eine Datei, die sich ändert, auf demselben Weg wie bei `dif fix` (Zugriffsrechte und Links bleiben, `cannot write <datei>: file is read-only`); stdout nennt sie mit `formatted <datei>`. `--check` schreibt nichts und nennt jede abweichende Datei mit `not formatted <datei>`. `dif fmt -` liest den Quelltext von stdin und schreibt das Ergebnis nach stdout; Meldungen nennen ihn `<stdin>`. Eine Datei mit einem lexikalischen oder syntaktischen Fehler bleibt, wie sie ist (bei `-` bleibt stdout leer), ihre Diagnosen stehen auf stderr wie bei `dif check`; die anderen Dateien eines Ordners werden trotzdem bearbeitet. Fehler in Namen, Typen und Modulen hindern nicht; bei `-` werden Module vom Arbeitsordner aus gesucht. Exit-Codes: §0.4.

### 0.3c Ausgabe im Terminal

Die Texte dieser Spezifikation gelten für jeden Ausgabekanal, der **kein Terminal** ist (Pipe, Datei, CI), und mit `--json` immer. Ist ein Kanal ein Terminal, zeigt `dif` dort dieselben Angaben gestaltet; stdout und stderr zählen getrennt. Die gestaltete Form ist für Menschen und kann sich ändern: Werkzeuge lesen die Pipe oder `--json`. Exit-Codes hängen nie davon ab.

- **Diagnose.** Unter Meldung und Stelle steht die Quellzeile, der betroffene Teil ist mit `^` markiert; eine zu lange Zeile wird um ihn herum gekürzt (`…`). Am Ende nennt eine Zeile das Ergebnis (`✗ 2 errors · 1 can be fixed with dif fix kino.dif`, `✓ kino · 84 KB · 0.52 s`); in einer Pipe fehlt sie.
- **Farbe.** Nur die 16 Standardfarben. `NO_COLOR` (nicht leer) und `TERM=dumb` oder ein fehlendes `TERM` schalten sie ab. Auch die Abbruchmeldung eines Programms (§0.3) und `error: …` aus `main` (R12) sind im Terminal farbig, der Text ist derselbe.
- **Statuszeile.** Arbeitet ein Befehl länger als 150 ms, zeigt stderr den laufenden Schritt und die Zeit, bei `dif test` die fertigen von allen Tests. Sie verschwindet vor jeder anderen Ausgabe, vor dem Start des Programms und bei einem Abbruch durch ein Signal. Ohne Terminal auf stderr, mit `--json`, bei `TERM=dumb` und im Hintergrund gibt es sie nicht.
- **Fremder Text.** Steuerzeichen, unsichtbare Zeichen und Zeichen, die die Schreibrichtung ändern, stehen in Quellzeilen, Dateinamen, Testnamen und Testausgaben als `\u{…}`. Ohne UTF-8 in `LC_ALL`, `LC_CTYPE` oder `LANG` gilt das für alles außer ASCII. Die Ausgabe eines Programms unter `dif run` bleibt unberührt.
- **Breite.** Die kleinere aus Fensterbreite und `COLUMNS`, sonst 80.

### 0.3d Nachschlagen: `dif doc` und `dif llms`

`dif doc` zeigt, was die Sprache und die Standardbibliothek bereitstellen, auf stdout und ohne eine Datei zu lesen. Signaturen stehen so da, wie man sie in difficulty schreibt, darunter eingerückt der Kommentar.

| Aufruf | Ausgabe |
|---|---|
| `dif doc` | Übersicht: eingebaute Typen und Module, je eine Zeile |
| `dif doc json`, `dif doc std.json` | das Modul: wozu es dient, ein Beispiel, alles Öffentliche mit Signatur und Kommentar; `struct` und `enum` ganz |
| `dif doc str`, `int`, `u8`, `f64`, `rune`, `bool`, `list`, `map` | alle Methoden des Typs; `dif doc '[]T'` und `dif doc 'map[K]V'` sind dasselbe wie `list` und `map` |
| `dif doc json.decode`, `str.split`, `json.Value`, `json.Value.at`, `print` | ein Eintrag; ein Typ mit seinen Methoden; Deklarationen mit gemeinsamem Kommentar stehen zusammen |

- **Unbekannter Name.** Exit-Code 2, auf stderr eine Zeile: `` dif: there is no `jsn`; did you mean `json`? ``, `` dif: `str` has no `splt`; did you mean `str.split`? ``. Ein Vorschlag kommt, wenn ein Buchstabe fehlt, zu viel oder falsch ist oder zwei benachbarte vertauscht sind, bei längeren Namen auch bei etwas mehr. Ein Name ohne sein Modul oder seinen Typ nennt alle, die ihn haben: `` there is no `parse`; did you mean `cli.parse` or `csv.parse` or `json.parse`? ``. Ohne Vorschlag nennt die Zeile den Aufruf, der alles zeigt. Nicht öffentliche Namen gibt es für `dif doc` nicht.
- **Quelle.** Für Module in difficulty die `pub`-Deklarationen und der `//`-Block darüber. Eigene Module des Programms und C-Header zeigt `dif doc` noch nicht.
- **`dif llms`** gibt die `llms.txt`, die zu diesem Compiler gehört, Byte für Byte aus: die Kurzreferenz der Sprache für Sprachmodelle.

### 0.4 Exit-Codes von `dif`

| Code | `dif check`, `dif fix`, `dif fmt` | `dif run`, `dif build`, `dif test` |
|---|---|---|
| 0 | keine Diagnose (bei `dif fix` nach dem Anwenden der Fixes; Hinweise zählen nicht); bei `dif fmt` alles angeordnet | gebaut, bei `dif run` gelaufen: der Exit-Code des Programms; bei `dif test` alle Tests bestehen |
| 1 | Diagnosen (bei `dif fix` bleibt nach dem Anwenden ein Fehler); bei `dif fmt` nur lexikalische und syntaktische, bei `dif fmt --check` auch: eine Datei weicht ab | Diagnosen (die Datei lässt sich nicht übersetzen, oder ein `extern`-Block passt nicht zu seinem Header, R17); bei `dif test` scheitert ein Test (R18); bei `dif run` der Exit-Code des Programms, 1 bei einem Fehler aus `main` und bei Ausgabe, die sich nicht schreiben lässt (§4.1) |
| 2 | falscher Aufruf, Datei nicht lesbar (bei `dif fix` und `dif fmt` auch: Datei nicht schreibbar) | falscher Aufruf, Datei nicht lesbar, kein C-Compiler gefunden (`$CC`, sonst `cc`, `gcc`, `clang`); bei `dif test` Diagnosen (R18); bei `dif run` ein Abbruch des Programms (R14) oder ein Signal |
| 3 | – | **interner Fehler:** der C-Compiler lehnt das C ab, das `dif` erzeugt hat. Das ist ein Fehler von `dif`, nicht des Programms (falsche `extern`-Blöcke sind Diagnosen, R17): stderr nennt die Meldung des C-Compilers, es entsteht kein Programm und kein Test läuft |

`dif doc` und `dif llms` enden mit 0, mit 2 bei einem unbekannten Namen oder falschen Aufruf (§0.3d).

Lässt sich stdout nicht schreiben (voller Datenträger), sagt jeder Befehl das einmal auf stderr, `dif: cannot write to stdout: No space left on device (os error 28)`, macht seine Arbeit zu Ende und endet mit 1. Liest am anderen Ende einer Pipe niemand mehr (`| head`), ist das kein Fehler. Ist stdout schon beim Start geschlossen (`>&-`), gilt es als `/dev/null`, auch für das Programm von `dif run`; ein mit `dif build` gebautes Programm meldet es (§4.1). Nur `dif fmt -` endet mit 2, wenn sich das Ergebnis nicht schreiben lässt.

`dif run <datei.dif> [args]` übergibt alles hinter dem Dateinamen unverändert und in Reihenfolge an das Programm (`os.args()`, §4.6), auch `-x`, `--json`, `--` und leere Argumente; vor dem Dateinamen steht keine Option. `dif run` gibt den Exit-Code des Programms weiter, auch den von `os.exit(n)` (§4.6); wer den Code 3 des Compilers von einem Code 3 des Programms trennen will, nimmt `dif build` und startet das Programm selbst. `dif run` lässt das Programm weniger optimieren als `dif build` (`-O1` statt `-O2`): es startet früher und rechnet etwas langsamer, die Ausgabe ist dieselbe. Das erzeugte C braucht die Mathematikbibliothek (`round`, `floor`, `sqrt`, `fmod`); `dif` übergibt dem C-Compiler `-lm`.

### 0.5 Meldungs-IDs

Jede Meldung des Compilers hat genau eine ID (§0.3a); die Tabelle nennt sie mit dem Meldungstext (`…` steht für eingesetzte Namen, Typen und Werte). In der Spalte „Fix“ steht „ja“, wenn `--json` für diese Meldung einen `fix` liefert. Ein Test hält die Tabelle und den Compiler in Einklang: jede ID des Compilers steht hier und umgekehrt.

| ID | Fix | Meldung |
|---|---|---|
| `H1.param_copy` |  | `…` is changed here but taken without mut: every call copies it unless the caller passes its last use |
| `H2.slice_to_end` | ja | `…` is the end, where `slice` goes by itself |
| `L1.invalid_utf8` |  | byte … is not valid UTF-8 |
| `L1.invisible` | ja | invisible character U+… is only allowed in strings and comments |
| `L1.non_ascii` |  | `…` is used in the code, but is only allowed in strings and comments (the name `…` contains `…`, which is not an ASCII letter) |
| `L1.unexpected_char` |  | `…` is not used in difficulty |
| `L1.utf16` |  | this file is UTF-16, source files are UTF-8 |
| `L10.raw_indent` |  | this line does not begin with the indentation of the closing backtick (expected `2 tabs`, found `8 spaces`) |
| `L10.raw_single_line` | ja | this raw string is on one line, but a raw string starts with a line break |
| `L10.raw_unclosed` |  | raw string is not closed (on this line) |
| `L2.block_comment` |  | block comments `/* … */` do not exist |
| `L2.doc_comment` | ja | `///` does not exist: every comment starts with `//` |
| `L2.interp_comment` |  | this comment is inside the `{…}` of a string, which takes only a value |
| `L3.semicolon` | ja | `;` is not used in difficulty |
| `L4.int_too_big` |  | the number `…` is larger than 2^64 - 1, the largest value of any integer type |
| `L4.span_too_big` |  | `…` is too long: an int holds at most … |
| `L5.string_in_value` |  | the string that starts here, inside `{…}`, is not closed (this `"` ends the string, but its `{…}` is still open) |
| `L5.string_unclosed` |  | string is not closed on this line |
| `L6.bad_unicode_escape` |  | `…` names no character |
| `L6.brace_unclosed` |  | `{` in a string is not closed |
| `L6.quote_before_brace` | ja | this `"` ends the string in front of the `}` of its `{…}` |
| `L6.not_unicode` |  | `…` is not a Unicode character |
| `L6.single_rbrace` | ja | single `}` in a string |
| `L6.unknown_escape` |  | unknown escape `…` |
| `L7.incdec` | ja | `++` / `--` does not exist |
| `L7.wrap_operator` | ja | `+%` / `-%` / `*%` does not exist |
| `L8.bad_digit` | ja | `…` contains `…`, which is not a hex digit (an octal digit, a binary digit) |
| `L8.exponent_digits` |  | `…` is not a number: no digit follows the `e` |
| `L8.exponent_underscore` |  | `…` has a `_` in its exponent |
| `L8.leading_zero` |  | the number `…` starts with a zero |
| `L8.method_on_literal` |  | `…` needs parentheses around the number |
| `L8.number_tail` |  | `…` is not a number: `…` directly follows the digits |
| `L8.prefix_case` | ja | `…` does not start with `0x` (`0o`, `0b`) and a digit |
| `L8.prefix_no_digits` |  | `…` is not a number: it has no digits |
| `L8.unit_apart` | ja | `…` is not a number: a unit directly follows the digits |
| `L8.unit_fraction` | ja | `…` is not a number: only a whole number takes a unit of time |
| `L8.unit_name` | ja | `…` is not a number: the unit for … is `…` (there is no unit for weeks) |
| `L8.unit_sum` | ja | `…` is not a number: a number has one unit |
| `L9.rune_empty` |  | `''` holds no character, but a rune is exactly one |
| `L9.rune_many` |  | `…` holds more than one character, but a rune is exactly one |
| `L9.rune_unclosed` |  | rune literal is not closed |
| `S1.assign_in_cond` | ja | `=` assigns; compare with `==` |
| `S1.assign_target` |  | cannot assign to `…`: it is not a variable, field or element |
| `S1.assert_parens` |  | `assert` needs parentheses around its condition |
| `S1.block_unclosed` |  | this block is never closed |
| `S1.case_string_interp` |  | this case value contains `{…}`, but a case compares with a fixed string |
| `S1.else_without_if` |  | this `else` has no `if` in front of it |
| `S1.empty_interp` |  | the `{}` in this string holds no value |
| `S1.empty_params` |  | `void` is in the parameter list of `…`, but is not a parameter |
| `S1.expected_case` |  | expected `case` or `default`, found … |
| `S1.expected_case_value` |  | expected a case value, found … |
| `S1.expected_error_type` |  | expected the error type after `\|`, found … |
| `S1.expected_expr` | ja | expected an expression, found … |
| `S1.expected_in` |  | expected `in`, found … |
| `S1.expected_name` |  | expected a name, found … |
| `S1.expected_op` |  | expected `…`, found … |
| `S1.expected_type` |  | expected a type, found … |
| `S1.expected_use` |  | expected a module name after `use`, found … |
| `S1.f32_unavailable` |  | `f32` is not available in v0 |
| `S1.fn_needs_params` |  | function `…` needs a parameter list |
| `S1.format_spec` | ja | `{…}` has a format after the `:`, which does not exist |
| `S1.interp_escape` | ja | a string inside the `{…}` of a string begins and ends with `"`, not with `\"` |
| `S1.interp_extra` |  | the `{…}` of a string holds one value, but … follows it |
| `S1.interp_forbidden` |  | a raw string cannot stand inside the `{…}` of a string (`{{` opens a `{…}` in a string, whose value cannot begin with `{`) |
| `S1.interp_if` |  | the `:` of this `if` starts a format, because it stands in the `{…}` of a string |
| `S1.interp_string` |  | this `{…}` holds only the string `…`, which needs no `{…}` |
| `S1.needs_value` |  | `…` needs a value: …(x) (`some` has no value, and it works only in a case of a switch) |
| `S1.nested_function` |  | `…` is declared inside `…` (the test), but functions cannot be nested |
| `S1.rbrace_missing` |  | expected `}` to close `{`, found … |
| `S1.reserved_name` |  | `…` is a reserved word and cannot be a name |
| `S1.stray_rbrace` |  | this `}` closes nothing: no block is open here |
| `S1.struct_lit_header` | ja | `…{…}` needs parentheses here: its `{` would start the block |
| `S1.struct_lit_unclosed` |  | expected `}` to close `…{`, found … |
| `S1.too_deep` |  | nesting is deeper than … levels |
| `S1.too_many_ops` |  | this expression has more than … operators |
| `S1.type_nested` |  | `…` has a `?` or `\|E` too many |
| `S1.unclosed_bracket` |  | `(` (`[`) is never closed |
| `S1.unexpected_token` |  | unexpected … after … |
| `S2.chained_cmp` |  | `…` changes the direction: a chain only rises or only falls (chains `==` or `!=`, but these compare only two values) |
| `S2.word_operand` | ja | `…` takes only `…` here, not `…` |
| `S3.mixed_and_or` |  | `&&` and `\|\|` are mixed without parentheses |
| `S4.no_effect` |  | `…` does nothing as a statement |
| `R1.main_params` |  | `main` takes no parameters |
| `R1.main_signature` |  | `main` returns …, but must return void or void\|E |
| `R1.no_main` |  | no `main` function |
| `R1.stmt_outside_fn` |  | statement outside a function |
| `R2.decl_needs_type` | ja | `…` has no type: `var` does not say which one |
| `R2.foreign_fn_keyword` |  | this function starts with `…` instead of its return type |
| `R2.literal_param_type` |  | the parameter `…` of this function literal has no type |
| `R2.loop_var_type` |  | the loop variable `…` has no type |
| `R2.needs_value` |  | `…` needs a value |
| `R2.not_declared` |  | `…` is not declared |
| `R2.return_first` |  | the return type of `…` comes after the parameters, but belongs in front of the name |
| `R2.second_name` | ja | `typedef` (`type … = …`) does not exist: a type has no second name |
| `R2.second_name_pub` | ja | `typedef` (`type … = …`) does not exist: a type has no second name |
| `R2.second_name_use` | ja | `…` is only a second name for `…` |
| `R2.type_first` |  | the type of `…` comes after its name, but belongs in front of it |
| `R3.body_expected_brace` |  | expected `{` to start the body of … (`if`, the function), found … |
| `R3.body_next_line` | ja | the `{` of … is on the next line, but belongs at the end of this one (of this function literal …, but belongs behind its parameters) |
| `R3.branch_expected_brace` |  | expected `{` to start a branch, found … (expected `:` behind `else`, found …) |
| `R3.case_next_line` |  | … is on the line of `switch`, but its cases start on the next line (`{` stands behind the `:` of `case`, but a case has no braces; … follows a `case` that is complete on its line) |
| `R3.colon_before_block` | ja | a `:` stands in front of this block, but a block follows its header directly |
| `R3.colon_declaration` |  | a declaration stands behind the `:` of …, which takes only a value |
| `R3.colon_no_body` |  | nothing stands behind the `:` of … (`if`, the function, the function literal `…`; no value stands behind this `:`) |
| `R3.colon_return` | ja | `return` stands behind this `:`, but the `:` already means that the value is returned |
| `R3.colon_statement` |  | … stands behind the `:` of …, which takes only a call, an assignment, return, break or continue (return or a switch; return or continue; return, break, continue or a one-line if) |
| `R3.elif` | ja | `elif` does not exist |
| `R3.else_next_line` | ja | this `else` is on a new line, but belongs after the `}` of the line before |
| `R3.else_one_line` | ja | this `else` follows an `if` with a one-line body, which takes no else (this `…` has a one-line body, but only a single `if` takes one) |
| `R3.fields_one_per_line` |  | … follows the field `…` (the `{` of `…`) on the same line, but each field needs its own line |
| `R3.if_behind_loop` |  | expected `:` and one statement for this `if` behind the `:` of `…`, found … |
| `R3.prototype` | ja | `…` is declared twice, and here it has no body |
| `R3.second_colon` | ja | a second `:` stands behind the `:` of … |
| `R3.switch_expected_brace` |  | expected `{` to start the body of `switch`, found … |
| `R3.two_statements` |  | two statements on one line |
| `R4.already_declared` |  | `…` is already declared at … |
| `R4.assign_const` |  | cannot assign to const `…` |
| `R4.change_const` |  | cannot change const `…` |
| `R4.const_chain` |  | `…` depends on more than … consts in a row |
| `R4.const_runtime` |  | the value of the global const `…` is known only when the program runs |
| `R4.depends_on_itself` |  | `…` depends on itself |
| `R4.field_twice` |  | `…` is given twice, first at … |
| `R4.local_const` | ja | `…` is a const inside a function (test), but `const` stands only outside of functions |
| `R4.no_field` |  | `…` has no field `…` |
| `R4.no_function` |  | `…` has no function `…` |
| `R4.no_method` | ja | `…` has no method `…` |
| `R4.not_enum` |  | `…` is not an enum of this module |
| `R4.no_variant` |  | `…` has no variant `…` |
| `R4.pass_const_mut` |  | cannot pass const `…` as mut |
| `R4.predefined_name` |  | `…` is a predefined name |
| `R4.process_command` | ja | `…` does not exist: `…` takes `input` and `limit` in the call (a call of `…` runs a program) |
| `R4.time_constant` | ja | `…` does not exist: a span of time is a number with a unit |
| `R4.unknown_name` | ja | unknown name `…` (`…` is not a const, and … has no variants; the field `…` has no value, and there is no variable `…`) |
| `R4.unknown_type` |  | unknown type `…` |
| `R4.variant_or_other` |  | `…` is the variant `…` and also the … `…` |
| `R4.var_outside_fn` |  | variable `…` outside a function |
| `R5.array_type` | ja | `…` is an array of fixed size, which does not exist |
| `R5.contains_itself` |  | `…` contains itself |
| `R5.default_effect` |  | this field default calls `…`, which has an effect |
| `R5.list_form` | ja | `…` is not how a list is written: `[]` goes in front of the element type (`…` is not how text is declared: its type is `str`) |
| `R5.map_form` |  | `…` is not how a map is written: a map type starts with `map` |
| `R5.missing_fields` |  | `…` needs a value for … |
| `R6.dead_change` |  | `…` is changed but never read afterwards |
| `R6.lost_copy` |  | the change to `…` is lost: `…` is a copy |
| `R6.mut_extra` | ja | `…` takes `…` without mut |
| `R6.mut_missing` | ja | `…` changes its `…`; pass it as mut |
| `R6.mut_not_arg` |  | `mut …` is not an argument of a call, and only those take mut |
| `R6.mut_not_place` |  | `…` is not a variable, field or element, so it cannot be passed as mut |
| `R6.mut_twice` |  | `…` goes into this call changeable twice |
| `R6.mut_unneeded` | ja | `…` is never changed; remove mut |
| `R6.mut_self_unneeded` |  | `self` is never changed; remove mut |
| `R7.changes_self_needs_var` |  | `…` changes self and needs a variable |
| `R7.constructor` |  | `…(…)` inside the struct (enum) `…` is a constructor, but there are none |
| `R7.method_inside` | ja | the method `…` is inside the struct (enum) `…`, but belongs behind it |
| `R7.mut_self_position` |  | `mut self` is a parameter of `…`, but not the first one (`…` has `mut self`, but is not a method) |
| `R7.method_receiver` |  | `…` is not a struct or enum of this module |
| `R7.self_outside_method` |  | `self` is used in `…`, which is not a method (outside a method) |
| `R7.static_method` |  | `…` inside the struct (enum) `…` has no `self`, so it is a function and belongs behind it |
| `R8.add_needs_number` |  | `add` needs number values, found … |
| `R8.alt_holds` |  | `…` holds …, but the cause is … |
| `R8.alt_values` |  | `…` has … values, but the cause is one |
| `R8.arg_count` |  | `…` takes … argument(s), found … (this call of `…` gives no value for `…`) |
| `R8.assign_fn` |  | cannot assign to function `…` |
| `R8.binary_types` | ja | cannot apply `…` to … and … |
| `R8.branch_types` |  | the branches of if (the cases of switch) give … and … |
| `R8.case_const` | ja | `…` is a const, but a case over … names a variant |
| `R8.case_const_type` |  | `…` is …, which a case cannot compare |
| `R8.case_local` |  | `…` belongs to this function, but a case compares only with a literal or a const outside of functions |
| `R8.case_range` |  | case … does not fit in … |
| `R8.case_type` |  | case … is …, the switch is over … |
| `R8.chain_void` |  | `…` needs a value, but the call before it returns nothing |
| `R8.const_not_fn` |  | `…` is a const, not a function |
| `R8.discard_void` |  | `…` has no result to discard |
| `R8.empty_list_place` |  | `[]` has no type here: nothing says what the list holds |
| `R8.empty_map_place` |  | `{}` has no type here: nothing says what the map holds |
| `R8.enum_as_struct` |  | `…` is an enum; write …Variant |
| `R8.enum_values_switch` |  | `….` cannot read a value of the enum …: only switch can |
| `R8.fn_as_value` |  | `…` is a function; call it: …(…) |
| `R8.index_str` |  | `…` is a str, and a str cannot be changed in place |
| `R8.index_type` |  | cannot index … |
| `R8.int_range` |  | this value does not fit in int, which goes from -2^63 to 2^63 - 1 |
| `R8.local_not_fn` |  | `…` is …, not a function |
| `R8.map_needs_value` |  | `map` needs a literal that returns a value, found … |
| `R8.missing_return` |  | `…` does not return a value on every path |
| `R8.module_as_value` |  | `…` is a module, not a value |
| `R8.no_field_type` |  | … has no field `…` |
| `R8.no_method` |  | … has no method `…` |
| `R8.not_callable` |  | `…` is not a function and cannot be called (`…` is …, not a function) |
| `R8.range_arity` |  | `range` takes 1 or 2 arguments, found … |
| `R8.return_needs_value` |  | `…` returns …; give `return` a value |
| `R8.return_void_value` |  | `…` returns nothing; remove the value (`…` is a value, but nothing is returned here: a call or an assignment stands behind this `:`) |
| `R8.struct_form` | ja | `…` is a struct, and its fields stand in braces, not in `(…)` (this value of `…` does not name its type: `{` alone starts a map) |
| `R8.switch_wrong_type` |  | `…` needs a switch over … found … |
| `R8.test_return_value` |  | a test returns nothing; remove the value |
| `R8.type_as_value` |  | `…` is a type, not a value |
| `R8.type_mismatch` |  | expected …, found … |
| `R8.unary_type` |  | cannot apply `…` to … |
| `R8.variant_arity` |  | `…` takes … values, found … |
| `R8.variant_needs_values` |  | `…` needs its values: …(…) |
| `R8.variant_no_values` |  | `…` has no values; write … |
| `R8.variant_values` |  | `…` has the values … |
| `R8.void_not_type` |  | `void` is not the type of a value: it says that a function returns nothing |
| `R8.void_value` |  | `…` has no value … (to put into a list, a map, `some`; for the parameter or field `…`) |
| `R9.condition` | ja | condition is …, not bool |
| `R9.operand` |  | operand of `…` is …, not bool |
| `R10.case_duplicate` |  | case … is already handled at … |
| `R10.case_multi_bind` |  | this case has several values, so it cannot name what `…` holds |
| `R10.default_needed` |  | switch over … needs default |
| `R10.default_not_last` |  | this case comes after the default at …:…, which must be the last branch |
| `R10.default_unreachable` |  | default is never reached: every variant is handled |
| `R10.new_name_case` |  | `…` would be a new name here, but a new name in a pattern starts with a lower case letter |
| `R10.none_no_value` |  | `none` has no value |
| `R10.nothing_bound` |  | this pattern names none of the values of `…`, so it needs no `(_)` |
| `R10.ok_no_value` |  | `ok` has no value in … |
| `R10.pattern_type` | ja | this pattern gives `…` a type, but `…` already tells it |
| `R10.swapped_names` |  | `…` stands for the value `…` of `…` here, but `…` is another value of it |
| `R10.switch_missing` |  | switch does not handle … |
| `R10.switch_type` |  | cannot switch over … |
| `R10.two_defaults` |  | switch has two defaults |
| `R10.variant_qualified` |  | `…` is a variant of `…`, but its type is missing in front of it |
| `R11.break_in_switch` |  | this `break` is directly inside a switch, where every case ends without one |
| `R11.break_outside_loop` |  | `break` outside a loop |
| `R11.c_for` |  | `for (…)` is the loop of C: `for` goes through a range or a list |
| `R11.continue_outside_loop` |  | `continue` outside a loop |
| `R11.dot_range` |  | `…..…` does not exist: `range` gives the numbers of a loop |
| `R11.io_lines_outside_for` |  | `….lines()` is used outside the head of a for loop, the only place where it works |
| `R11.map_loop_vars` |  | `…` is a map, but this loop has only one variable for key and value |
| `R11.not_iterable` |  | cannot loop over … |
| `R12.coalesce_left` |  | `??` needs a ?T or T\|E on the left, found … |
| `R12.err_place` |  | `err(…)` has no type here: it needs a place of type T\|E (is returned, but this function returns nothing) |
| `R12.error_sign` | ja | a type with an error is written `…`, not `…` |
| `R12.none_place` |  | `none` has no type here: it needs a place of type ?T (is returned, but this function returns nothing) |
| `R12.ok_pattern` |  | `ok(…)` is used as a value, but `ok` works only in a case of a switch |
| `R12.opt_void` |  | ?void has no value that could be missing |
| `R12.or_err_bind` | ja | `or err(…): …` does not exist |
| `R12.or_needs_result_fn` |  | `or` changes the error for the caller, but a test has none (this function returns …, without an error) |
| `R12.some_plain` |  | `some` needs a plain value, found … |
| `R12.some_value` | ja | `some …` is used as a value, but `some` works only in a case of a switch |
| `R12.try_error_mismatch` |  | `try` gives …, but the function returns … |
| `R12.try_needs_result_fn` |  | `try` hands a failure to the caller, but this function returns … |
| `R12.try_operand` |  | `try` needs a result of type T\|E or ?T, found … |
| `R13.unused_result` |  | result of `…` is never used |
| `R13.no_effect` |  | call of `…` has no effect |
| `R14.conv_inexact` |  | … is not an exact … |
| `R14.conv_range` |  | … does not fit in … |
| `R14.conv_rune` |  | … is not a valid rune |
| `R14.div_zero` |  | `…` is a division by zero |
| `R14.fixed_digits` |  | fixed: … digits, … |
| `R14.shift_range` |  | shift by … out of range 0..… |
| `R15.branch_no_value` |  | this branch of if (this case of switch) gives no value |
| `R15.if_needs_else` |  | this `if` is used as a value, but has none when its condition is false |
| `R15.no_branch_value` |  | no branch of this if (no case of this switch) gives a value |
| `R16.foreign_method` |  | `…` cannot be a method here: its type `…` belongs to another module |
| `R16.io_err` | ja | the error type of `std.io` is called `….Err`, not `….IoErr` |
| `R16.module_not_found` |  | module `…` not found |
| `R16.module_unreadable` |  | cannot read module `…`: … |
| `R16.not_imported` |  | `…` is not imported |
| `R16.not_public` |  | `…` is not public in module `…` |
| `R16.private_in_pub` |  | `…` is public but its type `…` is not |
| `R16.pub_inner` | ja | this `pub` is before …, but only a declaration at the top level can be public |
| `R16.pub_target` | ja | `pub` cannot go before …: only a struct, enum, function or const can be public |
| `R16.unknown_module` |  | unknown standard module `…` |
| `R16.use_cycle` |  | `use` makes a cycle: … |
| `R16.use_order` |  | `use …` comes after another declaration, but every `use` belongs above them |
| `R16.use_twice` |  | `…` is already used |
| `R17.extern_form` |  | `…` is not followed by its parameters in `( )` |
| `R17.extern_type` |  | `…` is `…`, which cannot go to C |
| `R17.header` |  | the C compiler finds no header `…` |
| `R17.not_in_header` |  | … declares no function `…` |
| `R17.not_linked` |  | `…` is declared in …, but the C library does not have it |
| `R17.pointer` |  | `…` is a pointer (works with a pointer), and pointers do not exist |
| `R17.signature` |  | `…` is declared differently in … |
| `R18.assert_panic_outside_test` |  | `assert_panic` is used in `…`, but works only inside a test |
| `R18.assert_panic_text` |  | `…` is not a fixed string, but assert_panic needs its text written out |
| `R18.example_form` |  | this example of `…` has `=` where `==` belongs (the `(` of this example of `…` is never closed, this example of `…` has no value behind `==`, … has more than one comparison, … spans more than one line, this example goes on behind the call of `…`) |
| `R18.example_function` |  | `…` gives no value, so an example cannot compare one (`…` changes a variable, and an example has none) |
| `R18.example_place` |  | this example calls `…`, but stands above `…` (… without a value in front of it, … on a value or a module, this example does not stand directly above `…`) |
| `R18.panics_head` | ja | `panics` in the test head does not exist |
| `R18.panics_needs_text` |  | the text for assert_panic is empty |
| `R18.renamed_check` | ja | `…` does not exist, this check is called `…` |
| `R18.test_name_plain` |  | this test name contains `{…}`, but a test name is plain text |
| `R18.test_needs_name` |  | this test has no name (the name of this test is empty) |
| `R18.test_nested` |  | this test is inside a function, but tests belong at the top level |
| `R18.test_twice` |  | test "…" is declared twice |
| `R28.no_print_value` |  | `…` has no value to print |
| `R28.no_text_value` |  | `…` has no value to put into text |
| `R23.not_a_call` |  | defer takes a call, not … |
| `R23.try` |  | defer cannot use `try`: `…` runs when the block ends and cannot leave the function there |
| `R25.default_effect` |  | the default of `…` calls `…`, which has an effect |
| `R25.default_reads_param` |  | the default of `…` reads `…`, but a default sees no parameter |
| `R25.mut_option` |  | `…` is `mut`, so every call gives a variable for it and it cannot have a default |
| `R25.named_argument` | ja | `…` is an argument of `…`, so its value stands without the name (`…` is a function value, which cannot take an argument by name) (this call cannot take an argument by name) |
| `R25.no_options` |  | `…` has a default, but … has no options |
| `R25.option_first` | ja | `…` is an argument of `…`, but its value stands behind the option `…:` |
| `R25.option_order` |  | the argument `…` of `…` stands behind the option `…` |
| `R25.option_twice` |  | the option `…` is given twice, first at … |
| `R25.option_without_name` | ja | `…` is an option of `…`, so its value needs the name (this value is an option of `…`, so it needs the name of one) |
| `R25.unknown_option` |  | `…` has no option `…` |
| `R26.block_argument` | ja | the block after the call of `…` is not an argument |
| `R26.function_not_value` |  | `…` is a function and can only be called or passed as an argument |
| `R26.literal_return_type` | ja | this function literal names its return type `…`, but a literal never does |
| `R27.constraint_every_type` | ja | `…` is not a constraint: every type has it |
| `R27.constraint_unknown` |  | `…` is not a constraint |
| `R27.empty_type_params` | ja | `…[]` names no type parameter; remove `[]` |
| `R27.infer_conflict` |  | `…` is … from `…` (or from the place), found … |
| `R27.instance_count` |  | `…` needs more than … instances |
| `R27.instance_depth` |  | the instances of `…` nest deeper than … levels |
| `R27.instance_size` |  | reading the types of all instances takes more than … characters |
| `R27.method_type_params` |  | the method `…` has its own type parameter `…`, but only its type can have one |
| `R27.struct_needs_type` |  | nothing here says which `…[…]` this is |
| `R27.type_arg_count` |  | `…` takes … type argument(s), found … (in a type) |
| `R27.type_arg_inferred` | ja | `[…]` does not belong here: the compiler finds the type itself |
| `R27.type_arg_inferred_variant` | ja | `[…]` does not belong here: the compiler finds the type itself |
| `R27.type_arg_missing` |  | cannot infer `…` for `…`: no place names the type |
| `R27.type_param_unused` |  | type parameter `…` is never used |
| `R27.void_type_arg` |  | `…` of `…` cannot be …: `…` is only a return type |
| `R28.no_cli_form` |  | `…` is `…`, and a command line has no form for it |
| `R28.no_csv_form` |  | `…` cannot be a row: … |
| `R28.no_json_form` |  | `…` has no JSON form: … |
| `R28.ordered_missing` |  | `…` needs `…` to be ordered, found … |
| `R28.ordered_needed` | ja | `…` needs `…` to be ordered |
| `R28.sort_unordered` |  | `sort` needs an ordered element type, found … |
| `R29.limit_unit` |  | `…` is … nanoseconds here, so `limit` stops the program at once |
| `R29.mode_decimal` | ja | `…` is a decimal number here, which is the mode 0o… |
| `R29.sleep_unit` |  | `…` is … nanoseconds here, so `…` returns at once |
| `R30.duplicate_key` |  | duplicate key … |
| `R30.map_entry_change` |  | `…` changes an entry inside its map, which is not possible |
| `R31.convert` |  | cannot convert … to … |

---

## 1. Lexik

### 1.1 Zeichen

Quelltext ist UTF-8. Nicht-ASCII-Zeichen sind nur in Strings, rune-Literalen und Kommentaren erlaubt, sonst `L1`. Andere Kodierungen liest der Compiler nicht:

- Beginnt eine Datei mit `FF FE` oder `FE FF`, ist sie UTF-16: `L1.utf16` an 1:1, Hinweis `save the file as UTF-8`, kein `fix`. `FF FE 00 00` (die Marke von UTF-32) fällt unter den nächsten Punkt, denn die Kodierung wird nicht geraten.
- Sonst ungültiges UTF-8 ist `L1.invalid_utf8` an der Stelle des ersten Bytes, an dem die Prüfung scheitert; die Meldung nennt es (`byte 0xFC is not valid UTF-8`), Hinweis `save the file as UTF-8`, kein `fix`.
- Eine BOM (U+FEFF) als erstes Zeichen der Datei ist `L1.invisible`, Hinweis `save the file as UTF-8 without BOM`; der `fix` entfernt sie.
- Eine BOM an anderer Stelle ist außerhalb von Strings und Kommentaren ein unsichtbares Zeichen wie die anderen (`L1.invisible`, Hinweis `remove it`, mit `fix`); in einem String oder Kommentar ist sie erlaubt.
- Der `fix` eines unsichtbaren Zeichens entfernt es. Ist es Leerraum, oder wären die Zeichen davor und dahinter ohne es ein anderes Token oder der Rand eines Kommentars (`/` und `/`, `=` und `=`, `<` und `<`), setzt der `fix` ein Leerzeichen, Hinweis `replace it with a normal space`. Zwischen den Teilen eines Namens, eines Schlüsselworts oder einer Zahl entfernt er es: sie stehen als ein Wort da.

```ebnf
letter  = "a" … "z" | "A" … "Z" | "_" ;
digit   = "0" … "9" ;
hexdigit = digit | "a" … "f" | "A" … "F" ;
IDENT   = letter { letter | digit } ;
```

Ein Bezeichner, der ein Schlüsselwort oder ein reserviertes Wort ist (§1.5), ist kein `IDENT`; an der Stelle eines Namens ist er `S1`, Hinweis `choose another name`. Ein Wort mit Buchstaben außerhalb von ASCII (`größe`) ist einmal pro Wort `L1`. `_` allein ist der Platzhalter „verwerfen“ (`_ = f()`), kein Name.

### 1.2 Kommentare

`//` bis Zeilenende. Die Dokumentation einer Deklaration ist der Block aus `//`-Zeilen direkt über ihr (`dif test` prüft die Beispiele darin, R18; `dif doc` zeigt ihn für die Standardbibliothek, §0.3d). `///` gibt es nicht: `L2` am ersten Schrägstrich, Meldung `` `///` does not exist: every comment starts with `//` ``, Hinweis `documentation is the // block directly above the declaration`, mit `fix` (`///` wird `//`). Gemeint sind genau drei Schrägstriche, auf die kein weiterer folgt; `////…` ist ein gewöhnlicher Kommentar. Jede Zeile mit `///` ist eine eigene Meldung. In einem String, einem Raw-String und einem Blockkommentar ist `///` Text; im Ausdruck einer Interpolation `{…}` ist es Code und wird gemeldet, ohne `fix` (ein `//` würde den Rest des Ausdrucks verschlucken), Hinweis `` the `{…}` of a string takes only a value; remove the slashes ``. `/* … */` gibt es nicht: `L2`, Hinweis `use // for comments`. Ein `/* …` ohne `*/` endet mit seiner Zeile; ein `/* … */` über mehrere Zeilen beendet die Zeile wie ein Zeilenumbruch.

**Kommentar in einer Interpolation.** Im Ausdruck einer Interpolation `{…}` ist jeder Kommentar ein Fehler ohne `fix`, denn `//` würde den Rest des Ausdrucks still verschlucken und jedes Löschen änderte das Programm oder verwürfe Text. `//` (auch `////…`) ist `L2.interp_comment` am ersten Schrägstrich, Meldung `` this comment is inside the `{…}` of a string, which takes only a value ``, Hinweis `remove the comment; write it on its own line outside the string`. `/* … */` bleibt `L2.block_comment` mit dem Hinweis `` the `{…}` of a string takes only a value; remove the comment ``; `///` bleibt wie oben. Der früheste von `//`, `/*` und `:` im Text der Interpolation gilt: steht ein Kommentaranfang vor dem Doppelpunkt, ist der Doppelpunkt Kommentartext (`{x // note: hi}` meldet nur den Kommentar); steht der Doppelpunkt zuerst, ist es die entfallene Formatangabe (`{x:5 // 2}` ist `S1.format_spec`, §1.4). Jeder Kommentar meldet genau einmal; ein `//` oder `/*` im Text eines früheren Kommentars zählt nicht. Danach entfällt die Interpolation, es folgt keine weitere Meldung aus ihrem Ausdruck, und der String läuft hinter der `}` normal weiter.

```dif error L2
/// Sums two numbers.
int add(int a, int b) {
	return a + b
}

void main() {
	print(add(1, 2))
}
```

```
main.dif:1:1: error[L2]: `///` does not exist: every comment starts with `//`
  hint: documentation is the // block directly above the declaration
```

### 1.3 Zeilenende und Fortsetzung

Eine Anweisung endet am Zeilenende (R3). Der Lexer erzeugt dafür ein Token `NL`, außer:

1. innerhalb von `( … )` und `[ … ]` — dort spielt das Zeilenende keine Rolle, bis wieder ein `{` geöffnet wird;
2. die Zeile endet mit einem binären Operator, mit `=` oder einem Zuweisungsoperator, oder mit `,`;
3. die nächste Zeile beginnt (nach Leerraum) mit `.`.

Leere Zeilen und Zeilen nur mit Kommentar erzeugen kein `NL`; mehrere `NL` hintereinander gelten wie eines. Zwei Anweisungen in einer Zeile sind `R3`. `;` ist `L3`, Hinweis `statements end at the end of the line`; am Ende der Zeile eines Felds oder einer Variante `a field or variant ends at the end of the line`.

### 1.4 Literale

```ebnf
INT      = dec [ unit ] | "0x" hexdigit { hexdigit | "_" } | "0o" octdigit { octdigit | "_" } | "0b" ( "0" | "1" ) { "0" | "1" | "_" } ;
octdigit = "0" … "7" ;
dec      = "0" | ( "1" … "9" ) { digit | "_" } ;
unit     = "ns" | "us" | "ms" | "s" | "min" | "h" | "d" ;
FLOAT    = digit { digit | "_" } "." digit { digit | "_" } [ exponent ] | dec exponent ;
exponent = ( "e" | "E" ) [ "+" | "-" ] digit { digit } ;
STRING   = '"' { char | escape | interp } '"' ;
RAW      = "`" { char2 } "`" | "`" NL { line NL } SPACES "`" ;
char2    = (* jedes Zeichen außer "`" und dem Zeilenende *) ;
char     = (* jedes Zeichen außer '"', "\", "{", "}" und dem Zeilenende *) ;
escape   = "\" ( "n" | "t" | "r" | "\" | '"' | "'" | "{" | "}" | "0" ) | "\u{" hexdigit { hexdigit } "}" ;
interp   = "{" expr "}" ;
RUNE     = "'" ( rchar | escape ) "'" ;
rchar    = (* jedes Zeichen außer "'", "\" und dem Zeilenende *) ;
```

- `_` in Zahlen dient nur der Lesbarkeit: `1_000_000`. Ein Ganzzahl-Literal größer als 2⁶⁴ − 1 ist `L4`; ob ein kleineres an seiner Stelle passt, prüft R8.
- **Zeitspanne.** Eine dezimale Ganzzahl direkt vor einer Einheit ist ein Ganzzahl-Literal vom Typ `int`, ihr Wert sind Nanosekunden: `1ns`, `1us` = 1 000, `1ms` = 1 000 000, `1s` = 1 000 000 000, `1min` = 60s, `1h` = 60min, `1d` = 24h. `1_500ms` und `-5s` gehen, ausgegeben wird die Zahl (`print(1us)` schreibt `1000`), `span / 1ms` zählt Millisekunden. Ein Import ist nicht nötig. Anders als eine Zahl ohne Einheit nimmt `5s` nie den Typ seiner Stelle an: `i32 x = 5ns` und `f64 x = 5s` sind `R8`, auch wo der Wert passte. Eine Methode braucht keine Klammern: `5s.min(x)`. Was nicht in ein `int` passt, ist `L4.span_too_big` mit der größten Zahl dieser Einheit: `` `106752d` is too long: an int holds at most 106_751d ``.
- Falsche Formen einer Zeitspanne sind `L8` mit der richtigen als Hinweis. Mit `fix`: ein anderer Name der Einheit (`5sec`, `5S`, `5days`, `5m` → `5min`, `5w` → `35d`; nicht `5M`, das auch eine Million sein kann: `L8.number_tail`), ein Abstand (`5_s`; `5 s`, wenn im Programm sonst nichts `s` heißt), ein Bruch mit ganzem Ergebnis (`1.5s` → `1_500ms`), eine Einheit hinter `0x`, `0o` oder `0b` (`0xffs` → `255s`; `0x1d` bleibt eine Hexzahl) und mehrere Einheiten (`2min 30s` und `2min30s` → `2min + 30s`; neben einem Operator ohne `fix`, denn dort bräuchte die Summe Klammern). Ohne `fix`: `1.5ns`, `1e3s`.
- Eine Ganzzahl mit führender Null (`010`) ist `L8`, Hinweis `write 10, or 0o10 for an octal number` (bei `089` nur `write 89`): in C wäre das 8. Eine Oktalzahl schreibt man mit `0o`, vor allem für Dateirechte (`0o644`, §4.6). `0` allein und `0.5` sind erlaubt.
- Jede andere Form außerhalb der Grammatik ist ebenfalls `L8` und bleibt ein Token: `0X10`, `0x_ff`, `0x`, `0o8`, `0b102`, `1e`, `1e1_0`, `12ab`.
- Ein String reicht nicht über das Zeilenende hinaus (`L5`). Eine unbekannte Escape-Sequenz ist `L6`. `\{` und `\}` schreiben eine wörtliche Klammer; ein einzelnes `}` ohne `\` ist `L6`.
- `{expr}` setzt den Wert von `expr` als Text ein; `expr` muss `text` sein (R28). Im Ausdruck einer Interpolation steht ein Wert wie überall sonst, auch mit Strings und Klammern (siehe „String in einer Interpolation“), aber kein Kommentar (`L2`, §1.2); im Text um sie herum und in Raw-Strings sind `//` und `/* */` Text.
- **String in einer Interpolation.** `"{xs.join(", ")}"`: Ein `"` im Ausdruck beginnt einen eigenen String, der an seinem eigenen `"` endet; danach geht der Ausdruck weiter. Geschweifte Klammern im Ausdruck zählen paarweise (`{Point{x: 1}}`), Strings und rune-Literale (`{'}'}`) ausgenommen; an der `}`, die zur ersten `{` gehört, geht der äußere String weiter. Innere Strings folgen denselben Regeln, auch mit eigener Interpolation: `"{xs.map(str x: "<{x}>").join("-")}"`. Eine eigene Grenze für die Tiefe gibt es nicht, es gilt die gemeinsame (`S1.too_deep`). Der ganze äußere String steht auf einer Zeile, darum hat ein Raw-String im Ausdruck keinen Platz: `S1.interp_forbidden` am Backtick.
  - **Nur ein String.** `{"…"}` ist nie nötig und `S1.interp_string` an der `{`, Meldung `` this `{…}` holds only the string `", x, "`, which needs no `{…}` ``, Hinweis `` write \{ if you mean the character `{` ``. Sonst gäbe `print("{", x, "}")` ohne ein Wort `, x, ` aus. Ebenso beginnt der Ausdruck nicht mit `{`: `{{x}}` ist `S1.interp_forbidden` an der ersten `{`, mit dem Hinweis auf `\{`.
  - **`\"` im Ausdruck** ist `S1.interp_escape` am ersten `\`, mit `fix`: `"{xs.join(\", \")}"` wird `"{xs.join(", ")}"`. Im inneren String bleibt `\"` ein Escape.
  - **Wo ein kaputter String endet.** Zwei Werte stehen nie ohne etwas dazwischen. Ein `"` direkt hinter einem Wert (`"{x"`) beendet deshalb den äußeren String, ebenso das erste `"` der Interpolation, wenn hinter dem inneren String gleich ein Wert folgt (`print("{", s, "is}")`) oder etwas, das keinen Wert fortsetzt. Steht danach auf der Zeile eine gerade Zahl von `"`, ist die `{` nicht geschlossen (`L6.brace_unclosed` an der `{`); steht die `}` direkt hinter dem `"`, sind die beiden vertauscht (`L6.quote_before_brace` am `"`, mit `fix`). Bei einer ungeraden Zahl fehlt ein `"` oder ist eines zu viel: `L5.string_in_value` an dem `"`, mit dem der innere String beginnt, oder an dem, das nichts beginnen kann. Fehlt nur das letzte `"`, bleibt es `L5.string_unclosed` am Anfang des äußeren Strings.
- **Raw-String.** `` `…` `` ist ein String ohne Escapes und ohne Interpolation, Typ `str`: `\`, `"`, `{` und `}` stehen so da, wie sie geschrieben sind. Ihn gibt es nur mehrzeilig, und er ist dann immer erlaubt, auch ohne eines dieser Zeichen im Inhalt. Mehrzeilig ist er, wenn unmittelbar nach dem öffnenden Backtick das Zeilenende folgt; der schließende Backtick steht allein auf seiner Zeile, davor nur Tabs oder Leerzeichen, die Einrückung. Auf den schließenden Backtick darf `.`, `)` oder `,` folgen (`` `….len() ``). Diese Einrückung wird von jeder Inhaltszeile abgezogen; eine Zeile, die nicht genau mit dieser Zeichenfolge beginnt, ist `L10` an dieser Zeile, Meldung `` this line does not begin with the indentation of the closing backtick (expected 2 tabs, found 8 spaces) ``. Es zählen die Zeichen, nicht die Breite: Tabs und Leerzeichen sind nicht austauschbar, auch wenn sie gleich weit einrücken (`found none`, wenn die Zeile gar nicht einrückt). Ausgenommen sind Zeilen, die nur aus Tabs und Leerzeichen bestehen: sie gelten als leer, auch wenn sie nicht mit der Einrückung beginnen, und ergeben im Wert eine leere Zeile. Der Wert endet mit dem Zeilenende der letzten Inhaltszeile, ein `\n` am Ende ist also enthalten. Zeilenende ist `\n` oder `\r\n`. Nur eine Zeile, die nach ihrer Einrückung mit einem Backtick beginnt, auf den nichts oder `.`, `)` oder `,` folgt, schließt den Raw-String; jeder andere Backtick ist Inhalt (`` `one line` `` in einer Inhaltszeile bleibt Text). In einer Interpolation `{…}` steht kein Raw-String (`S1`, wie jeder String).
- **Einzeiliger Raw-String.** Folgt auf den öffnenden Backtick nicht das Zeilenende und steht der schließende Backtick auf derselben Zeile, ist das `L10` am öffnenden Backtick, Meldung `` this raw string is on one line, but a raw string starts with a line break ``, Hinweis der gewöhnliche String mit den Escapes `\\`, `\"`, `\{` und `\}` (`` "\{\"n\": 3\}" `` für `` `{"n": 3}` ``), mit `fix` (der gewöhnliche String ersetzt das Literal; die Ersetzung ist für jeden Inhalt eindeutig). Fehlt der schließende Backtick auf der Zeile, ist es `L10`, Meldung `` raw string is not closed on this line ``, ohne `fix`.

```dif snippet
str body = `
	{"name": "x", "n": 3}
	`.trim()
str page = `
	<h1>Kino</h1>
	<p>{kein Platzhalter}</p>
	`
assert(body == "\{\"name\": \"x\", \"n\": 3\}")
assert(page == "<h1>Kino</h1>\n<p>\{kein Platzhalter\}</p>\n")
print(`
	C:\temp
	`.trim())
```

```dif
void main() {
	int pause = 1_500ms
	print(pause)
	print("{2min / 1ms} {-5s} {5s.min(pause)}")
}
```

```
1500000000
120000 -5000000000 1500000000
```

```dif error L8
void main() {
	print(1.5s)
}
```

```dif error L10
void main() {
	str a = `{"n": 3}`
	print(a)
}
```

```
main.dif:2:10: error[L10]: this raw string is on one line, but a raw string starts with a line break
  hint: "\{\"n\": 3\}"
```

```dif error L10
void main() {
	str a = `
		  one
        two
		`
	print(a)
}
```

```
main.dif:4:1: error[L10]: this line does not begin with the indentation of the closing backtick (expected 2 tabs, found 8 spaces)
  hint: begin every line with exactly the same tabs or spaces as the closing backtick, or move the backtick left
```

```dif error L10
void main() {
	str a = `{"n": 1}
	print(a)
}
```

```
main.dif:2:10: error[L10]: raw string is not closed on this line
  hint: add a backtick at the end of the string
```

- **Zahl-Literale.** `INT` und `FLOAT` stehen ohne Typ da; welchen Typ sie haben und ob sie passen, legt R8 fest; nur eine Zeitspanne (`5s`) ist immer ein `int`. Ein Literal mit Punkt oder Exponenten ist ein Float-Literal, eines ohne beides ein Ganzzahl-Literal. Eine Methode auf einem Zahl-Literal steht in Klammern, `(5).abs()`; `5.abs()` ist `L8`, Hinweis `write (5).abs()`; hinter einer Einheit sind sie nicht nötig: `5s.min(x)`.
- **rune-Literal.** `'a'` ist ein einzelner Unicode-Codepoint vom Typ `rune`; `'\n'`, `'\''`, `'\u{1F600}'` und `'é'` sind es ebenso. Die Escapes sind dieselben wie im String; `'"'` und `'{'` brauchen keinen. Ein Literal, das leer ist (`''`), mehr als einen Codepoint enthält (`'ab'`, auch ein Buchstabe mit angehängtem Akzent) oder vor dem Zeilenende nicht schließt, ist `L9` an dem öffnenden `'`. Meldung bei zu langem Inhalt: `` `'ab'` holds more than one character, but a rune is exactly one ``, Hinweis `write a string: "ab"` mit dem Inhalt des Literals: aus `'say "{w}"'` wird `"say \"{w}\""`. Ein `{…}`, das im String ein Ausdruck wäre, bleibt und setzt den Wert ein; jede andere Klammer und jedes `"` bekommt ein `\`. Bei `''`: `` `''` holds no character, but a rune is exactly one ``, Hinweis `write a character between the quotes: 'a'`; bei fehlendem Ende `` rune literal is not closed ``, Hinweis `add ' at the end`. `\u{…}` mit einem Wert über 10FFFF oder einem Surrogat (D800 … DFFF) ist `L6`, Meldung `` `…` is not a Unicode character ``, im String wie im rune-Literal.
- **Keine Formatangabe.** In einer Interpolation steht nur `{ausdruck}`; formatiert wird mit Methoden (§4.2, §4.3): `{x.fixed(2)}`, `{n.pad(3, '0')}`, `{s.pad_left(8)}`, `{s.pad_right(10)}`. Die entfallene Form `{x:…}` (ein `:` im Ausdruck einer Interpolation, außerhalb von Klammern, Strings und rune-Literalen: `{c == ':'}` und `{s == ":"}` sind Ausdrücke) ist `S1` am `:`, Meldung `` `{…}` has a format after the `:`, which does not exist ``. Geben Methoden genau denselben Text, sind sie Hinweis und Fix: `{x:.2f}` → `{x.fixed(2)}`, `{x:8.2f}` → `{x.fixed(2).pad_left(8)}`, `{x:<9.1f}` → `{x.fixed(1).pad_right(9)}`, `{n:02}` → `{n.pad(2, '0')}`, `{n:5}` und `{n:>5}` an einer Ganzzahl → `{n.pad(5, ' ')}`, `{s:>8}` → `{s.pad_left(8)}`, `{s:<10}` und `{s:10}` an einem `str` → `{s.pad_right(10)}`; ein Wert, der kein Name, Aufruf, Feld, Index oder Klammerausdruck ist, kommt in Klammern (`{2.5:.0f}` → `{(2.5).fixed(0)}`). Sonst ist der Hinweis `format with methods: x.fixed(2), n.pad(3, '0'), s.pad_left(8); put other values in a str variable first`, ohne Fix: `{x:g}` (entfällt ohne Nachfolger; `{x}` schreibt die kürzeste genaue Form), `{x:08.2f}`, `{n:<5}`, eine Breite an `f64` ohne `.Nf` oder an `bool`, `rune`, Enum oder Liste, eine unbekannte Angabe wie `{x:q}`. Hat der Wert selbst einen Fehler, wird nur dieser gemeldet.

```dif snippet
rune a = 'a'
print(a)
print(int('\n'))
print(int('\u{1F600}'))
print('\'')
```

Ausgabe: `a`, `10`, `128512`, `'`.

```dif error L9
void main() {
	rune r = 'ab'
	print(r)
}
```

```
main.dif:2:11: error[L9]: `'ab'` holds more than one character, but a rune is exactly one
  hint: write a string: "ab"
```

### 1.5 Wörter

**Schlüsselwörter** (24), nie als Namen nutzbar:

```
const struct enum if else while for in break continue return switch case default
try or mut use pub test extern void self defer
```

**Reserviert für nach v0:** `f32`. `f32` als Typ ist `S1`, Meldung `` `f32` is not available in v0 ``, Hinweis `use f64`.

**Reservierte Literale und Formen**, nie als Namen nutzbar: `true false` (Werte von `bool`), `none some ok err` (Formen von `?T` und `T|E`, R10).

**Kontextwörter** haben nur an einer Stelle eine Bedeutung und sind sonst gewöhnliche Namen: `as` in `use`-Zeilen. `unsafe`, `spawn`, `parallel` und `yield` sind gewöhnliche Namen (ADR 017).

**Vordefinierte Namen** sind keine Schlüsselwörter, dürfen aber nicht neu deklariert werden (R4): die Typen `int i8 i16 i32 u8 u16 u32 u64 f64 bool str rune map` und die eingebauten Funktionen `print range repeat assert assert_panic`. Die Namen `io` und `os` gelten, sobald ein `use std.io` bzw. `use std.os` sie einführt (R16).

### 1.6 Operatoren und Satzzeichen

```
+   -   *   /   %   &   |   ^   ~   <<  >>
==  !=  <   <=  >   >=  &&  ||  !   ??
=   +=  -=  *=  /=  %=  &=  |=  ^=  <<= >>=
(   )   [   ]   {   }   ,   .   :
```

`;` (`L3`), `++` und `--` (`L7`, Hinweis `use x += 1`) sowie `+%`, `-%` und `*%` (`L7`, Hinweis `a.wrap_add(b)`, `a.wrap_sub(b)`, `a.wrap_mul(b)`, R29) gibt es nicht. Der Lexer liefert die drei letzten als Token, der Parser meldet sie.

**Ein Zeichen, eine Lesart.** So liest man die Zeichen vor:

| Zeichen | Vorgelesen | Beispiel |
|---|---|---|
| `=` | wird | `int n = 3`: n wird 3 |
| `:` | ergibt; gilt | `case Free: 0`: bei Free ergibt es 0 |
| `.` | davon | `hall.rows`: von hall die rows |
| `?` `??` | vielleicht; sonst | `?int n`: vielleicht ein int; `n ?? 0`: n, sonst 0 |
| `\|` `\|\|` | oder | `str\|Err`: str oder Err; `a \|\| b`: a oder b |
| `&` `&&` | und | `a && b`: a und b |
| `!` `!=` | nicht | `!done`: nicht done; `a != b`: a ist nicht b |
| `==` | ist gleich | `a == b`: a ist gleich b |
| `{ }` | Inhalt | `Point{x: 1}`: ein Point mit dem Inhalt x gilt 1 |
| `[ ]` | Liste; Fach | `[]int`: Liste von int; `xs[0]`: Fach 0 von xs |
| `_` | egal | `_ = f()`: das Ergebnis ist egal |

Die Rechenzeichen und `<`, `>` liest man wie in der Mathematik; `|` und `&` zwischen Zahlen verknüpfen deren Bits.

---

## 2. Ausdrücke und Präzedenz

Von schwach nach stark bindend:

| Stufe | Operatoren | Assoziativität |
|---|---|---|
| 1 | `??` | rechts |
| 2 | `\|\|` | links |
| 3 | `&&` | links |
| 4 | `==` `!=` `<` `<=` `>` `>=` | keine; `<` `<=` und `>` `>=` als Kette |
| 5 | `\|` | links |
| 6 | `^` | links |
| 7 | `&` | links |
| 8 | `<<` `>>` | links |
| 9 | `+` `-` | links |
| 10 | `*` `/` `%` | links |
| 11 | Vorzeichen `-` `!` `~` `try` `some` `err` | rechts |
| 12 | Aufruf `f(…)`, Index `x[i]`, Feld/Methode `x.y` | links |

Drei Korrekturen gegenüber C, jeweils ein Fehler mit Hinweis statt stiller Bedeutung:

- **Bit-Operatoren binden stärker als Vergleiche** (Stufen 5–8 über 4): `x & 1 == 0` heißt `(x & 1) == 0`.
- **Vergleichsketten vergleichen jedes Paar:** `1 <= row <= rows` heißt `1 <= row && row <= rows`. Eine Kette geht in eine Richtung (`<` und `<=`, oder `>` und `>=`, gemischt erlaubt). Jeder Operand wird höchstens einmal ausgewertet, von links nach rechts; ist ein Vergleich falsch, werden die Operanden dahinter nicht mehr ausgewertet, wie bei `&&`. Jedes Paar folgt den Regeln eines einzelnen Vergleichs (R8, R28). Eine Kette, die ihre Richtung wechselt (`a < b > c`), ist `S2`, Meldung `` `a < b > c` changes the direction: a chain only rises or only falls ``; mit `==` oder `!=` lautet sie `` `a < b == c` chains `==` or `!=`, but these compare only two values ``; Hinweis jeweils `write a < b && b > c`.
- **`&&` und `||` nie gemischt ohne Klammern:** `a && b || c` ist `S3`, Hinweis `add parentheses: (a && b) || c`.

`or` gehört zu einem vorangehenden `try` (`try x or E.V(…)`, R12). Klammern um einen Ausdruck sind immer erlaubt; `dif fmt` entfernt sie um Bedingungen.

```dif
int next(mut []int calls, int n) {
	calls.push(n)
	return n
}

void main() {
	int row = 3
	print(1 <= row <= 8)
	[]int calls = []
	print(next(mut calls, 5) < next(mut calls, 4) < next(mut calls, 3))
	print(calls)
}
```

Ausgabe: `true`, `false`, `[5, 4]`.

```dif error S2
void main() {
	int n = 3
	if 1 < n > 2 { print(n) }
}
```

```
main.dif:3:11: error[S2]: `1 < n > 2` changes the direction: a chain only rises or only falls
  hint: write 1 < n && n > 2
```

```ebnf
expr     = binary ;
binary   = unary { binop unary } ;          (* geordnet nach der Tabelle *)
unary    = { "-" | "!" | "~" } ( try_expr | postfix ) ;
try_expr = "try" postfix [ try_or ] ;          (* R12 *)
suffix   = "(" [ args ] ")" | "[" expr "]" | "." IDENT ;
postfix  = primary { suffix } ;
args     = arg { "," arg } [ "," ] ;
arg      = [ "mut" ] expr | func_lit                 (* nach mut steht ein Ort (place, R3); R6; func_lit: R26 *)
         | IDENT ":" ( expr | func_lit ) ;           (* eine Option, R25 *)
primary  = INT | FLOAT | STRING | RUNE | "true" | "false" | IDENT | "self" | "(" expr ")"
         | struct_lit | variant_val | if_expr | switch_expr | "none" | err_val
         | list_lit | map_lit ;   (* R5, R7, R15, R12, R30 *)
```

Ausdrücke und Argumente werden **von links nach rechts** ausgewertet (R29).

---

## 3. Die Regeln

### R1 — Programm

**Regel.** Ein Programm besteht nur aus Deklarationen: `const`, `struct`, `enum`, Funktionen, `test`, `use`, `extern`. Es startet in `main`, die `void main()` oder `void|E main()` heißt (R12; `E` ist jeder Typ).

```ebnf
module   = { NL } [ decl { NL { NL } decl } { NL } ] ;
decl     = use_decl | const_decl | func_decl | struct_decl | enum_decl | method_decl | test_decl | extern_decl ;   (* use_decl: R16; extern_decl: R17 *)
```

- Eine Anweisung auf oberster Ebene ist `R1`, Hinweis `move it into a function, e.g. void main() { … }`.
- Ein ausführbares Programm hat in seiner Startdatei genau eine Funktion `main` ohne Parameter, `void main()` oder `void|E main()`; fehlt sie oder hat sie eine andere Form, ist das `R1`, geprüft nur bei `dif run`/`dif build` (nicht bei `dif check` und nicht bei `dif test`, das `main` nie startet). In einem geladenen Modul ist `main` eine gewöhnliche Funktion (R16).
- Die Reihenfolge der Deklarationen spielt keine Rolle, eine Funktion darf eine weiter unten deklarierte aufrufen; ausgenommen sind die `use`-Zeilen: sie stehen am Anfang der Datei vor allen anderen Deklarationen (R16: ein späteres `use` ist `R16`).

```dif
void main(): print("Hallo, Welt")
```

```dif error R1
print("Hallo")
```

```
main.dif:1:1: error[R1]: statement outside a function
  hint: move it into a function, e.g. void main() { … }
```

### R2 — Jede Deklaration nennt ihren Typ

**Regel.** Jede Deklaration nennt ihren Typ vorn: Variablen, Parameter, Felder und Schleifenvariablen. Die eine Stelle ohne Typ sind Bindungen in `case`-Mustern: sie nehmen den Typ des Werts der Variante bzw. von `T|E` und `?T` (R10).

```ebnf
type       = [ "?" ] base_type [ "|" base_type ] ;         (* ?T und T|E: R12 *)
base_type  = prim_type | list_type | map_type | named_type ;
prim_type  = "int" | "i8" | "i16" | "i32" | "u8" | "u16" | "u32" | "u64" | "f64" | "bool" | "str" | "rune" | "void" ;
named_type = IDENT [ "." IDENT ] ;                      (* struct oder enum; mit Modul: io.Err (R16) *)
list_type  = "[" "]" elem_type ;                        (* R5 *)
map_type   = "map" "[" elem_type "]" elem_type ;        (* R30 *)
elem_type  = [ "?" ] base_type | "(" type ")" ;         (* []?int: Liste von ?int; ?[]int: ?Liste; [](int|E): Liste von Ergebnissen *)
                                                        (* Klammern sind nur nötig, wenn der Elementtyp ein `|E` enthält; sonst sind sie überflüssig (§0) *)
func_decl  = type IDENT "(" [ params ] ")" func_body ;
func_body  = block | ":" expr | ":" simple | ":" switch_stmt | ":" gives ;   (* expr: der Rückgabewert; simple und switch_stmt bei void, R3; gives bei void|E, R26 *)
params     = param { "," param } [ "," ] ;
param      = [ "mut" ] type IDENT | type IDENT "=" expr ;   (* mut: R6; mit Vorgabe eine Option: R25 *)
var_decl   = type IDENT "=" expr ;
```

- `void` und `void|E` stehen nur als Rückgabetyp.
- Eine Variable wird bei der Deklaration immer initialisiert; `int n` ohne `=` ist `R2`, Hinweis `give it a value: int n = 0`. Der Wert im Hinweis folgt dem Typ: Ganzzahltypen und `f64` `0`, `str` `""`, `bool` `false`, `rune` `' '`, `[]T` `[]`, `map[K]V` `{}`, `?T` `none`; ein `struct` `Hall{}`, mit seinen Feldern ohne Vorgabe in ihrer Reihenfolge (`Seat{row: …}`); ein `enum` `Color.…`; `T|E`, Funktionstypen und unbekannte Typen `…`. Ein Typ eines anderen Moduls steht mit dem Modulnamen (`util.Hall{}`); lässt er sich so nicht schreiben (ohne `pub`), bleibt `…`. Eine `const` ohne Wert bekommt immer `…` (`const int N = …`).
- Schreibweisen aus anderen Sprachen: `var x = 1`, `let x = 1`, `auto x = 1` sind `R2`, Hinweis mit dem abgeleiteten Typ (`int x = 1`, per `dif fix`). Den Typ zeigen Zahlen, `bool`, `str`, ein Struct-Literal (`var p = Point{x: 1}`: `Point p = Point{x: 1}`) und eine Variante mit ihren Werten (`Shape.Square(2)`). Sonst steht `T` im Hinweis, auch bei einem generischen Typ, dessen Typargumente das Literal nicht nennt, und bei `Shape.Square` ohne Werte, das auch die Funktion sein kann (R26). Auf oberster Ebene, wo eine `const` kein Struct-Literal halten kann, ist der Hinweis `declare it in main: Point p = …`, ohne Fix. `def`, `fn`, `function`, `func` vor einer Funktion sind `R2`, Hinweis `the return type of `…` comes after the parameters, but belongs in front of the name: int add(int a, int b)`.
- **Structs und Listen in fremder Form.** `Point(x: 1)` mit einem benannten Wert ist `R8.struct_form` an der Stelle des Werts, Hinweis `write Point{x: 1}`; `Point p = {x: 1}`, also eine Map aus Namen, wo ein Struct stehen muss, ebenso. Sind alle Namen Felder, gibt es den Fix dazu, sonst nennt der Hinweis die Felder. Bei einem generischen Struct gilt dasselbe auch ohne Namen: `Cell(1)` ist `R8.struct_form` mit dem Hinweis `write Cell{v: …}`. `xs.append(4)` und `xs.add(4)` (`R4.no_method`) sowie `xs += [4]` (`R8.binary_types`) haben Hinweis und Fix `xs.push(4)`, wenn der Wert ein Element der Liste ist.
- `name: T` in einer Parameterliste und `-> T` nach ihr sind `R2`, Hinweis mit der ganzen Kopfzeile in Typ-vorn-Schreibweise (`int add(int a, int b) {`). `void main(void)` ist `S1`, Hinweis `void main() {`.
- Schleifenvariablen ohne Typ (`for i in range(10)`) sind `R2`, Hinweis `for int i in range(10)`.
- Eine Zuweisung an einen unbekannten Namen ist `R2`, Hinweis `declare it with a type: int x = …`. Danach gilt der Name bis zum Ende seines Blocks als Variable mit dem Typ aus dem Hinweis; seine Benutzung gibt also nur Meldungen, die auch mit der Deklaration kämen. Ist der Typ des Werts nicht bekannt, geben spätere Benutzungen keine Meldung, die nur daraus folgt. Eine spätere Deklaration des Namens ist keine zweite (R4).
- **Ein Typ hat genau einen Namen.** `typedef T Name` (C) und `type Name = T` (Go, Rust) gibt es nicht. Die Deklaration ist `R2.second_name`, mit `pub` davor `R2.second_name_pub`, Meldung `` `typedef` does not exist: a type has no second name `` bzw. `` `type Op = …` does not exist: a type has no second name ``, Hinweis `write int(int, int) instead of `Op` and remove this line`. Jede Benutzung ist `R2.second_name_use` am Namen, Meldung `` `Op` is only a second name for `int(int, int)` ``, Hinweis und Fix der Typ selbst, in Klammern, wo er sie braucht: aus `map[str]Op` wird `map[str](int(int, int))`, aus `map[Op]int` wird `map[(int(int, int))]int`. Solange ein Programm zweite Namen hat, zeigt der Compiler außer Fehlern der Syntax nur diese. `typedef` und `type` sind gewöhnliche Namen.
- `dif fix` setzt den Typ an jeder Benutzung ein und entfernt die Zeile der Deklaration; ein Kommentar hinter ihr bleibt. Eine Deklaration mit `pub` entfernt es nur im Lauf über einen Ordner und erst, wenn keine Datei darin den Namen noch benutzt oder einen Fehler der Syntax hat. Der Typ eines anderen Moduls wird geschrieben, wie die Datei ihn nennt (`geo.Point`).
- Nur den Hinweis gibt es, wo der Typ so nicht stehen kann: `?Oi` und `Oi|str` mit `Oi` gleich `?int` bzw. `int|str`, ein Name, der über andere zu sich selbst führt, einer mit Typparametern, ein doppelt vergebener oder einer, den in der Datei auch ein Typparameter trägt, und in einer anderen Datei ein Typ ohne `pub` oder aus einem Modul, das sie nicht einbindet. Vor `{`, `.` und `(` (`P{x: 1}`, `C.Red`, `Id(x)`) ersetzt der Fix nur durch einen einfachen Namen; eine Variante desselben Namens bleibt, wie sie ist. An einem Funktionsliteral `Op(int a) { … }` mit `Op` gleich `int(int)` steht der Hinweis `a function literal names no return type: write int a { … }` (R26). Bleibt so eine Benutzung in der Datei, bleibt auch die Deklaration.

```dif
int add(int a, int b): a + b

void main() {
	int x = add(2, 3)
	print(x)
}
```

```dif error R2
void main() {
	var x = 5
	print(x)
}
```

```
main.dif:2:2: error[R2]: `x` has no type: `var` does not say which one
  hint: the value is an int, so write int x = 5
```

```dif
int add(int a, int b): a + b

int mul(int a, int b): a * b

void main() {
	map[str](int(int, int)) ops = {"add": add, "mul": mul}
	int(int, int) f = ops["mul"] ?? add
	print(f(3, 4))
}
```

Ausgabe: `12`.

```dif error R2
typedef int(int, int) Op

void main() {
	print(1)
}
```

```
main.dif:1:1: error[R2]: `typedef` does not exist: a type has no second name
  hint: write int(int, int) instead of `Op` and remove this line
```

### R3 — Zeilen, Blöcke, Kopfzeilen

**Regel.** Anweisungen enden am Zeilenende. Mehrere stehen in `{}`, eine einzige darf hinter `:` in der Zeile ihres Kopfs stehen. Bedingungen stehen ohne Klammern. Die Kopfzeile von `if`, `while`, `for` und `switch` endet am ersten `{` oder `:`.

```ebnf
block       = "{" { NL } [ stmt { NL { NL } stmt } { NL } ] "}" ;
stmt        = var_decl | assign | if_stmt | while_stmt | for_stmt | switch_stmt
            | "break" | "continue" | return_stmt | call_stmt | discard
            | defer_stmt ;                 (* defer_stmt: R23 *)
simple      = assign | "break" | "continue" | return_stmt | call_stmt | discard ;
if_stmt     = "if" expr block { "else" "if" expr block } [ "else" block ] | short_if ;
short_if    = "if" expr ":" simple ;       (* ohne else *)
loop_body   = block | ":" ( simple | short_if ) ;   (* in while_stmt und for_stmt, R11 *)
assign      = place assign_op expr ;
assign_op   = "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | ">>=" ;
place       = ( IDENT | "self" ) { "." IDENT | "[" expr "]" } ;   (* self: R7 *)
return_stmt = "return" [ expr ] ;
call_stmt   = try_expr | postfix ;         (* postfix muss mit einem Aufruf enden; try_expr: R12 *)
discard     = "_" "=" expr ;
```

- **Einzeiliger Rumpf.** Hinter `if`, `for`, `while` und dem Kopf einer Funktion steht statt eines Blocks auch `:` und genau eine einfache Anweisung in derselben Zeile: ein Aufruf, eine Zuweisung, `return`, `break` oder `continue` (`if n < 0: return none`, `for int x in xs: print(x)`; hinter `case` kein `break`, R11). Hinter dem Kopf einer `void`-Funktion darf es auch ein `switch` sein, der dann den ganzen Rumpf füllt: `void show(Shape s): switch s {`. Fehlt sie (`if c:` am Zeilenende), ist es `R3` am `:`, Meldung `` nothing stands behind the `:` of `if` ``; eine andere Anweisung (ein `switch` außer hinter einem Funktionskopf, eine Schleife, eine Deklaration) ist `R3`, Meldung `` a declaration stands behind the `:` of `if`, which takes only a call, an assignment, return, break or continue ``; Hinweis jeweils `put the body in braces: if c { … }`.
- **Ein `if` hinter einer Schleife.** Hinter `for …:` und `while …:` darf ein einzeiliges `if` stehen, `for bool b in seats: if b: n += 1`, und nur eines. Hat es ein `{` statt des `:`, ist das `R3`, Meldung `` expected `:` and one statement for this `if` behind the `:` of `for`, found `{` ``, Hinweis `put the body of the loop in braces: for bool b in seats { if b { … } }`. Zwei Bedingungen verbindet `&&`.
- **Kein `else` hinter einem einzeiligen `if`**, auch nicht in der nächsten Zeile und nicht mit `else …:` hinter `}`: `R3`, Meldung `` this `else` follows an `if` with a one-line body, which takes no else `` (bzw. `` this `else` has a one-line body, but only a single `if` takes one ``), Hinweis `put both bodies in braces: if c { … } else { … }`. Als Wert hat `if` ein `else` (R15). Den Fix, der beide Rümpfe in Klammern setzt, gibt es bei einem einzelnen `if c: … else: …`, wenn hinter dem `else:` eine einfache Anweisung steht und kein Kommentar im Weg ist.
- **Funktion mit einem Wert.** `int square(int n): n * n` gibt den Wert hinter dem `:` zurück, `void greet(str name): print(name)` führt die eine Anweisung aus. Bei `void|E` darf beides stehen: ein Aufruf ohne Ergebnis (`try save()`), eine Zuweisung, ein verworfenes Ergebnis (`_ = count()`) oder ein Wert vom Typ `void|E` (`save()`, `err E.V`). `: return x` ist `R3`, Meldung `` `return` stands behind this `:`, but the `:` already means that the value is returned ``, mit Fix.
- **Zweiter Doppelpunkt.** `case 1:: print(1)` ist `R3` am zweiten `:`, Meldung `` a second `:` stands behind the `:` of `case` ``, Hinweis `remove it`, mit Fix; ebenso hinter dem `:` von `if`, `else`, `for`, `while`, einer Funktion und eines Funktionsliterals.
- **`:` und `{` stehen nie zusammen.** `if c: {` ist `R3`, Meldung `` a `:` stands in front of this block, but a block follows its header directly ``, mit Fix. Hinter einem `:` ist `{` immer eine Map (R30): `map[str]int none_yet(): {}`.
- Ohne `:` steht ein Rumpf in `{ }`, auch bei einer einzigen Anweisung: `if x > 0 print(x)` ist `R3`, Hinweis `put the body in braces: if x > 0 { … }`.
- Ein Block aus einer einzigen Anweisung darf in einer Zeile stehen, `if x < 0 { return -1 }`, oder hinter `:`, `if x < 0: return -1`; `dif fmt` setzt die zweite Form nach der Regel in §0 (Länge höchstens 100 Zeichen). Beides wird angenommen.
- Das `{` eines Blocks steht in derselben Zeile wie seine Kopfzeile; `}` und `else` stehen in einer Zeile (`} else {`).
- Zwei Anweisungen in einer Zeile sind `R3`, Hinweis `put each statement on its own line`. Folgt einer Anweisung ein Token, das keine Anweisung beginnen kann (`)`, `=`), ist das `S1`.
- Die Kopfzeile endet am ersten `{` oder `:` auf Klammerebene 0. Darum ist `if hall.is_full() { … }` immer eine Bedingung mit Rumpf, nie ein Aufruf. Ein Struct-Literal oder ein `if`-Ausdruck in einer Kopfzeile steht deshalb in Klammern: `if p == (Point{x: 0, y: 0}) {`. Ein Struct-Literal ohne Klammern dort ist `S1` am Typnamen, Meldung `` `…{…}` needs parentheses here: its `{` would start the block ``, Hinweis mit der geklammerten Kopfzeile. Ein Map-Literal (R30) steht dort ebenso in Klammern; ungeklammert ist es `S1` an seinem `{`, Hinweis `a map here needs parentheses: ({…})`. Ein Listen-Literal braucht keine Klammern: `for int x in [1, 2, 3] {`. Ein Funktionsliteral steht in den Klammern seines Aufrufs und beendet die Kopfzeile nicht.
- Klammern um die Bedingung sind erlaubt (`if (x > 0) {` ist ein Klammerausdruck); `dif fmt` entfernt nur Klammern, die nichts bewirken, nicht die, ohne die ein `{` in der Kopfzeile den Kopf beenden würde (um ein Struct- oder Map-Literal); die Ausnahmen stehen in §0.3b.
- `elif` (Python) und `elsif` (Ruby, Perl) sind `R3`, Hinweis `use else if`, auch direkt nach `}` und in einem `if` als Wert; der Zweig wird danach wie `else if` gelesen.
- `=` in einer Bedingung (`if x = 1 {`) ist `S1`, Hinweis `if x == 1 {`.
- Eine Anweisung, die weder Aufruf noch Zuweisung noch Deklaration ist (z. B. `x + 1` allein), ist `S4`.
- **Keine Prototypen.** Eine Kopfzeile ohne Rumpf (`int twice(int n);`, auch ohne `;` und ohne Parameternamen), zu deren Name (bei Methoden: Empfänger und Name) es in der Datei eine Funktion mit Rumpf gibt, ist `R3` am Namen, ID `R3.prototype`, Meldung `` `…` is declared twice, and here it has no body ``, Hinweis `remove this line: functions may be used before they are declared`. Der Fix löscht die Zeile nur, wenn Rückgabetyp, Typparameter, Typen, `mut` und Vorgaben der Parameter gleich sind, kein Kommentar darauf steht und sonst nichts in der Zeile. Ohne zweite Deklaration bleibt es `R3.body_expected_brace`.

```dif snippet
int n = 3
if n > 0 { n -= 1 } else if n == 0 { print("null") } else { print("negativ") }
print(n)
```

```dif
int square(int n): n * n

?int first_even([]int xs) {
	for int x in xs: if x % 2 == 0: return x
	return none
}

void show(?int n): print("found {n}")

void main() {
	show(first_even([3, square(4), 5]))
	int n = 1
	while n < 100: n *= 3
	if n > 100: print(n)
}
```

Ausgabe: `found some(16)`, `243`.

```dif error R3
void main() {
	int n = 3
	if n > 0: print("positiv") else: print("null")
}
```

```
main.dif:3:29: error[R3]: this `else` follows an `if` with a one-line body, which takes no else
  hint: put both bodies in braces: if n > 0 { … } else { … }
```

```dif error R3
void main() {
	int n = 3
	if n > 0
	{
		n -= 1
	}
}
```

```
main.dif:3:10: error[R3]: the `{` of `if` is on the next line, but belongs at the end of this one
  hint: if n > 0 {
```

### R4 — Variablen, `const`, Gültigkeit

**Regel.** Variablen sind veränderlich, `const` nicht. `const` steht nur außerhalb von Funktionen, Variablen nur darin. Ein Name gilt bis zum Ende seines Blocks und wird darin nicht neu deklariert.

```ebnf
const_decl = "const" type IDENT "=" expr ;   (* nur auf oberster Ebene *)
var_decl   = type IDENT "=" expr ;           (* nur in Blöcken, siehe R2 *)
```

- Auf oberster Ebene ist nur `const` erlaubt; `int x = 1` dort ist `R4`, Hinweis `if it never changes: const int x = 1; else declare it in main and pass it with mut`. `int x` ohne Wert ist dort dieselbe Meldung (nicht `R2`). Im Hinweis steht `…` statt des Werts, wenn er fehlt, über mehrere Zeilen geht oder nicht beim Kompilieren feststehen kann (Struct-Literal, Aufruf, Text mit `{…}`).
- **`const` in einer Funktion** oder einem `test` ist `R4`, ID `R4.local_const`, Meldung `` `K` is a const inside a function, but `const` stands only outside of functions ``, Hinweis `make it a variable: int K = 3`; `dif fix` streicht das Wort. Keinen Fix gibt es, wo der Compiler mit dem Wert über den Typ hinaus gerechnet hat (R8, `big + 1 - 1` mit dem größten `int`): eine Variable liefe dort über. Der Hinweis ist dann `put it outside of the function, as a calculation with it is too large for a variable: const int big = …`. Diese Meldung bekommt nur ein Programm ohne andere Fehler.
- Eine Zuweisung an eine `const` ist `R4`.
- Ein Name gilt von seiner Deklaration bis zum Ende des Blocks, in dem er steht, einschließlich innerer Blöcke. Ihn darin noch einmal zu deklarieren — auch in einem inneren Block, auch als Parameter- oder Schleifenvariable — ist `R4` (kein Verdecken). Nach dieser Meldung steht der Name bis zum Ende seines Blocks für die neue Variable mit ihrem Typ, seine Benutzung gibt also keine weitere; ein Aufruf meint weiter die Funktion, wenn die Variable keine enthält.
- Funktionen, Konstanten, `struct`- und `enum`-Typen und vordefinierte Namen (§1.5) leben im Modul; eine lokale Variable oder ein Parameter mit demselben Namen ist `R4`. Felder und Methoden leben in ihrem Typ, Varianten in ihrem `enum`; ein Name kommt dort jeweils nur einmal vor (`R4`).
- Die Benutzung eines Namens, der an dieser Stelle nicht gilt oder nirgends deklariert ist, ist `R4`, mit dem ähnlichsten gültigen Namen als Hinweis (`did you mean total?`). Eine Zuweisung an einen unbekannten Namen ist dagegen `R2` (fehlende Deklaration).
- Eine globale `const` braucht einen Wert, der beim Kompilieren feststeht: Literale, andere `const` und Operatoren darauf.

```dif
const int LIMIT = 100

void main() {
	int total = 0
	for int i in range(10): total += i
	print(total)
}
```

```dif error R4
void main() {
	int n = 1
	if n > 0 {
		int n = 2
		print(n)
	}
}
```

```
main.dif:4:7: error[R4]: `n` is already declared at main.dif:2:6
  hint: names are not redeclared inside their block; choose another name
```

```dif error R4
void main() {
	const int SEATS = 8
	print(SEATS)
}
```

```
main.dif:2:12: error[R4]: `SEATS` is a const inside a function, but `const` stands only outside of functions
  hint: make it a variable: int SEATS = 8
```

### R5 — Werte und Griffe

**Regel.** Zuweisung und Rückgabe kopieren den Wert; die Kopie ist unabhängig, intern aber billig. Ein **Griff** ist ein Wert, dessen Kopie dasselbe Objekt bezeichnet (Datei, C-Objekt und die Handle-Typen der Standardbibliothek wie `db.Conn`, `html.Page`, `xml.Writer`, `ui.Builder`): kopiert wird der Griff, nicht das Ding. Seine Methoden dürfen hinter den Griff schreiben, ohne den Wert zu ändern: kein `mut self`, kein `mut` am Aufruf, kein `R6`. Griffe entstehen nur in der Standardbibliothek und aus C (opake Typen); eigene Typen sind in v0 nie Griffe. Parameter ohne `mut` sind lokale Kopien, wie in C.

```ebnf
struct_decl = "struct" IDENT "{" NL { NL } { field NL { NL } } "}" ;
field       = type IDENT [ "=" expr ] ;
enum_decl   = "enum" IDENT "{" { NL } variant { ( "," | NL ) { NL } variant } [ "," ] { NL } "}" ;
variant     = IDENT [ "(" type IDENT { "," type IDENT } ")" ] ;
struct_lit  = IDENT "{" { NL } [ init { "," { NL } init } [ "," ] { NL } ] "}" ;
init        = IDENT [ ":" expr ] ;      (* ohne Wert: die Variable dieses Namens *)
variant_val = postfix ;      (* E.V oder E.V(args): Typname eines enum vor dem Punkt *)
```

`A.b` ist eine Variante, wenn `A` ein `enum`-Typ ist; sonst ist `.b` ein Feld oder eine Methode des Werts vor dem Punkt.

Teil 2a legt fest (Griffe, Listen, Maps und das Speichermodell: „R5, Teil 2c“ unten):

- `int`, `bool`, `str`, `struct` und `enum` sind Werte. `Point b = a` kopiert; danach ändert `b.x = 9` nur `b`. Ein Parameter ohne `mut` ist eine lokale Kopie und darf im Rumpf geändert werden, wenn die Änderung dort auch gelesen wird (R6).
- Ein `struct` hat benannte Felder, eines pro Zeile; `struct P { int x }` in einer Zeile ist `R3`, Hinweis `put each field on its own line`.
- Ein Feld darf einen Vorgabewert haben. Er wird bei jedem Literal neu ausgewertet, das das Feld weglässt. Erlaubt ist ein Ausdruck ohne Variablen und ohne `self`: Literale, `const`, Struct-Literale, Varianten, Operatoren und Aufrufe von Funktionen ohne Wirkung (R13); sonst `R5`, Meldung `` this field default calls `…`, which has an effect ``.
- Ein Literal `Point{x: 1, y: 2}` nennt jedes Feld mit Namen, in beliebiger Reihenfolge (kanonisch ist die Deklarationsreihenfolge, wo kein Wert eine Wirkung hat, §0.3b), ausgewertet von links nach rechts; danach die Vorgabewerte in Deklarationsreihenfolge. Ein Feld ohne Vorgabe, das fehlt, ist `R5`, Meldung `` `Point` needs a value for `y` ``, Hinweis mit dem ergänzten Literal; eingesetzt wird `0`, `false` oder `""`, bei anderen Typen `…`. Fehlen mehrere, nennt die Meldung sie in Deklarationsreihenfolge (`` `y`, `z` ``). Ein unbekanntes oder doppelt genanntes Feld ist `R4`.
- Ein Feld ohne Wert nimmt die Variable, den Parameter oder die `const` seines Namens: `Item{name, amount: 3}` heißt `Item{name: name, amount: 3}`. Gibt es keine, ist es `R4` am Feld, Meldung `` the field `name` has no value, and there is no variable `name` ``, Hinweis `write name: …`.
- Ein Literal darf über mehrere Zeilen gehen: Zeilenumbrüche sind nach `{`, nach `,` und vor `}` erlaubt, ein abschließendes Komma ebenso.
- Felder liest und ändert man mit `p.x` und `p.x = 1`.
- Ein `enum` zählt seine Varianten auf, getrennt durch `,` oder Zeilenumbruch. Eine Variante kann benannte Werte tragen (`NoSuchSeat(int row, int seat)`). Man schreibt Varianten mit ihrem Typ, `Seat.Free`, `BookErr.NoSuchSeat(3, 5)`, oder ohne ihn, wo die Stelle ihn nennt (unten); die Werte stehen in Reihenfolge. An die Werte kommt man nur über `switch` (R10).
- **Variante ohne Typ.** Wo die Stelle (R8) ein `enum` nennt, auch hinter `?` und `|`, genügt der Name einer Variante, die mit einem Großbuchstaben beginnt: `Seat s = Free`, `book(Taken)`, `return err NoSeat(3)`, `try x or BadLine(text)`, `if s == Taken`, `[]Seat xs = [Free, Taken]`. Eine Stelle sind Deklaration, Zuweisung, Argument, `return`, Feld, Element, der Fehler von `err` und hinter `or`, die Werte einer Variante und die Zweige eines `if` oder Fälle eines `switch` an einer solchen Stelle; bei `for Seat s in [Free, Taken]` nennt die Schleifenvariable den Typ, bei `==` und `!=` die linke Seite den der rechten. Die linke Seite bekommt nie einen: `Taken == s` ist `R4`, ebenso `print(Taken)`, Meldung `` unknown name `Taken` ``, Hinweis `write Seat.Taken: nothing at this place tells the enum` (bei kleinem Anfangsbuchstaben `write Seat.free: only a variant with an upper case letter goes without its enum`). Kennt das `enum` den Namen nicht, ist es `R4`, Meldung `` `Seat` has no variant `Tooken` ``.
- **Zweite Bedeutung.** Heißt an einer solchen Stelle auch eine Variable, eine `const`, eine Funktion oder ein Typ so, ist der kurze Name `R4`, ID `R4.variant_or_other`, Meldung `` `Taken` is the variant `Seat.Taken` and also the const `Taken` ``, Hinweis `write Seat.Taken for the variant, or give the const another name`. Eine Variante mit kleinem Anfangsbuchstaben braucht immer ihren Typ.
- **Selbstenthaltung.** Ein `enum` darf sich in der Nutzlast einer Variante enthalten: direkt (`enum Expr { Num(int n), Add(Expr a, Expr b) }`), wechselseitig mit einem anderen `enum` und über ein `struct`-Feld, das in der Nutzlast steht. Regel: jeder Kreis, der über mindestens eine Variante läuft, ist erlaubt. Der Compiler legt eine Nutzlast, die zum `enum` zurückführt, unsichtbar in einen gezählten Block; für das Programm ändert sich nichts: ein Wert hat keine Zyklen, Kopieren ist ein Zählerschritt (ein Block ist nach dem Teilen unveränderlich, ein `switch` bindet Kopien), `==` und die Textform (R28) laufen durch die Blöcke, die Freigabe ist iterativ (Freigabe, `==`, Textform und Hash laufen ohne Rekursion über den Stapel: auch ein Wert mit einer Million Ebenen sprengt ihn nicht; der Hash zählt nur die obersten 64 Ebenen, gleiche Werte haben weiter gleichen Hash). Ein Kreis, der nur über `struct`-Felder (und `?T` / `T|E` darin) läuft, hat keine feste Größe: `R5` am Namen des ersten Typs im Kreis (`struct Node { Node next }`, `struct A { B b }` mit `struct B { A a }`), Meldung `` `Node` contains itself ``, Hinweis `a value has a fixed size; keep linked values in a list`. Über eine Liste oder Map (Teil 2c) enthält sich ein Typ ohnehin nicht selbst.
- Namen von `struct` und `enum` leben im Modul wie Funktionen (R4). Feld- und Methodennamen eines Typs sind verschieden voneinander (R4).

```dif
struct Point {
	int x
	int y = 0
}

enum Seat { Free, Taken }

void main() {
	Point a = Point{x: 1}
	Point b = a
	b.x = 10
	Seat s = Taken
	print("{a} {b} {a == b} {s}")
}
```

Ausgabe: `Point{x: 1, y: 0} Point{x: 10, y: 0} false Seat.Taken`.

```dif
struct Item {
	str name
	int amount
}

Item read(str name): Item{name, amount: name.len()}

void main(): print(read("fig"))
```

Ausgabe: `Item{name: "fig", amount: 3}`.

Ein Ausdrucksbaum ist ein `enum`, der sich enthält:

```dif
enum Expr {
	Num(int n)
	Add(Expr a, Expr b)
}

int eval(Expr e): switch e {
case Num(n): n
case Add(a, b): eval(a) + eval(b)
}

void main() {
	Expr e = Add(Num(1), Add(Num(2), Num(3)))
	print("{e} = {eval(e)}")
}
```

Ausgabe: `Expr.Add(Expr.Num(1), Expr.Add(Expr.Num(2), Expr.Num(3))) = 6`.

```dif error R5
struct Point {
	int x
	int y
}

void main() {
	Point p = Point{x: 1}
	print(p)
}
```

```
main.dif:7:12: error[R5]: `Point` needs a value for `y`
  hint: Point{x: 1, y: 0}
```

### R5, Teil 2c — Speicher und Listen

**Regel.** R5 gilt für alle Typen. Teil 2c legt fest, wie sich `str`, `[]T` und `map[K]V` als Werte verhalten und wie Listen aussehen (Maps: R30).

```ebnf
list_lit = "[" [ expr { "," expr } [ "," ] ] "]" ;
```

**Grammatik:** `list_type`, `elem_type` (R2), `list_lit` hier, Index `x[i]` (§2, `place` in R3).

- **Werte.** `str`, `[]T` und `map[K]V` sind Werte wie `int`: eine Zuweisung, ein Argument ohne `mut`, ein Rückgabewert und ein Feld in einem Struct-Literal sind unabhängige Kopien, auch tief (Liste von Listen, Struct mit einer Liste im Feld). Ein Schreiben in die Kopie ändert nie das Original und umgekehrt: nach `ys = xs; xs[0] = 1` hat `ys` den alten Wert, nach `Hall b = a; b.seats.push(x)` hat `a.seats` den alten Inhalt. Ein Text ist unveränderlich; `s += "x"` und `s = s + "x"` bauen einen neuen Wert.
- **Intern geteilt.** `str`, Listen und Maps sind referenzgezählt mit Copy-on-Write: eine Kopie teilt den Speicher mit dem Original, bis eine der beiden geschrieben wird. Ein Schreiben an einem Wert, den nichts teilt, geschieht an Ort und Stelle, `push` ist amortisiert O(1); an einem geteilten Wert kopiert die erste Änderung vorher den Speicher, O(n). Zuweisung, Argument und Rückgabe kosten O(1), außer bei Structs, die inline liegen und kopiert werden. Kein Programm kann sehen, ob ein Wert geteilt ist; der Speicher wird frei, sobald der letzte Wert verschwindet, und weil es im sicheren Code keine Referenzen gibt, gibt es keine Zyklen. Ist der Speicher erschöpft, bricht das Programm ab (R14).
- **Griffe** (Definition oben, Regel) sind Werte, die auf etwas außerhalb zeigen. Das Copy-on-Write gilt für sie nicht, und `==` vergleicht ihre Identität (R28). Eine Liste von Griffen kopiert die Griffe. Die Standardbibliothek von Teil 2c (§4) hat keinen Griff; sie kommen mit ihren Modulen.
- **Listen `[]T`** wachsen und schrumpfen. Das Literal `[1, 2, 3]` hat den Elementtyp seiner Stelle (R8): `[]u8 b = [1, 2]` ist eine Liste von `u8`; ohne Stelle bekommen alle Elemente denselben Typ, und der hängt nicht von der Reihenfolge ab: der Typ des ersten Elements, das kein Literal ist; bestehen alle aus Literalen, ist er `f64`, wenn eines davon ein Float-Literal ist, sonst `int` (`[x, 1]` und `[1, x]` mit `x` vom Typ `u8` sind beide `[]u8`; `print([1, 2])` ist `[]int`; `[1, 2.5]` und `[2.5, 1]` sind beide `[]f64`, denn ein Ganzzahl-Literal passt an die Stelle eines `f64` (R8, Teil 2c)). Danach wird jedes Element nach R8 an diesen Typ gebunden; eines, das nicht passt, ist `R8` am Element (`[x, 2.5]` mit `x` vom Typ `int`: Meldung `` expected int, found f64 ``, Hinweis `int(2.5)`; ein `str` darin: `` expected int, found str ``). Bei Schlüsseln und Werten einer Map gilt dieselbe Regel (R30). Die leere Liste `[]` hat keinen Typ von sich aus: ohne Stelle (`print([])`, `_ = []`) ist sie `R8`, Meldung `` `[]` has no type here: nothing says what the list holds ``, Hinweis `give it a variable with a type first, for example []int xs = []`. Mit Stelle (`[]int xs = []`, Argument, Feldvorgabe, `return []`) gilt der Typ der Stelle, nach derselben Regel wie für generische Werte (R27, „Typ aus der Stelle“). `==` vergleicht Länge und Elemente (R28).
- **Länge hinter dem Namen.** `int a[10]` als Variable, `const` oder Feld ist `R5` am `[`, ID `R5.list_form`, Meldung `` `…` is not how a list is written: `[]` goes in front of the element type ``, Hinweis `[]int a = repeat(0, 10)`; mehrere Längen geben `repeat(repeat(0, 4), 3)` für `int g[3][4]`, eine Länge als Ausdruck steht wörtlich darin. Ohne Länge, oder wenn der Elementtyp keinen Wert ohne `…` hat (auch ein Feld, dessen Wert das eigene `struct` wieder bauen würde), ist der Hinweis `[]int a = []`. Mit Wert nennt er diesen (`[]int b = [1, 2, 3]`); C's `{1, 2, 3}` steht darin als `[1, 2, 3]`, was sich nicht so schreiben lässt als `…`. Fix (nur Typ und Name) nur mit Wert und ohne Verlust: eine einzige Zahl gleich der Elementzahl eines Listen-Literals, oder nur leere `[]` mit einem Listen-Literal, Namen, Feld oder Aufruf; nie bei `{…}`. Bei `const` und auf oberster Ebene steht `const` vor dem Hinweis und statt `repeat` ein `…`. `char s[10]` bekommt `str s = ""`.
- **Keine Arrays.** Einen Typ fester Länge `[N]T` gibt es nicht; die Länge einer Liste ist ein Laufzeitwert (`push` ist immer erlaubt). Die alte Form ist `R5` am `[`, ID `R5.array_type`, Meldung `` `…` is an array of fixed size, which does not exist ``, Hinweis `use a list: []int` (der Typ ohne Länge). Die Meldung kommt an jeder Typstelle (Variable, Parameter, Feld, Rückgabe, Elementtyp). Fix: `[N]` wird `[]`, aber nur, wo dabei nachweislich nichts verloren geht: N ist eine Zahl, die äußerste und einzige Länge des Typs, und der Wert derselben Variablen- oder `const`-Deklaration ist ein Listen-Literal mit genau N Elementen (`[3]int a = [1, 2, 3]`, `[0]int a = []`, `?[2]int a = [1, 2]`). Kein Fix bei anderer Zahl, ohne Wert, bei `repeat(…)`, bei einer `const` als Länge, bei inneren oder mehreren Längen (`[2][3]int`, `[][3]int`), bei Feld, Parameter, Rückgabetyp, Funktionstyp und bei einem Typ in Klammern (`?([2]int)`). Ein `const`-Name in Klammern vor `(` ist eine Länge (`[N](int|Err)`), kein Listentyp. Der Parser liest `[N]T` weiter, damit genau diese eine Meldung kommt, und behandelt den Typ danach als `[]T`. Eine Liste fester Länge im Speicher abzulegen ist eine Optimierung des Compilers, kein Teil der Sprache. Steht zwischen den Klammern ein Name, der weder Typ noch `const` der Datei ist (`[string]int`), fehlt der Fix, denn er ließe den Namen fallen, und der Hinweis nennt beide Lesarten (`use a list: []int, or a map: map[string]int`). Auch ein Kommentar zwischen den Klammern verhindert den Fix.
- **Listen und Maps anderer Sprachen.** `[T]`, `T[]` und `[[T]]` sind `R5` am ersten `[`, ID `R5.list_form`, Meldung `` `…` is not how a list is written: `[]` goes in front of the element type ``, Hinweis der ganze Typ in difficulty (`[]str`, `[][]bool`, `?[]int`), Fix: der ganze Typ, eine Meldung je Typ. Ebenso Parameter `int xs[]` und `int xs[10]` wie in C (Hinweis `[]int xs`). `int[3] a` hat den Fix nur, wenn der Wert ein Listen-Literal mit genau drei Elementen ist; steht eine Liste davor (`[]int[2]`), gibt es keinen, die Zahl kann die innere Länge meinen. Ein Fix verklebt nie zwei Wörter (`int[]xs` wird `[]int xs`). Kein Fix, wenn er eine Länge, ein zweites `?` oder `|E` oder einen Kommentar verlöre, und bei mehreren Lesarten: ein `[]` hinter einem Typ mit `?` oder `map[K]` davor kann innen oder außen gelten (`?int[]`, `?[]int[]`, `map[str]int[]`; der Hinweis nennt die innerste und die äußerste). `[K]V` mit einem Typ `K` (`[str]int`) ist `R5` am `[`, ID `R5.map_form`, Meldung `` `…` is not how a map is written: a map type starts with `map` ``, Hinweis `map[str]int`, keinen Fix.
- **Index.** `x[i]` liest ein Element einer Liste; `i` ist ein `int`, sonst `R8`, Meldung `` expected int, found u8 ``, Hinweis `int(i)`. Das Ergebnis ist eine Kopie. `x[i] = v`, `x[i] += v` und `x[i].f = v` schreiben in das Element (Ort, R6); das Element muss existieren, `xs[xs.len()] = v` hängt nicht an (`push`). Der Index ist immer geprüft: außerhalb von `0 … len-1` bricht das Programm ab (R14) an der `[`. Auch ein konstanter Index wird erst zur Laufzeit geprüft (`index 3 out of bounds for length 3`). `s[i]` eines `str` liest das Zeichen (`rune`), das am Byte `i` beginnt, in konstanter Zeit; `i` zählt wie `len()`, `find` und `slice`: `"häß"[1]` ist `'ä'`, `"häß"[3]` ist `'ß'`. Außerhalb von `0 … len()-1` bricht das Programm ab wie bei einer Liste, mitten in einem Zeichen mit `index 2 is not on a character boundary` (R14), beides an der `[`. `for int i in range(0, s.len())` mit `s[i]` läuft deshalb nur bei reinem ASCII und bricht beim ersten anderen Zeichen ab; über alle Zeichen geht `for rune c in s.runes()`, das i-te Zeichen ist `s.runes()[i]`. Das Zeichen ist kein `str`: wo ein `str` stehen muss, ist es `R8` mit Hinweis `str(s[0])`, beim Vergleich `s[0] == "a"` mit Hinweis `str(s[0]) == "a"`. Ein `str` ist unveränderlich: `s[i]` ist kein Ort. Als Ziel einer Zuweisung (`s[0] = 'x'`, `s[0] += 'x'`) und als `mut`-Argument ist es `R8`, Meldung `` `…` is a str, and a str cannot be changed in place ``, Hinweis `change []rune cs = s.runes() and build a new str from cs`; `cs` ist ein Name, den die Quelle noch nicht verwendet (`cs`, sonst `cs2`, …). Die Methoden `rune`, `char_at`, `at`, `charAt`, `char` und `get` hat `str` nicht (`R4`): mit einem Argument ist der Hinweis `s[i], the character that starts at byte i`, `rune()` ohne Argument hat den Hinweis `s[0]`. Bei einer Liste ist der Hinweis für `xs.at(i)` und `xs.get(i)` `xs[i]`.
- **Schleife über einen Schnappschuss.** `for T x in xs` läuft über den Wert, den `xs` beim Eintritt hatte (R11); Änderungen an `xs` im Rumpf sind sicher, wirken aber nicht auf diese Schleife. Das kostet nichts, bis der Rumpf `xs` schreibt: dann kopiert dieses erste Schreiben einmal.
- **Letzte Benutzung.** Liest eine Variable zum letzten Mal (kein Weg liest ihre Wurzel danach, bevor sie neu zugewiesen wird oder die Funktion endet: dieselbe Lebendigkeit wie bei den verlorenen Änderungen, R6), gibt der Compiler den Wert weiter, statt ihn zu kopieren: `xs = bump(xs, k)`, `ys = xs` als letzte Benutzung von `xs`, `return` und Übergaben ohne `mut` kosten dann keinen Zählerschritt und keine Kopie beim ersten Schreiben. Für das Programm ändert sich nichts. Ausgenommen sind `mut`-Parameter, `mut self` und Ausdrücke, in denen derselbe Name zweimal vorkommt oder die ein Funktionsliteral oder ein `if` als Wert enthalten. Ein Parameter ohne `mut`, den der Rumpf ändert, kopiert weiter, wenn der Aufrufer die Variable danach braucht; `dif check --hints` nennt ihn (`H1.param_copy`, §0.1).
- **Inhalt im `case`.** Dieselbe Regel gilt für die Namen, die ein `case` bindet (auch `ok`, `err`, `some`), je Fall: liest ab hier kein Weg die Variable im Kopf von `switch` noch einmal (im Fall, danach, in der nächsten Runde, in einem `defer`), bekommt der Name den Inhalt selbst statt einer Kopie. Ebenso, wenn im Kopf ein Wert ohne Variable steht (`switch f()`). Nach `case List(xs):` kostet `xs.push(x)` dann keine Kopie der Liste. Kopiert wird beim ersten Schreiben weiter, wenn ein anderer Wert den Inhalt noch hält, wenn im Kopf ein Feld, ein Element, `self` oder ein `mut`-Parameter steht, und in einem Funktionsliteral. Ein Element einer Liste oder Map hält seinen Inhalt selbst; wer es herausnimmt, um es zu ändern, legt vorher einen leeren Wert hin: `Value old = m[k] ?? Nothing`, `m[k] = Nothing`, `switch old { … }`. Ein `switch` als Wert folgt der Regel, wenn er der ganze Ausdruck ist (`v = switch v { … }`, `return switch v { … }`).
- **Nur gelesene Parameter.** Ein Parameter ohne `mut` (auch `self`), den der Rumpf weder ändert noch bei seiner letzten Benutzung als Ganzes oder als Inhalt eines `case` weitergibt, kostet am Aufruf keinen Zählerschritt: der Aufgerufene leiht den Wert, der Aufrufer hält ihn bis nach dem Aufruf. Das ist sicher, weil jede Variable ihren eigenen Zähler hat (auch Schleifenvariablen, Namen aus Mustern und Eingefangenes) und es keine globalen Variablen gibt: während des Aufrufs kann nur ein Operand desselben Aufrufs die Variable des Aufrufers ändern (`f(s, mut s)`, `b.swap(b.name)`, `f(s, g(mut s))`), und dann wird kopiert. Kopiert wird außerdem, wo der Aufgerufene den Parameter oder einen Teil davon zurückgibt, ablegt, in einem Literal einfängt oder für `defer` festhält, und bei Aufrufen über einen Funktionswert. Für das Programm ändert sich nichts.
- **Teilliste in der Schleife.** `for T x in xs.slice(a, b)` läuft als Indexschleife über `xs` (Schnappschuss wie oben), ohne die Teilliste zu kopieren; Grenzprüfung, Abbruch und Index `i` ab 0 sind die von `xs.slice(a, b)`; ebenso `xs.slice(a)`.
- **Selbstbezug.** Über `[]T` und `map` darf ein Typ sich selbst enthalten (ein `struct Tree` mit dem Feld `[]Tree kids`, Beispiel unten): die Liste ist ein eigener Speicher.

```dif snippet
[]int xs = [1, 2, 3]
[]int ys = xs
xs[0] = 10
xs.push(4)
print(xs)
print(ys)
for int x in xs: if x == 10: xs.push(99)
print(xs.len())
```

Ausgabe: `[10, 2, 3, 4]`, `[1, 2, 3]`, `5`.

```dif snippet
u8 x = 7
print([1, 2])
print([1, 2.5])
print([2.5, 1])
print([x, 1])
```

Ausgabe: `[1, 2]`, `[1, 2.5]`, `[2.5, 1]`, `[7, 1]`.

```dif error R8
void main() {
	int x = 1
	print([x, 2.5])
}
```

```
main.dif:3:12: error[R8]: expected int, found f64
  hint: int(2.5)
```

```dif
struct Hall {
	[]int taken = []
	[]int rows = [0, 0, 0]
}

void book(mut Hall h, int i) {
	h.taken.push(i)
	h.rows[i] += 1
}

void main() {
	Hall a = Hall{}
	Hall b = a
	book(mut b, 2)
	print(a)
	print(b)
}
```

Ausgabe: `Hall{taken: [], rows: [0, 0, 0]}`, `Hall{taken: [2], rows: [0, 0, 1]}`.

```dif
struct Tree {
	int value
	[]Tree kids = []
}

int Tree.total() {
	int sum = self.value
	for Tree k in self.kids: sum += k.total()
	return sum
}

void main() {
	Tree leaf = Tree{value: 2}
	Tree root = Tree{value: 1, kids: [leaf, leaf]}
	root.kids[0].value = 10
	print(root.total())
	print(leaf.value)
}
```

Ausgabe: `13`, `2`.

```dif snippet
[]int a = [1, 2, 3]
[]int b = a
b[0] = 9
print(a)
print(b)
print(b.len())
[][]int grid = [[1, 2], [3, 4]]
grid[1][0] = 7
print(grid)
```

Ausgabe: `[1, 2, 3]`, `[9, 2, 3]`, `3`, `[[1, 2], [7, 4]]`.

```dif panic "index 3 out of bounds for length 3"
[]int xs = [1, 2, 3]
int i = 3
print(xs[i])
```

```
panic: index 3 out of bounds for length 3 (main.dif:4:13)
```

```dif panic "index 3 out of bounds for length 3"
[]int a = [1, 2, 3]
print(a[3])
```

```
panic: index 3 out of bounds for length 3 (main.dif:3:12)
```

```dif error R5
void main() {
	[3]int a = [1, 2, 3]
	print(a)
}
```

```
main.dif:2:2: error[R5]: `[3]int` is an array of fixed size, which does not exist
  hint: use a list: []int
```

```dif error R8
void main() {
	print([])
}
```

```
main.dif:2:8: error[R8]: `[]` has no type here: nothing says what the list holds
  hint: give it a variable with a type first, for example []int xs = []
```

### R6 — `mut`

**Regel.** Soll eine Funktion ein Argument ändern, steht `mut` in der Signatur und am Aufruf; die Änderung landet beim Aufrufer. Eine Änderung, die danach nie gelesen wird, ist ein Fehler (sie träfe nur eine Kopie). `mut` nimmt Orte: Variablen, Felder und Elemente. Ein Ort geht höchstens einmal veränderbar in einen Aufruf: als `self` einer Methode mit `mut self` oder als `mut`-Argument; überlappen zwei Orte, ist das ein Fehler, bei Elementen mit Laufzeit-Index ein Abbruch. Liest derselbe Aufruf einen Ort zusätzlich, bekommt der lesende Teil einen Schnappschuss.

**Grammatik:** `param` (R2), `arg` (§2), `place` (R3).

Teil 2a legt fest:

- **Orte und Wurzeln.** Ein Ort ist eine Variable, ein Parameter oder `self` (seine *Wurzel*), gefolgt von Feldern: `p`, `p.x`, `scene.player.pos`. Was einen Ort ändert, ändert seine Wurzel.
- **Ändern und Lesen.** Ändern heißt: einem Ort zuweisen; mit `+=` usw. rechnen; ihn mit `mut` an einen Parameter übergeben, den die aufgerufene Funktion ändert; auf ihm eine Methode mit `mut self` aufrufen. Die letzten drei lesen den Ort zugleich. Lesen heißt jede andere Benutzung der Wurzel oder eines Teils davon.
- **Signatur und Aufruf.** Ein Parameter `mut T p` ändert den Ort, den der Aufrufer mit `mut` übergibt: `shift(mut b, 5)`, `shift(mut scene.player, 5)`. Ein Ort mit `const`-Wurzel geht nie mit `mut` hinein (`R4`, `` cannot pass const `k` as mut ``). Meldungen, jeweils `R6` am Argument:
  - `mut` fehlt: `` `shift` changes its `p`; pass it as mut ``, Hinweis: der Aufruf samt `mut`;
  - `mut` zu viel: `` `show` takes `p` without mut ``, Hinweis: der Aufruf ohne `mut`;
  - kein Ort nach `mut` (`mut f()`, `mut 1`): `` `…` is not a variable, field or element, so it cannot be passed as mut ``.
- **Überflüssiges `mut`.** Ändert eine Funktion einen `mut`-Parameter nie (kein Ort mit dieser Wurzel wird geändert), ist das `R6` am `mut` des Parameters, Meldung `` `p` is never changed; remove mut ``, Hinweis: die Signatur ohne `mut`. Aufrufe, die dort `mut` übergeben, werden nicht zusätzlich gemeldet und zählen nicht als Änderung.
- **Verlorene Änderung.** Orte sind Pfade aus Wurzel und Feldern (`p`, `p.x`, `p.inner.y`); ein Index gehört zum indizierten Ort (`xs[i]` ist `xs`, `p.items[i].f` ist `p.items`), weil er erst zur Laufzeit feststeht. Eine Änderung eines Ortes ist verloren, wenn auf keinem Weg danach dieser Ort, ein Teil davon (`p.x.z`) oder ein Ganzes, das ihn enthält (`p`, etwa als Argument, in `print(p)`, `return p` oder `q = p`), gelesen wird, bevor der Ort ganz neu zugewiesen wird (`p.x = …` beendet `p.x` und alles darunter, `v = …` alles unter `v`; ein Index beendet nichts) oder die Funktion endet. Ein Lesen von `p.y` rettet also eine Änderung von `p.x` nicht; ein Methodenaufruf `p.show()` liest `p` ganz. Aufrufe mit `mut p.x` ändern wie bisher den Ort der Wurzel `p`. Am Ende einer Funktion gelten `mut`-Parameter und `mut self` als gelesen, weil die Änderung beim Aufrufer landet. In einer Schleife zählt der nächste Durchlauf als „danach“; ein `n += 1` im Rumpf liest dort den Wert des vorigen Durchlaufs und gilt darum als gelesen. Eine verlorene Änderung ist `R6` an ihrem Ort; die Meldung nennt den Pfad:
  - an einem Parameter ohne `mut`: `` the change to `p.x` is lost: `p` is a copy `` (bei einer ganzen Änderung `` the change to `p` is lost … ``), Hinweis `take it as mut: ` und die Signatur samt `mut`;
  - sonst: `` `x.y` is changed but never read afterwards ``, Hinweis `use the value, or remove the change`.
  
  Ein `defer` (R23) ändert und liest seine Orte nicht an seiner Zeile, sondern auf jedem Weg aus seinem Block, nach dem Rückgabewert. Seine Änderung ist verloren, wenn sie nach keinem dieser Wege gelesen wird; ein weiteres `defer`, das danach läuft und denselben Ort ändert, liest sie. Gemeldet wird sie an der `defer`-Zeile. An einer Variable, die nicht Parameter ist, lautet der Hinweis `` `xs.push(1)` runs when the block ends, and nothing reads `xs` after that: call it without defer before `xs` is read, or read `xs` after the block ``.

  Ein Aufruf einer Funktion, einer Methode mit `mut self` oder eines Funktionswerts, der eine Variable ändert, wird auch durch seine anderen Ergebnisse gebraucht: Benutzt das Programm seinen Wert (nicht `_ = …`, nicht `void` oder `void|E`) oder liest es danach einen anderen Ort, den derselbe Aufruf geändert hat, ist keine seiner Änderungen verloren. `print(queue.take())` ist also auch als letzte Benutzung von `queue` richtig. Das gilt nur für Variablen mit eigener Deklaration. Ein Parameter ohne `mut`, eine Schleifenvariable und eine Bindung im `switch` sind Kopien, deren Änderung das Original nie sieht; dort bleibt es bei `R6`. Eingebaute Methoden (`xs.pop()`, §4.4) haben eine Form, die nichts ändert, und bleiben ebenfalls bei der Regel.

  Gemeldet wird je Ort (Wurzel mit Feldpfad) die erste verlorene Änderung. Der Anfangswert einer Deklaration ist keine Änderung: `int x = 0` gefolgt von `x = 1; x = 2; print(x)` meldet `x = 1`.
- **Keine Aliase.** In einem Aufruf geht ein Ort höchstens einmal veränderbar hinein: als `self` einer Methode mit `mut self` oder als `mut`-Argument. Zwei solche Orte dürfen sich nicht überlappen (`a` und `a.x`, oder zweimal `a.x`), sonst `R6` am zweiten, Meldung `` `p` goes into this call changeable twice ``, Hinweis `pass it changeable only once`. Liest der Aufruf denselben Ort zusätzlich als Argument ohne `mut`, bekommt dieses Argument den Wert von vor dem Aufruf. Ein Aufruf im Argument eines anderen ist ein eigener Aufruf: `f(mut a, g(mut a))` ist erlaubt, `g` ist fertig, bevor `f` beginnt.

Teil 2c ergänzt Elemente:

- Ein Ort ist auch ein Element einer Liste, `xs[i]`, `grid[1][0]`, `scene.items[i].pos`; seine Wurzel ist die Variable am Anfang. `m[k]` einer Map ist kein Ort (R30). Wer `xs[i]` ändert, ändert `xs`. `normalize(mut tasks[i])` und `tasks[i].done = true` sind gültig. Der Index wird vor dem Aufruf ausgewertet und geprüft (R14).
- **Überlappung.** `xs` und `xs[i]` überlappen immer, `xs[0]` und `xs[0]` ebenso, `xs[0]` und `xs[1]` nie; `R6` wie oben (`` `xs[0]` goes into this call changeable twice ``); sind beide Orte Elemente derselben Liste, lautet der Hinweis `to swap two elements use xs.swap(i, j)` (mit dem Namen des Orts statt `xs`). Zwei Elemente derselben Wurzel, von denen ein Index erst zur Laufzeit feststeht (`swap(mut xs[i], mut xs[j])`), prüft das Programm beim Aufruf; gleiche Indizes brechen mit `overlapping mut arguments: index <n>` ab (R14), `<n>` ist der gemeinsame Index. Wer zwei Elemente vertauschen will, nimmt `xs.swap(i, j)` (§4.4); Abbrüche tragen keinen Hinweis.

Teil 2d ergänzt Funktionsliterale (R26):

- **Ein Literal ändert nichts ringsum.** Es nimmt beim Auswerten eine Kopie jedes Namens der Umgebung, den es benutzt, und liest nur diese Kopien (R26). Darum ist ein Literal nie ein Weg in einen Aufruf: „Keine Aliase“ gilt unverändert und kennt keine Literale, ein Schnappschuss-Sonderfall entfällt. Ein Literal sieht immer den Wert von vor dem Aufruf: `xs.sort_by(…)` mit einem Literal, das `xs` liest, liest die Liste vor dem Sortieren.
- **Änderung an einem eingefangenen Namen.** Weist ein Literal einem Namen der Umgebung oder einem Teil davon zu, rechnet es mit `+=` usw. oder ruft es darauf eine Methode mit `mut self`, ist das immer `R6` an der Änderung: Meldung `` the change to `x` is lost: `x` is a copy ``, Hinweis `a function literal sees a copy; return the value or use a for loop`. `x` ist die Wurzel (`p.x = 1` meldet `p`); gemeldet wird pro Wurzel die erste Änderung. Das gilt für jeden Namen der Umgebung: Variablen, Parameter mit und ohne `mut`, `self` und die Namen äußerer Literale. Eine `const`-Wurzel bleibt `R4`. Ein Griff (R5) ist keine Ausnahme der Regel, sondern fällt nicht darunter: seine Kopie ist derselbe Griff, und eine Methode, die hinter den Griff schreibt, ändert den Namen nicht.
- **Verlorene Änderung.** Was ein Literal liest, gilt am Aufruf als gelesen: eine Änderung vor dem Aufruf, die nur das Literal liest, ist nicht verloren. Parameter und Variablen des Literals selbst folgen den Regeln einer Funktion (siehe oben): die Änderung an einem Parameter ohne `mut` meldet `` the change to `p` is lost: `p` is a copy `` ohne Hinweis, weil sein Typ vom Aufruf kommt.

```dif
struct Point {
	int x
	int y
}

void shift(mut Point p, int dx): p.x += dx

int gcd(int a, int b) {
	while b != 0 {
		int t = b
		b = a % b
		a = t
	}
	return a
}

void main() {
	Point b = Point{x: 1, y: 2}
	shift(mut b, 5)
	print(b)
	print(gcd(48, 18))
}
```

Ausgabe: `Point{x: 6, y: 2}`, `6`.

```dif error R6
struct Point {
	int x
	int y
}

void shift(mut Point p, int dx) {
	p.x += dx
}

void main() {
	Point b = Point{x: 1, y: 2}
	shift(b, 5)
	print(b)
}
```

```
main.dif:12:8: error[R6]: `shift` changes its `p`; pass it as mut
  hint: shift(mut b, 5)
```

```dif error R6
struct Point {
	int x
	int y
}

void nudge(Point p) {
	p.x += 1
	print(p.y)
}
```

Das Lesen von `p.y` liest die Änderung an `p.x` nicht.

```
main.dif:7:5: error[R6]: the change to `p.x` is lost: `p` is a copy
  hint: take it as mut: void nudge(mut Point p)
```

```dif error R6
struct Point {
	int x
	int y
}

void swap_x(mut Point a, mut Point b) {
	int t = a.x
	a.x = b.x
	b.x = t
}

void main() {
	Point p = Point{x: 1, y: 2}
	swap_x(mut p, mut p)
	print(p)
}
```

```
main.dif:14:16: error[R6]: `p` goes into this call changeable twice
  hint: pass it changeable only once
```

```dif error R6
struct Point {
	int x
	int y
}

int sum(mut Point p) {
	return p.x + p.y
}

void main() {
	Point p = Point{x: 1, y: 2}
	print(sum(mut p))
}
```

```
main.dif:6:9: error[R6]: `p` is never changed; remove mut
  hint: int sum(Point p)
```

### R7 — Methoden

**Regel.** Eine Methode ist eine Funktion an einem Typ: `R T.name(params)`. In ihr ist `self` der Ort, an dem sie aufgerufen wird. Ändert sie `self`, steht `mut self` als erster Parameter: `void Point.move(mut self, int dx)`. Methoden ohne `mut self` gehen auch auf Ausdrücken. Ohne `mut self` arbeitet eine Methode auf einer Kopie von `self`, wie ein Parameter ohne `mut`: `int P.peek() { self.x += 1; return self.x }` darf `self` ändern und danach lesen, die Änderung wirkt nur in der Methode; der Aufruf hat keine Wirkung (R13).

```ebnf
method_decl = type IDENT "." IDENT "(" [ "mut" "self" [ "," ] ] [ params ] ")" func_body ;   (* R Typ.name(…) *)
```

Ein Methodenaufruf `x.name(…)` ist ein `postfix` aus §2.

Teil 2a legt fest:

- Methoden gibt es für die `struct`- und `enum`-Typen des Moduls und, eingebaut, für `str`, `rune`, Zahlen, Listen und Maps (§4); eigene Methoden an anderen Typen sind `R7`, an Typen anderer Module `R16`. Der Name steht in der Form `Typ.name`, darum findet `grep "Point.scale"` die Definition. Außer `mut self` steht `self` nie in der Parameterliste; `mut self` ist nur der erste Parameter einer Methode, sonst `R7`, Meldung `` `mut self` is a parameter of `…`, but not the first one ``.
- In der Methode ist `self` der Ort, auf dem sie aufgerufen wird, vom Typ `Typ`. Sie darf ihn lesen; ändern darf sie ihn nur mit `mut self` (`self.x *= k`, `self = Point{x: 0, y: 0}`). `self` außerhalb einer Methode ist `R7`.
- `mut self` steht in der Signatur wie `mut` an einem Parameter (R6); aus dem Rumpf wird es nicht abgeleitet, eine Änderung im Rumpf bricht also nie fremde Aufrufe. Eine Methode ändert `self`, wenn sie (R6) einen Ort mit der Wurzel `self` ändert, etwa `self.x = 1`, `shift(mut self.pos, 1)` oder `self.inner.bump()` mit einer Methode `bump(mut self)`. Dann gilt wie bei Parametern: ohne `mut self` ist die Änderung verloren, `R6` an der Änderung, Meldung `` the change to `self.x` is lost: `self` is a copy ``, Hinweis `take it as mut: void Point.move(mut self, int dx)`; ein `mut self`, das nie ändert, ist `R6` an `mut`, Meldung `` `self` is never changed; remove mut ``, Hinweis die Signatur ohne `mut self`.
- Eine Methode mit `mut self` braucht vor dem Punkt einen Ort (R6), dessen Wurzel keine `const`-Variable ist; auch Teilorte wie `scene.player.move(1)`. Vor einem anderen Ausdruck ist sie `R7` am Aufruf, Meldung `` `Counter.inc` changes self and needs a variable ``, Hinweis `store the value in a variable first`. Am Aufruf steht kein `mut`: der Methodenaufruf zeigt schon, dass der Ort vor dem Punkt gemeint ist. Für R6 zählt der Aufruf als Lesen und Ändern dieses Ortes.
- Eine Methode ohne `mut self` geht auf jedem Ausdruck: `fresh().total()`, `a.moved(1).moved(2)`.
- Eingebaute Methoden (§4) folgen denselben Regeln; die Tabellen dort nennen, welche `self` ändern (als hätten sie `mut self`). In der Meldung steht der Typ: `` `[]int.push` changes self and needs a variable ``.
- Ein unbekannter Methodenname ist `R4`, mit dem ähnlichsten Namen als Hinweis.
- **Methode im Typ.** Steht eine Methode in den Klammern ihres `struct` oder `enum` (`T name(…)` mit Rumpf; auch `name(…)`, `def`, `fn`, `function` oder `func` davor, ebenso `pub` und Wörter wie `public`), ist das genau eine Meldung am Namen, `R7.method_inside`. Der Hinweis nennt den fertigen Kopf: `` move it behind the `}` of `C`: int C.twice() ``. `self`, `&self`, `C self`, `self: C` oder `this` als erster Parameter fällt darin weg; `mut self` steht darin, wenn es schon dasteht (auch `&mut self`) oder der Rumpf `self` sicher ändert. Fehler im Rumpf meldet der Compiler erst, wenn die Methode am richtigen Platz steht; die Felder davor und dahinter liest er normal. Ein Feld mit Funktionstyp (`int(int) f`) ist keine Methode.
  `dif fix` zieht alle Methoden eines Typs, bei denen er sicher ist, in ihrer Reihenfolge mit den Kommentaren direkt darüber hinter den Typ. Keinen Fix gibt es, wenn der Rumpf ein Feld oder eine Methode des Typs ohne `self` nennt (`n`, `this.n`; der Hinweis sagt dann `` in its body write self.n, not n ``), wenn offen ist, ob er `self` ändert, wenn der Typ des Ergebnisses fehlt oder hinter den Parametern steht, und wenn sich Code eine Zeile mit der Methode oder der `}` teilt.
  Eine Methode mit `static`, oder mit `fn` oder `def` ohne `self`, ist eine Funktion: `R7.static_method`, der Hinweis nennt ihren Kopf ohne den Typ. `C(…) { … }` in `C` ist `R7.constructor`, Hinweis `write the value where you need it: C{n: …}`. Beide haben keinen Fix.
  Fehlt dem Typ die `}`, sodass die nächste Funktion auf seiner Einrückung steht, ist das `S1.block_unclosed` an seiner `{`.

```dif
struct Point {
	int x
	int y
}

Point Point.moved(int dx) {
	Point q = self
	q.x += dx
	return q
}

void Point.scale(mut self, int k) {
	self.x *= k
	self.y *= k
}

void shift(mut Point p, int dx): p.x += dx

void main() {
	Point a = Point{x: 1, y: 2}
	Point b = a
	b.x = 10
	shift(mut b, 5)
	b.scale(2)
	Point c = b.moved(1)
	print("{a} {b} {c}")
}
```

Ausgabe: `Point{x: 1, y: 2} Point{x: 30, y: 4} Point{x: 31, y: 4}`.

```dif error R7
struct Counter {
	int n
}

void Counter.inc(mut self) {
	self.n += 1
}

Counter fresh() {
	return Counter{n: 0}
}

void main() {
	fresh().inc()
}
```

```
main.dif:14:2: error[R7]: `Counter.inc` changes self and needs a variable
  hint: store the value in a variable first
```

```dif error R6
struct Point {
	int x
}

void Point.move(int dx) {
	self.x += dx
	print(dx)
}

void main() {
	Point p = Point{x: 1}
	p.move(2)
	print(p)
}
```

```
main.dif:6:2: error[R6]: the change to `self.x` is lost: `self` is a copy
  hint: take it as mut: void Point.move(mut self, int dx)
```

```dif error R6
struct Point {
	int x
}

int Point.get(mut self) {
	return self.x
}

void main() {
	Point p = Point{x: 1}
	print(p.get())
	print(p)
}
```

```
main.dif:5:15: error[R6]: `self` is never changed; remove mut
  hint: int Point.get()
```

### R8 — Keine Typmischung

**Regel.** Typen mischen sich nie von selbst. Operatoren verlangen gleiche Typen; `T(x)` wandelt exakt um oder bricht ab; absichtlich runden mit `round()`/`trunc()`; Text baut man mit `"{x}"`. Ausdrücke nur aus Literalen rechnen im Typ ihrer Stelle; ohne Stelle ist ein Literal ohne Punkt `int`, mit Punkt `f64`; Float-Literale werden auf den nächsten Wert gerundet. „Steht beim Kompilieren fest“ heißt: nur Literale und `const`.

**Grammatik:** die Ausdrücke aus §2; die Regel prüft ihre Typen.

Teil 1 legt fest:

| Operator | Operanden | Ergebnis |
|---|---|---|
| `+ - * / %` | `int, int` | `int` |
| `& \| ^ << >>` | `int, int` | `int` |
| `~`, Vorzeichen `-` | `int` | `int` |
| `+` (Verkettung) | `str, str` | `str` |
| `== !=` | gleicher Typ (`int`, `bool`, `str`) | `bool` |
| `< <= > >=` | `int, int` oder `str, str` | `bool` |

- Jede andere Kombination ist `R8`, z. B. `"41" + 1` mit Hinweis `build text with interpolation: "{a}{b}"`. Die Operanden von `&&`, `||` und `!` prüft R9.
- **Fehlt der Wert.** Steht ein `?T` oder `T|E`, wo ein `T` stehen muss (Rechnen, Vergleich, `+=`, `-x`, `~x`, `T(x)`, jede Stelle eines `T`), und würde das `T` dort passen, bleibt es bei der Meldung der Stelle (`R8`, bei `T(x)` `R31`), und der Hinweis ist `a value may be missing: …` mit diesen Formen: `try x`, nur wo es ohne `or` gültig ist (die Funktion oder das innerste Literal gibt bei `?T` ein `?U` zurück, bei `T|E` ein `U|E` mit demselben `E`, oder die Stelle liegt in einem `test`), oder `try x or …`, wenn sie ein `U|F` mit anderem Fehlertyp gibt (bei `?T` jedes `U|F`), sonst kein `try`; dann `x ?? …`; dann `switch`. Der Ersatzwert ist immer `…`, nie eine Zahl. Als Operand eines Operators steht `x ?? …` in Klammern, denn `??` bindet am schwächsten. Beispiele: `a value may be missing: try x + try y, or (x ?? …) + (y ?? …), or switch`, `a value may be missing: m["a"] ?? …, or switch`. Passt auch das `T` nicht (`?int + str`), gibt es diesen Hinweis nicht. Keinen Hinweis bekommt ein `mut`-Argument, und kein zusammengesetzter Operator, dessen Ziel selbst fehlen kann. `== !=` zwischen `?T` und `T` behält `x == some(3)`. Keiner hat einen Fix.
- `+` verbindet zwei `str`. Werte anderer Typen kommen nur über `"{x}"` in einen Text; das meint die Regel mit „Text baut man mit `"{x}"`“.
- **Stelle** eines Ausdrucks ist der Typ, den sein Ziel verlangt: die deklarierte Variable, der Parameter, der Rückgabetyp, der andere Operand eines Vergleichs. Ein `if` als Wert gibt seine Stelle an die Zweige weiter (R15), `try` und `??` geben sie an einen generischen Aufruf weiter (R12, R27). Ohne Stelle (`print(7 / 2)`) ist ein Literal `int`.
- **Ausdrücke nur aus Literalen und `const`** (deren Wert selbst so feststeht) rechnet der Compiler exakt aus, ohne Überlauf zwischendurch, mit der Division des Typs ihrer Stelle (`int k = 7 / 2` ist `3`). Erst das Ergebnis muss in den Typ passen, sonst `R8` (`int x = 9223372036854775808`, Hinweis `the value does not fit in int`). Darum ist `-9223372036854775808` ein gültiges `int`. Bit-Operatoren und Shifts rechnen dabei wie zur Laufzeit auf 64 Bit (R29), `1 << 63` ist also `-9223372036854775808`.
- Ein Literal, dessen Art nicht zur Stelle passt (`bool b = 1`), ist `R8`.
- **Rückgabe auf jedem Weg.** Eine Funktion mit Rückgabetyp (nicht `void`) endet auf jedem Weg mit `return` und einem Wert; sonst `R8` an ihrem Namen, Meldung `` `f` does not return a value on every path ``, Hinweis `end it with return, e.g. return 0` (mit `0`, `false`, `""` oder `…` je nach Typ). Ein Block *endet so*, wenn seine letzte Anweisung `return` ist, ein `if` mit `else`, dessen Zweige alle so enden, ein vollständiger `switch` (R10), dessen Zweige alle so enden, oder `while true` ohne `break` für diese Schleife. `return` ohne Wert in einer solchen Funktion und `return` mit Wert in einer `void`-Funktion sind `R8`.

```dif snippet
int a = 7 / 2
str s = "a ist {a}"
print(s + "!")
```

```dif error R8
void main() {
	print("41" + 1)
}
```

```
main.dif:2:13: error[R8]: cannot apply `+` to str and int
  hint: build text with interpolation: "{a}{b}"
```

### R8, Teil 2c — Zahlenbreiten, `f64` und `rune`

**Regel.** R8 gilt für alle Zahlentypen: sie mischen sich nie von selbst, auch `int` und `i32` nicht.

**Grammatik:** `prim_type` (R2), `INT`, `FLOAT`, `RUNE` (§1.4).

Teil 2c legt fest:

| Typ | Bits | Werte |
|---|---|---|
| `int` | 64 | `-9223372036854775808 … 9223372036854775807` |
| `i8` `i16` `i32` | 8 16 32 | `-128 … 127`, `-32768 … 32767`, `-2147483648 … 2147483647` |
| `u8` `u16` `u32` `u64` | 8 16 32 64 | `0 … 255`, `0 … 65535`, `0 … 4294967295`, `0 … 18446744073709551615` |
| `f64` | 64 | IEEE 754 binary64 (R29) |
| `rune` | 32 | ein Unicode-Codepoint `0 … 10FFFF` ohne Surrogate (D800 … DFFF) |

Ein *Ganzzahltyp* ist `int`, `i8 … u64`; *Zahlentyp* ist ein Ganzzahltyp oder `f64`. Die Tabelle von Teil 1 gilt für jeden Ganzzahltyp, ergänzt so:

| Operator | Operanden | Ergebnis |
|---|---|---|
| `+ - * / %` | zwei gleiche Ganzzahltypen, oder zwei `f64` (`%` ist dort `fmod`) | derselbe Typ |
| `& \| ^ << >>` | zwei gleiche Ganzzahltypen (bei `<<`/`>>` hat auch die Weite diesen Typ) | derselbe Typ |
| `a.wrap_add(b)`, `a.wrap_sub(b)`, `a.wrap_mul(b)` | zwei gleiche Ganzzahltypen, wie bei `+` (§4.3) | derselbe Typ |
| `~` | Ganzzahltyp | derselbe Typ |
| Vorzeichen `-` | `int`, `i8`, `i16`, `i32`, `f64` | derselbe Typ |
| `== !=` | zwei gleiche Typen, die `equal` sind (R28) | `bool` |
| `< <= > >=` | zwei gleiche Typen aus Zahlentypen, `rune`, `str` | `bool` |

- **Typ eines Literals.** Ein Literal nimmt den Typ seiner Stelle (Teil 1). Bei einem binären Operator ist die Stelle des einen Operanden der Typ des anderen: `u8 y = x + 100` rechnet mit `100` als `u8`. Ein Rechenausdruck nur aus Literalen (`+ - * / %`, Vorzeichen `-`, Klammern) neben einem `f64` rechnet ganz in `f64`, gleich auf welcher Seite er steht: `celsius * (9 / 5) + 32` und `9 / 5 * celsius + 32` sind bei 100 beide `212`. Das gilt ebenso bei Vergleichen (`half == 1 / 2`), bei `+= -= *= /=`, neben den anderen Elementen einer Liste und den anderen Schlüsseln bzw. Werten einer Map (`[half, 1 / 2]`) und neben einem Float-Literal (`9 / 5 * 1.0` ist `1.8`). Eine Variable oder Konstante vom Typ `int` in dem Ausdruck ändert nichts: er bleibt `int` und passt nicht neben ein `f64`. Ohne Stelle ist ein Ganzzahl-Literal `int`, ein Float-Literal `f64`.
- **Art.** Ein Ganzzahl-Literal passt an die Stelle eines jeden Zahlentyps (`f64 x = 3`, `u8 b = 255`); ein Float-Literal nur an die eines `f64`, auch wenn sein Wert ganz ist (`int n = 2.0` ist `R8`, Meldung `` expected int, found f64 ``, Hinweis `int(2.0)` bzw. die Zahl ohne Punkt). `rune` hat nur `RUNE`-Literale; `rune r = 97` ist `R8`, Hinweis `rune(97)` bzw. `'a'`.
- **Passt der Wert?** Ein Ganzzahl-Ausdruck aus Literalen und `const`, dessen Ergebnis nicht in den Typ der Stelle passt, ist `R8` am Ausdruck, Meldung `` expected u8, found 256 ``, Hinweis `the value does not fit in u8`. Das gilt auch für negative Werte an unsigned-Stellen (`u8 x = -1`). Ausdrücke aus Ganzzahl-Literalen rechnet der Compiler exakt (Teil 1).
- **`f64`-Literale** werden einzeln auf den nächsten `f64` gerundet. Ein Literal, das sich nicht darstellen lässt, ist `R8` am Literal, Meldung `` expected f64, found 1e400 ``, Hinweis `the value does not fit in f64`: das gilt, wenn es dabei `inf` würde (`1e400`) und wenn ein Literal ungleich 0 dabei 0 würde (`1e-400`, `0.0` ist erlaubt); es gibt keinen stillen Überlauf und keinen stillen Unterlauf. **Ausdrücke** aus `f64`-Werten rechnen dagegen Operation für Operation in IEEE 754, auch beim Kompilieren, und liefern genau das Ergebnis der Laufzeit: `0.1 + 0.2` ist `0.30000000000000004`, `1.0 / 0.0` ist `inf` und `1e300 * 1e300` ist `inf`, kein Fehler (R29).
- **Keine Mischung.** Zwei verschiedene Zahlentypen an einem Operator sind `R8` am Operator, Meldung `` cannot apply `+` to int and i32 ``, Hinweis: der rechte Operand in den Typ des linken umgewandelt (`a + int(b)`). Ebenso eine Zahl an der Stelle eines anderen Zahlentyps (`f64 x = n`, Argument, `return`): `` expected f64, found int ``, Hinweis `f64(n)`. Es gibt keine Erweiterung `u8` → `int` und keine von `int` → `f64`.
- **Nicht erlaubt.** `-x` an `u8 … u64` ist `R8`, Meldung `` cannot apply `-` to u8 ``, Hinweis `use (0).wrap_sub(x) for wrapping, or a signed type`. `& | ^ << >> ~` an `f64` sind `R8` mit derselben Meldung; Hinweis `use ints for bit operations`. `wrap_add`, `wrap_sub` und `wrap_mul` an `f64` gibt es nicht (`R4.no_method`); mit zwei verschiedenen Ganzzahltypen sind sie `R8` am Methodennamen, Meldung `` cannot apply `wrap_add` to u8 and i8 ``, Hinweis `a.wrap_add(u8(b))`. `< <= > >=` an `bool`, Structs und Listen sind `R8`.
- **`rune`** hat keine Arithmetik und keine Verknüpfung mit Zahlen: `r + 1` ist `R8`, Meldung `` cannot apply `+` to rune and int ``, Hinweis `rune(int(r) + 1)`; `str + rune` ebenso, Hinweis `build text with interpolation: "{s}{r}"`. Zwei `rune`: `a - b` hat den Hinweis `int(a) - int(b)` und den Fix dazu (nicht bei `-=`, und nicht, wenn zwischen den Operanden ein Kommentar steht); `a + b` den Hinweis `"{a}{b}" for text, int(a) + int(b) for a number` (nicht, wenn `a` oder `b` nicht zwischen `{}` stehen kann). Mit einem `int` `n`: `1 + r` → `rune(1 + int(r))`, `n - r` → `n - int(r)`; `==`, `!=` und `<` … → `int(r) == n` bzw. `n == int(r)`. `==`, `!=` und `<` … zwischen zwei `rune` vergleichen Codepoints. Umwandlungen R31, Methoden §4.2.
- **`switch`** geht auch über jeden Ganzzahltyp und über `rune` (R10); die `case`-Werte sind Literale oder `const` dieses Typs.

```dif error R8
void main() {
	int a = 1
	i32 b = 2
	print(a + b)
}
```

```
main.dif:4:10: error[R8]: cannot apply `+` to int and i32
  hint: a + int(b)
```

```dif error R8
void main() {
	u8 x = 256
	print(x)
}
```

```
main.dif:2:9: error[R8]: expected u8, found 256
  hint: the value does not fit in u8
```

```dif error R8
void main() {
	rune r = 'a'
	rune next = r + 1
	print(next)
}
```

```
main.dif:3:16: error[R8]: cannot apply `+` to rune and int
  hint: rune(int(r) + 1)
```

### R9 — Bedingungen sind `bool`

**Regel.** Bedingungen sind `bool`, nichts anderes.

```ebnf
cond = expr ;      (* in if_stmt, while_stmt und als Operand von &&, ||, ! *)
```

Bedingungen stehen in `if`, `else if`, `while` und als Operanden von `&&`, `||`, `!`. Ein anderer Typ ist `R9`; es gibt kein „wahr-ish“ für Zahlen oder Texte. `&&`, `||` und `!` liefern `bool`; `&&` und `||` werten ihren rechten Operanden nur aus, wenn er das Ergebnis noch ändern kann.

Kann der Wert fehlen, nennt der Hinweis die Form, die geht. Bei `?bool` in `if`, `while`, `&&`, `||`, `!` und `assert`: `if none counts as false: x ?? false` (unter `!`: `!(x ?? false)`, neben `&&` und `||`: `(x ?? false)`), bei `bool|E` ebenso mit `if an error counts as false:`. Ein anderes `?T`: `test for a value: x != none`, unter `!` `x == none`. Ein anderes `T|E`: `use switch: an int|str has the cases ok(n) and err(e)`; `void|E` bekommt keinen Hinweis.

```dif snippet
int n = 3
while n > 0 && n != 7: n -= 1
```

```dif error R9
void main() {
	int n = 3
	while n {
		n -= 1
	}
}
```

```
main.dif:3:8: error[R9]: condition is int, not bool
  hint: compare explicitly: while n != 0
```

### R10 — `switch`

**Regel.** `switch` deckt jeden möglichen Wert ab: alle Varianten oder `default`. Jeder `case` ist ein eigener Block und endet von selbst. Wo ein Ausdruck steht, gibt `switch` den Wert seines Falls. Varianten eines `enum` schreibt man ohne ihren Typ, wo die Stelle ihn nennt, sonst mit ihm; `T|E` und `?T` sind keine `enum`s, sie haben die eingebauten Formen `ok`, `err`, `some`, `none`.

```ebnf
switch_stmt = "switch" expr "{" NL { NL } { case } [ default ] "}" ;
case        = "case" pattern { "," pattern } ":" case_body ;
default     = "default" ":" case_body ;
case_body   = simple NL { NL } | NL { stmt NL { NL } } ;   (* simple: R3 *)
switch_expr = "switch" expr "{" NL { NL } { value_case } [ value_default ] "}" ;
value_case  = "case" pattern { "," pattern } ":" case_value ;
value_default = "default" ":" case_value ;
case_value  = ( expr | leave ) NL { NL } | NL { NL } { stmt NL { NL } } ( expr | leave ) NL { NL } ;
leave       = "return" [ expr ] | "break" | "continue" ;   (* break direkt in einem case ist R11 *)
pattern     = [ "-" ] INT | STRING | RUNE | variant_pat | result_pat ;
variant_pat = IDENT { "." IDENT } [ "(" binding { "," binding } ")" ] ;   (* V, E.V, mit Modul io.E.V, oder eine const *)
result_pat  = "ok" [ inside ] | "err" [ inside ] | "some" [ inside ] | "none" ;
inside      = binding | variant_pat | "(" ( binding | variant_pat ) ")" ;
binding     = IDENT | "_" ;
```

Teil 2a legt fest:

- `switch` geht über `int` (und die anderen Ganzzahltypen, Teil 2c), `rune` (Teil 2c), `str`, `enum` und (Teil 2b) `T|E` und `?T`. Über einem anderen Typ (`f64`, Listen, Maps, Structs) ist es `R10`, Meldung `` cannot switch over bool `` (bzw. den Typ), für `bool` mit Hinweis `use if`.
- Nach `{` folgt ein Zeilenumbruch, jeder `case` und `default` beginnt eine Zeile; sonst `R3`, Meldung `` `case` is on the line of `switch`, but its cases start on the next line ``.
- **Fall in einer Zeile.** Hinter `:` darf eine einfache Anweisung stehen (R3): `case 0: return 1`, `case Free: print("free")`. Dann ist der Fall fertig; eine weitere Anweisung darunter ist `R3`, Meldung `` `print` follows a `case` that is complete on its line ``, Hinweis `` break the line after the `:` if the case has several lines ``. Ein Fall hat kein `{ }`: `case 3: { print(1) }` ist `R3`, Meldung `` `{` stands behind the `:` of `case`, but a case has no braces ``.
- Ein `case` nennt einen oder mehrere Werte. Mehrere Anweisungen stehen in den folgenden Zeilen bis zum nächsten `case`, `default` oder `}`; sie bilden einen eigenen Block. Es gibt kein Durchfallen; ein `case` ohne Anweisungen tut nichts.
- **Werte über Ganzzahltypen, `rune` und `str`:** Literale oder Namen globaler `const` dieses Typs (bei `rune` `'a'`). Ein Wert anderen Typs ist `R8`, ein unbekannter Name `R4`. Eine Variable, ein Parameter oder eine `const` aus der Funktion ist `R8`, Meldung `` `limit` belongs to this function, but a case compares only with a literal or a const outside of functions ``, Hinweis `compare with == in an if instead`.
- **Werte über einem `enum E`:** nur Varianten, mit oder ohne Typ (`case Free:`, `case Seat.Free:`); das `enum` ist das des `switch`. Ein Name mit großem Anfangsbuchstaben ist in einem Muster immer eine Variante oder `const`, nie ein neuer Name; kennt das `enum` ihn nicht, ist er `R4` (`` `Seat` has no variant `Fre` ``), hat er noch eine Bedeutung, `R4.variant_or_other` (R5). Eine Variante mit kleinem Anfangsbuchstaben ohne Typ ist `R10`, Meldung `` `…` is a variant of `…`, but its type is missing in front of it ``. Ein Literal, ein `const` oder eine Variante eines anderen `enum` ist `R8`. Auch eine `const` dieses `enum` ist keine Variante: `const Seat FREE = Seat.Free` und `case FREE:` ist `R8`, ebenso hinter `ok`, `err` und `some`, Meldung `` `FREE` is a const, but a case over Seat names a variant ``, Hinweis `` `FREE` is this variant: write Free `` mit Fix, wenn ihr Wert eine Variante ohne Werte ist, sonst `compare with == in an if instead`.
- **Bindungen.** `case Rect:` passt auf jede `Rect`, gleich welche Werte sie trägt. Wer Werte braucht, bindet sie in Klammern, für jeden Wert der Variante einen Eintrag in Reihenfolge: einen Namen, oder `_` zum Überspringen: `case Rect(w, _):`. Er beginnt mit einem Kleinbuchstaben; `case Rect(W, _):` ist `R10`, Meldung `` `W` would be a new name here, but a new name in a pattern starts with a lower case letter ``, Hinweis `write w, or _ for a value that is not used`. Der Name hat den Typ des Werts der Variante (R2). Ein Typ davor (`case Shape.Rect(int w, _):`), auch nur vor einem Teil der Namen, ist `R10` am ersten Typ, Meldung `` this pattern gives `…` a type, but `…` already tells it ``, Hinweis das Muster ohne Typen (`case Shape.Rect(w, _):`), mit Fix, je Muster einmal; welcher Typ dort steht, spielt keine Rolle. Falsche Anzahl oder ein falscher Typ in der alten Form ist `R8`, Meldung `` `Shape.Rect` has the values int w, int h ``. Klammern nur aus `_` sind `R10`, Meldung `` this pattern names none of the values of `Shape.Rect`, so it needs no `(_, _)` ``, Hinweis `case Rect:`. Bindungen gibt es nur, wenn der `case` genau einen Wert nennt (`R10`). Heißt eine Bindung wie ein **anderer** Wert derselben Variante, sind die Namen vertauscht: `case Rect(height, width):` bei `Rect(f64 width, f64 height)` ist `R10` am ersten solchen Namen, Meldung `` `height` stands for the value `width` of `Shape.Rect` here, but `height` is another value of it ``, Hinweis `write Rect(width, height), or a name that no other value has`; einen Fix gibt es nicht, denn falsch sein kann der Name oder sein Platz. Jeder andere Name ist frei. Gebundene Namen gelten im Block des `case` und folgen R4.
- Über einem `enum` ist jede Variante behandelt oder es steht ein `default`; sonst `R10` am `switch`, Meldung `switch does not handle ` mit den fehlenden Varianten in Deklarationsreihenfolge, getrennt durch `, ` (`switch does not handle Seat.Taken, Seat.Reserved`), Hinweis `add case Seat.Taken: …, or default:` mit der ersten fehlenden. Über Zahlen, `rune` und `str` ist `default` Pflicht (`R10`). Ein `default`, der nie erreicht wird, weil alle Varianten behandelt sind, ist `R10`.
- `default` steht als letzter Zweig. Ein Wert, der schon in einem früheren `case` steht, ist `R10` mit der Position des ersten.
- **`switch` als Wert.** Wo ein Ausdruck steht (`str s = switch n { … }`, `return switch …`, Argument, `int f(E e): switch e { … }`), gibt der gewählte Fall den Wert: `case 1: "one"`, oder mehrere Zeilen, deren letzte der Wert ist, wie im Zweig eines `if` (R15). Vollständigkeit, Muster und Bindungen gelten unverändert. Stelle, Typ der Fälle und Fälle, die mit `return` enden, folgen R15; ein Fall ohne Wert ist `R15`, Meldung `this case of switch gives no value`, zwei Typen ohne Stelle sind `R8`, Meldung `the cases of switch give int and str`. Am Anfang einer Anweisung ist `switch` immer die Anweisung, in einer Kopfzeile steht der Wert in Klammern wie jedes `{` (R3).
- `break` steht nie direkt in einem `switch` (R11); `continue` und `return` dürfen dort stehen.
- Endet jeder Zweig eines vollständigen `switch` mit `return`, endet auch der `switch` dort (für „`return` auf jedem Weg“).

Teil 2b ergänzt `switch` über `T|E` und `?T` (Beispiele bei R12):

- `switch` geht auch über `T|E` (Muster `ok`, `err`) und `?T` (Muster `some`, `none`). Ein Muster der falschen Art (`case some:` über `T|E`, `case ok:` über `int`) ist `R8`, Meldung `` `some` needs a switch over ?T, found int|AgeErr ``. Über `T|E`, `void|E` und `?T` nennt der Hinweis die Fälle des Typs (`an int|AgeErr has the cases ok(n) and err(e)`, `a void|AgeErr has the cases ok and err(e)`, `a ?int has the cases some(n) and none`; ist `n` oder `e` vergeben, `n2` bzw. `e2`). Je `switch` steht diese Meldung einmal, am ersten falschen Fall, und daneben keine über fehlende Fälle.
- **Muster in Mustern.** Hinter `ok`, `err` und `some` darf statt eines Namens eine Variante des `enum` darin stehen, auch mit ihren Werten: `case err BadLine(line):`, `case some Taken:`, `case err(E.V(x)):`. Auch eine globale `const` darf dort stehen, wenn der Typ darin eine Zahl, `bool`, `rune` oder `str` ist (`case some MAX:`); bei jedem anderen ist sie `R8`, Meldung `` `START` is P, which a case cannot compare ``. Weiter hinein sieht ein Muster nicht. Ein Name mit großem Anfangsbuchstaben, der nichts bedeutet, ist `R4` und gilt danach als gebunden, damit seine Benutzungen nichts melden: `case ok N:` hat den Hinweis `a new name in a pattern starts with a lower case letter: case ok n:`. Vollständig ist der `switch`, wenn jede Variante darin behandelt ist oder ein Fall für den Rest folgt (`case err e:`, `case err:`, `default`); sonst nennt `R10` die fehlenden (`switch does not handle err Seat.Taken`). Ein Fall für den Rest, der nach allen Varianten steht, ist `R10`, Meldung `case err is never reached: every variant of its value has a case already`.
- Ein Name dahinter bindet den Wert: `case ok n:`, `case err e:`, `case some x:`, auch in Klammern (`case ok(n):`); der Name hat den Typ des Werts von `T|E` bzw. `?T`, `_` überspringt; ein Typ davor ist `R10` wie bei Varianten. Ohne Namen passt es auf jeden Wert (`case err:`). `ok` bei `void|E` hat keinen Wert, `none` nie: Klammern dort sind `R10`, Meldung `` `ok` has no value in void|E `` (bzw. `` `none` has no value ``), Hinweis `case ok:` (bzw. `case none:`).
- Vollständig ist ein `switch` über `T|E`, wenn `ok` und `err` behandelt sind, über `?T`, wenn `some` und `none` behandelt sind, sonst steht ein `default`. Sonst `R10` am `switch`, Meldung `switch does not handle none` (bzw. `err`, oder eine Variante darin: `err Seat.Taken`; fehlen beide: `ok, err` bzw. `some, none`), Hinweis `add case none: …, or default:`. Doppelte Muster und ein überflüssiges `default` sind `R10` wie bei `enum`.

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

str classify(int n): switch n {
case 0: "null"
case 1, 2, 3, 4, 5, 6, 7, 8, 9: "einstellig"
default: if n < 0: "negativ" else: "groß"
}

void main() {
	print(area(Rect(3, 4)))
	print(classify(7))
	print(Shape.Square(2))
}
```

Ausgabe: `12`, `einstellig`, `Shape.Square(2)`.

```dif error R10
enum Seat { Free, Taken }

str symbol(Seat s) {
	switch s {
	case Seat.Free:
		return "."
	}
}
```

```
main.dif:4:2: error[R10]: switch does not handle Seat.Taken
  hint: add case Seat.Taken: …, or default:
```

```dif
enum LineErr {
	Empty
	BadLine(str line)
}

int|LineErr parse(str line) {
	if line.is_empty(): return err Empty
	return try line.parse_int() or BadLine(line)
}

void show(str line): switch parse(line) {
case ok n: print(n)
case err BadLine(text): print("bad: {text}")
case err Empty: print("empty")
}

void main() {
	show("12")
	show("x")
	show("")
	print(parse("") == err Empty)
}
```

Ausgabe: `12`, `bad: x`, `empty`, `true`.

```dif error R4
enum Seat { Free, Taken }

const int Taken = 1

void main() {
	Seat s = Taken
	print("{s} {Taken}")
}
```

```
main.dif:6:11: error[R4]: `Taken` is the variant `Seat.Taken` and also the const `Taken`
  hint: write Seat.Taken for the variant, or give the const another name
```

```dif
enum Shape {
	Square(int side)
	Rect(int w, int h)
	Dot
}

int area(Shape s): switch s {
case Square(side): side * side
case Rect(w, h):
	int a = w * h
	a
case Dot: 0
}

void main() {
	print(area(Rect(3, 4)) + area(Dot))
	for int n in [1, 7] {
		str word = switch n {
		case 1: "one"
		default: "many"
		}
		print(word)
	}
	switch area(Square(2)) {
	case 4: print("four")
	default: print("other")
	}
}
```

Ausgabe: `12`, `one`, `many`, `four`.

```dif error R3
void main() {
	switch 3 {
	case 3: print(1)
		print(2)
	default: print(3)
	}
}
```

```
main.dif:4:3: error[R3]: `print` follows a `case` that is complete on its line
  hint: break the line after the `:` if the case has several lines
```

Ein unvollständiger `switch` meldet nur `R10`, nicht zusätzlich das fehlende `return`.

### R11 — Schleifen

**Regel.** Schleifen gibt es in zwei `for`-Formen: `for T x in …` (über eine Liste, auch `range(n)` und `range(a, b)`, `io.lines()`) und `for A a, B b in …` (Index und Element einer Liste, Schlüssel und Wert einer Map), dazu `while cond`. `range(…)` ist ein gewöhnlicher Ausdruck, keine Sonderform der Schleife. `break` und `continue` gehören zur innersten Schleife; `break` steht nie direkt in einem `switch`, weil es dort in C und Go den `switch` verließe.

```ebnf
while_stmt = "while" expr loop_body ;       (* R3 *)
for_stmt   = "for" type IDENT [ "," type IDENT ] "in" expr loop_body ;
```

Teil 1 legt fest:

- `range(n)` ist die Liste `[]int` der Ganzzahlen `0 … n-1`, `range(a, b)` die von `a … b-1`; ist das Ende nicht größer als der Anfang, ist sie leer (§4.1). Eine Schleife darüber ist eine Schleife über eine Liste: eine Variable ist das Element, zwei sind Index und Element; ein anderer Typ als `int` ist `R8` wie bei jeder Liste. Steht `range(…)` direkt als Quelle, baut das Programm keine Liste, sondern zählt; die Grenzen werden einmal vor der Schleife ausgewertet.
- Die Schleifenvariable ist eine neue Variable im Schleifenblock (R4); ändert der Rumpf sie, wirkt das nur bis zum nächsten Durchlauf.
- `break` verlässt die innerste Schleife, `continue` beginnt ihren nächsten Durchlauf. Außerhalb einer Schleife sind beide `R11`.
- `break` direkt in einem `switch` (nicht in einer Schleife darin) ist `R11`, Meldung `` this `break` is directly inside a switch, where every case ends without one ``, Hinweis `` to leave the loop, write `if …: break` before the switch, or return `` (ohne Schleife darum `remove it`). Grund: in C, Java und JavaScript endet jeder Fall mit `break`. Hieße es hier „die Schleife ist zu Ende“, beendete dieselbe Gewohnheit sie ohne eine Meldung; hieße es „der Fall ist zu Ende“, wäre es überflüssig, denn kein Fall fällt in den nächsten durch.
- Die C-Schleife `for (…; …; …)` ist `R11`, Hinweis mit der passenden `range`-Form. `a..b` und `a..=b` als Quelle einer Schleife sind `R11` am ersten Punkt, ID `R11.dot_range`, Hinweis mit `range` und denselben Grenzen: `for int i in 0..3` wird `for int i in range(3)`, `2..=5` wird `range(2, 6)`; ohne `fix`.

Teil 2c legt fest:

- **Quellen.** `for T x in xs` läuft über die Elemente einer Liste in Reihenfolge; `for int i, T x in xs` liefert zusätzlich den Index `i` ab 0 (sein Typ ist `int`); `for K k, V v in m` läuft über die Einträge einer Map in der Reihenfolge der Einfügung (R30); `for str line in try io.lines()` über die Zeilen von stdin, eine Folge von `str|io.Err` (§4.6, „Folgen von Ergebnissen“ unten). Eine Quelle anderen Typs ist `R11` an der Quelle, Meldung `` cannot loop over int ``, Hinweis bei `int`: `for int i in range(n)`, bei `str`: `for rune r in s.runes()`, bei einem Ergebnis oder einer Option mit Liste oder Map die Form mit `try` („Ergebnis mit Liste oder Map“ unten), sonst keiner. Ein `str` ist keine Quelle.
- **Variablen.** Die Typen der Schleifenvariablen sind die der Elemente (bei `m` Schlüssel und Wert); ein anderer ist `R8`, Meldung `` expected str, found int `` an der Variablen. Die Form passt zur Quelle: eine Map mit einer Variablen ist `R11`, Meldung `` `…` is a map, but this loop has only one variable for key and value ``, Hinweis `for str k, int v in counts` (mit den Typen und dem Namen der Quelle); `for int i, T x in m` ist `R8` wie oben. Die Variablen sind Kopien (R5); ihre Änderung wirkt nur bis zum nächsten Durchlauf.
- **Schnappschuss.** Die Quelle wird einmal vor der Schleife ausgewertet und als Wert festgehalten (R5, Teil 2c). Schreibt der Rumpf in `xs` oder `m`, sieht diese Schleife davon nichts; `for int x in xs { xs.push(x) }` endet. **Ausgenommen ist `io.lines()`:** stdin ist ein Strom, kein Wert; die Schleife liest bei jedem Durchlauf die nächste Zeile (§4.6). Der Index von `for int i, T x in …` zählt auch dort die Elemente ab 0; `for int i, str line in try io.lines()` ist erlaubt.
- `io.lines()` steht nur als Quelle einer `for`-Schleife. Beispiele bei R30.
- **Folgen von Ergebnissen.** Hat eine Quelle Elemente vom Typ `T|E` oder `?T` (eine Liste `[](int|E)`, `io.lines()`, später weitere), entpackt `for T x in try xs` jedes Element wie `try` (R12): `x` ist das `T`; ist ein Element ein Fehler, kehrt die Funktion sofort mit ihm zurück. `try` steht in der Schleifenform wie überall in `expr`, die Grammatik `for_stmt` bleibt; `or` ist erlaubt (`for int n in try rs or E.V(…)`). Ohne `try` ist die Schleifenvariable ein `T|E` (`for int|E r in rs`); `for int n in rs` mit solchen Elementen ist `R8`, Meldung `` expected int, found int|ParseErr `` an der Variablen, Hinweis `for int n in try rs`; hat die Funktion einen anderen Fehlertyp, endet er auf `or …`; ist `try` dort nicht erlaubt (`void main()`), packt der Rumpf aus: `for int|ParseErr n in rs, and in its body n ?? … or switch n`. Beispiele und Fehler in „R11, Teil 2c“ unten, Regeln für den Fehlertyp in R12.
- **Ergebnis mit Liste oder Map.** Enthält der Wert hinter `try` die Liste oder Map (`[]T|E`, `?[]T`, `map[K]V|E`, `?map[K]V`), packt `try` ihn **einmal vor der Schleife** aus, und sie läuft über den Inhalt: `for str name in try fs.list(dir)`, `for int i, T x in try f()`, `for K k, V v in try m()`. Ist er ein Fehler oder `none`, kehrt die Funktion zurück, ohne dass der Rumpf läuft. Der Typ hinter `try` entscheidet also: eine Liste von `T|E` oder `?T` wird Element für Element ausgepackt, ein Ergebnis oder eine Option einmal. Ein `try` packt genau eine Schicht aus: bei `[](T|E)|E2` ist `x` ein `T|E`; `for T x in try (try f())` packt beide aus. Meldungen nennen den ausgepackten Typ (`` cannot loop over int `` bei einem `int|E`). Ohne `try` ist eine solche Quelle `R11`, Meldung `` cannot loop over []str|io.Err ``, Hinweis `for str name in try fs.list(dir)` mit den Typen des Inhalts und den Namen der Variablen; hat die Funktion einen anderen Fehlertyp, endet er auf `or …`; ist `try` dort nicht erlaubt, ist er `for str name in fs.list(dir) ?? []`, bei einer Map `for K k, V v in (m() ?? {})`.


```dif snippet
for int i in range(1, 4) {
	if i == 2: continue
	print(i)
}
```

```dif error R11
void main() {
	for (int i = 0; i < 3; i += 1) {
		print(i)
	}
}
```

```
main.dif:2:2: error[R11]: `for (…)` is the loop of C: `for` goes through a range or a list
  hint: for int i in range(3)
```

### R11, Teil 2c — Schleifen über Ergebnisse

```dif
enum ParseErr { Bad(str s) }

int|ParseErr parse(str s): switch s.parse_int() {
case some n: n
case none: err Bad(s)
}

int|ParseErr total([]str parts) {
	[](int|ParseErr) rs = []
	for str p in parts: rs.push(parse(p))
	int sum = 0
	for int n in try rs: sum += n
	return sum
}

void main() {
	print(total(["1", "2", "3"]))
	print(total(["1", "x", "3"]))
}
```

Ausgabe: `ok(6)`, `err(ParseErr.Bad("x"))`.

```dif error R8
enum ParseErr { Bad }

void main() {
	[](int|ParseErr) rs = []
	for int n in rs {
		print(n)
	}
}
```

```
main.dif:5:10: error[R8]: expected int, found int|ParseErr
  hint: for int|ParseErr n in rs, and in its body n ?? … or switch n
```

```dif
enum LoadErr { Missing(str name) }

[]str|LoadErr lines(str name) {
	if name == "": return err Missing(name)
	return ["{name} 1", "{name} 2"]
}

map[str]int|LoadErr sizes(str name): {name: try size(name)}

int|LoadErr size(str name) {
	int sum = 0
	for int i, str line in try lines(name): sum += i + line.len()
	return sum
}

int|LoadErr total([]str names) {
	int sum = 0
	for str name in names {
		for str _file, int count in try sizes(name): sum += count
	}
	return sum
}

void main() {
	print(total(["a", "bc"]))
	print(total(["a", ""]))
}
```

Ausgabe: `ok(16)`, `err(LoadErr.Missing(""))`.

```dif error R11
[]str|str lines(): ["a", "b"]

void|str main() {
	for str line in lines(): print(line)
}
```

```
main.dif:4:18: error[R11]: cannot loop over []str|str
  hint: for str line in try lines()
```

### R12 — Scheitern steht im Typ

**Regel.** Kann eine Funktion scheitern, steht es im Rückgabetyp: `T|E` heißt Wert oder `err(e)`, `?T` heißt Wert oder `none`. Erfolg gibt man einfach zurück. `try x` reicht einen Fehler gleichen Typs weiter; `try x or E.V(…)` übersetzt ihn vorher in einen eigenen, `try x or E.V` legt ihn dabei unverändert in die Variante `E.V`. Wer mit dem Fehler mehr tun will, schreibt `switch` (R10).

```ebnf
err_val  = "err" unary ;                    (* auch err(expr) *)
try_or   = "or" postfix ;   (* Wert vom Fehlertyp der Funktion oder F.V *)
```

**Grammatik:** `type` (R2), `try_expr`, `none` und `??` (§2), `err_val` und `try_or` hier, die Muster `ok`, `err`, `some`, `none` in R10.

Teil 2b legt fest:

- **Typen.** `?T` ist ein `T` oder `none`; `T|E` ist ein `T` oder ein Fehler `E`; `void|E` ist „nichts oder ein Fehler“. `E` ist ein beliebiger Typ (`enum`, `struct`, `str`, …) ohne Sonderregel; ausgegeben wird er in der Textform von R28. In Typen bindet `|E` am schwächsten: `?int|E` ist `(?int)|E`. `[]int|E` ist `([]int)|E`. Weiter verschachtelt (`??int`, `int|A|B`) ist `S1`, Hinweis `a type has at most one ? and one |E`; ein `?` vor einem `?` ist also nie zu schreiben, auch nicht in Klammern (`?(?int)`). Die Grenze gilt nur für das Geschriebene: über einen Typparameter (`?T` mit `T` gleich `?int`) entstehen auch `??int`, `(int|str)|str` und jeder Fehlertyp; sie verhalten sich wie jeder andere Typ, so wie `xs.first()` auf `[]?int` ein `??int` gibt. Die Grenze gilt für jeden `type` einzeln: der Elementtyp einer Liste oder einer Map ist ein eigener Typ (R2, Teil 2c), darum sind `?[]?int` (optionale Liste optionaler Zahlen, kein verschachteltes Optional) und `[](int|E)|F` gültig. Klammern um einen Elementtyp sind nur für ein `|E` (`[](int|E)`, denn `[]int|E` ist „Liste oder Fehler“) und für einen Funktionstyp (`[](int(int))`, `?(int(int))`) nötig; `[](?int)` ist dasselbe wie `[]?int`, und `dif fmt` entfernt die Klammern (§0). `?void` ist `R12`, Meldung `?void has no value that could be missing`, Hinweis `use void|E`. `void|E` steht wie `void` nur als Rückgabetyp; sonst darf `?T` und `T|E` überall stehen, wo ein Typ steht (Variablen, Parameter, Felder).
- **`|` im Typ und in der Rechnung.** `dif fmt` schreibt `int|E` ohne und `a | b` mit Leerzeichen; die Bedeutung hängt nicht daran. Am Anfang einer Anweisung ist `a|b x` eine Deklaration, weil hinter dem Typ ein Name folgt, und `a | b` ohne Namen eine Rechnung (`S4`). In eckigen Klammern entscheidet der Name davor: hinter einer generischen Funktion oder einem generischen Typ stehen Typen (`Box[int|E]`), sonst ein Index (`xs[a | b]`). Wo ein Wert steht, ist `A|B() {` nur ein Typ, wenn `A` oder `B` der Name eines Typs ist.
- **Altes Zeichen.** `int!E` war die Schreibweise bis 0.3. Sie ist `R12.error_sign` am Zeichen, Meldung `` a type with an error is written `int|E`, not `int!E` ``, Hinweis `int|E`, ein Fehler je Typ. Der Fix tauscht nur die Zeichen. `int||E` in einem Typ ist derselbe Fehler. `!` heißt nur „nicht“.
- **Erfolg.** Ein `T` passt dort, wo `?T` oder `T|E` erwartet wird (R31): bei `return`, Initialisierung, Zuweisung und Argument; als Operand von `==` ebenso (R28). Eine `void|E`-Funktion endet mit `return` oder am Ende ihres Rumpfs und ist damit erfolgreich; jede andere braucht auf jedem Weg ein `return` mit Wert (R8).
- **`none`** ist der leere Wert von `?T`, **`err(e)`** der Fehlerwert von `T|E`; `e` hat den Typ `E` (sonst `R8`). `none` und `err(e)` nehmen ihren Typ von ihrer **Stelle** (R8; bei `==` und `!=` ist der andere Operand die Stelle, `r == err(E.X)` und `x == none` sind also gültig; in einem Zweig eines `if` ist es die Stelle des `if`, R15). Dieselbe Regel gibt generischen Werten ihre Typparameter (R27, „Typ aus der Stelle“).
- **`err x` ohne Klammern** bindet wie `try`: es nimmt den Wert direkt dahinter, mit seinen Aufrufen, Indizes und Feldern (`return err E.Odd(n)`, `r == err xs[0]`). Mit einem `+` oder `<` dahinter könnte kein solcher Wert rechnen; es fehlen Klammern: `return err n + 1` ist `S2` am Wort, Meldung `` `err` takes only `n` here, not `n + 1` ``, Hinweis und Fix `err (n + 1)`. `==`, `!=`, `&&`, `||` und `??` dahinter gehören nicht zum Wert.
- **Falsche Stelle.** Ein Wert, der an seiner Stelle nicht passt, ist `R8` wie jeder andere: `int n = none` mit der Meldung `` expected int, found none `` (bei `err(…)` ebenso `found err(…)`), Hinweis bei einer Deklaration `declare it as ?int n` (bei `err(e)` `int|AgeErr n`, mit dem Typ von `e`). Nur wenn gar keine Stelle da ist (`none == none`, `print(none)`), ist es `R12`, Meldung `` `none` has no type here: it needs a place of type ?T `` bzw. `` `err(…)` has no type here: it needs a place of type T|E ``, Hinweis mit einem Beispiel; ohne Rückgabewert der Funktion `` `none` is returned, but this function returns nothing ``. Die Hinweise zu `none` und `err(e)`; `F` ist `` `name` `` (bei Methoden `` `Typ.name` ``) oder `the literal`, `E` der Typ von `e`:

  | Stelle | Wert | Hinweis |
  |---|---|---|
  | `return` bei `?T` | `err(e)` | `return none, or change the return type of F to T\|E` |
  | `return` bei `T` | `err(e)` | `change the return type of F to T\|E` |
  | `return` bei `T` | `none` | `change the return type of F to ?T` |
  | `return` bei `T\|E` | `none` | `return err(…) with a E, or change the return type of F to ?T` |
  | `return` bei `void\|E` | `none` | `return err(…) with a E, or write return without a value` |
  | `return` bei `void` | `err(e)` | nur `R12.err_place`: `change the return type of F to void\|E` |
  | `return` bei `void` | `none` | nur `R12.none_place`: `write return without a value` |
  | `?T x = …` | `err(e)` | `write none, or declare it as T\|E x` |
  | `T\|F x = …` | `none` | `declare it as ?T x` |
  | sonstige Stelle `?T` (Argument, Feld, Element, Zuweisung) | `err(e)` | `write none; a ?T holds no error` |
  | jede Stelle `?T` (auch `return` und Deklaration) | `x` vom Typ `T\|E` oder `?T\|E` | `a value may be missing: …` mit den Formen aus „Fehlt der Wert“ (`try x` oder `try x or …`, wo gültig, `x ?? …`, `switch`) |
  | anderer Operand von `==`, `!=` ist `T\|E` | `none` | `use switch: an int\|str has the cases ok(n) and err(e)` |

  Ein Funktionsliteral nennt seinen Rückgabetyp nie (R26), darum steht für es der Typ an seiner Stelle: als Wert einer Variable `` declare `f` as ?int(int) f ``, im `map` für eine Variable `` declare `xs` as []?int xs ``, im `map` ohne Typ an der Stelle `put the list into a variable with its type: []?int list = …`. Liegt der Typ der Stelle woanders fest (Parameter, Feld), nennt der Hinweis nur den Wert: `the place of the literal asks for int: return an int`. Ein geänderter Rückgabetyp passt zu allen `return` des Rumpfs (der Funktion oder des innersten Literals): gibt der Rumpf auch `none` zurück, nennt der Hinweis zu `err(e)` `?T|E` statt `T|E`; gibt er auch `err(e)` zurück, nennt der Hinweis zu `none` `?T|E` statt `?T` (bei `T` und `T|E`). Ebenso passt der Typ in `declare it as …` zu allen Zweigen eines `if` (R15): `int n = if c { none } else { err(e) }` nennt an beiden Zweigen `?int|E n`. Bei zwei verschiedenen Fehlertypen nennt kein Hinweis einen davon. Vor einem Vokal steht `an` (`an int`, `an AgeErr`). Meldungen und Hinweise schreiben einen Typ so, wie er zu schreiben ist: hinter `?` und in `[]` und `map[…]` stehen ein Funktionstyp und ein `T|E` in Klammern (`?(int(int))`, `?(int|str)`). Ein Funktionstyp hat kein `|E`. Ist `T` selbst ein `U|F` (`?(int|str)`), steht statt `T|E` dieser Typ `U|F`, wenn `E` gleich `F` ist; sonst entfällt der Teil (`?(int|str) a = err("a")`: `write none, or declare it as int|str a`). Der Teil mit `T|E` entfällt, wenn `E` unbekannt ist oder nicht hinter `|` stehen kann (`?U`, `U|F`, Funktionstyp, `void`) oder `T` ein Funktionstyp ist; für `main` wird nur ein Rückgabetyp `void|E` vorgeschlagen. Der andere Operand von `==` und `!=` bekommt keinen dieser Hinweise außer dem zu `none` neben einem `T|E` (bei `void|E` keinen, neben `?T|E` ist `none` gültig), `return err(…)` in einem `test` auch nicht. Passt an einer `?T`-Stelle auch das `T` des `T|E` nicht (`?str` für `int|str`, jede Stelle für `void|E`), gibt es keinen Hinweis. Vergleichen `==` oder `!=` ein `??T` (über `typedef` oder Typparameter) mit einem `?T`, gilt R28: gleich, wenn außen ein Wert steht und er gleich ist. Keiner hat einen Fix.
- **`some x` ist nur ein Muster** (`case some n:`, R10). Als Wert ist es `R12`, ID `R12.some_value`, Meldung `` `some 3` is used as a value, but `some` works only in a case of a switch ``: wo ein `?T` verlangt ist, steht der Wert allein (R31), und `x == 3` vergleicht ihn (R28). Der Hinweis nennt die Zeile ohne das Wort, `write the value itself: print(x == 3)`, und hat einen Fix, wenn der Wert allein an dieser Stelle dasselbe ist: in einer Deklaration, einer Zuweisung, einem Argument (auch für einen Parameter `?T` eines generischen Aufrufs), einem `return`, einem Feld, einem Element, dem Wert einer Variante, hinter `??`, `or` und `err`, in einem Zweig an einer solchen Stelle und als Operand von `==` und `!=`. Steht ein Kommentar oder ein Zeilenumbruch in den Klammern, nimmt der Fix nur das Wort weg. Keinen Fix hat es, wo nichts anderes den Typ nennt (`print(some 3)`, `xs.map(int x: some x)` ohne Stelle, ein Argument für `T`): Hinweis `declare a variable with the type first and use it here: ?int n = 3` (`n` ist ein freier Name). Eine Rechnung aus ganzen Zahlen an einer Stelle mit `f64` (`?f64 h = some(1 / 2)`) rechnet ohne `some` in `f64`; der Hinweis sagt das (`write the value itself, which calculates as f64: ?f64 h = 1 / 2`), einen Fix gibt es nicht. Gemeldet wird es nur in einem Programm ohne andere Fehler. `some(x)` mit `x` vom Typ `?int` ist `R12`, Meldung `` `some` needs a plain value, found ?int ``, Hinweis `use x directly`.
- **Kanonisch** ist `err x` ohne Klammern.
- **`ok(x)`** gibt es nur als Muster in `switch`; als Ausdruck ist es `R12`, Meldung `` `ok(…)` is used as a value, but `ok` works only in a case of a switch ``, Hinweis die Zeile mit dem Wert allein: `write the value itself: return 1`, in einer Deklaration `write the value itself: int|str r = 4`. Als Operand von `==` oder `!=` ebenso: `write the value itself: print(r == 3)`.
- `void` steht auch in `int|void` nur als Rückgabetyp (R2); `?T|E` mit `?T` als Wert ist erlaubt.
- **`try x`** hat den Typ `T`, wenn `x` ein `T|E` oder `?T` ist, und gilt nur in Funktionen und `test`-Blöcken (R18). Ist `x` ein Fehler oder `none`, kehrt die Funktion sofort mit genau diesem Fehler bzw. `none` zurück (vorher laufen die `defer` der offenen Blöcke, R23); sonst rechnet der Ausdruck mit dem Wert weiter. `try` bindet wie ein Vorzeichen (§2): `try f(a) + try f(b)` ist `(try f(a)) + (try f(b))`. Als Anweisung steht `try f()` für den Aufruf `f()` (R3); der Wert `T` zählt für R13 wie das Ergebnis eines Aufrufs. Steht `try x` an einer Stelle `U`, leitet ein generischer Aufruf `x` seine Typparameter ab wie in `U|E y = x` bzw. `?U y = x` (R27): `[]User us = try decode(s)`; über den Fehlertyp sagt die Stelle nichts. Ein Vorzeichen steht vor `try`, nicht dahinter: `try -x` (ebenso `~`, `!`) ist `S1`, Meldung `` expected an expression, found `-` ``, Hinweis `the sign goes before try: -try x`, mit Fix.

  | `x` | Funktion gibt | `try x` | `try x or e` |
  |---|---|---|---|
  | `T\|E` | `U\|E` | gibt `E` weiter | `e` hat Typ `E` |
  | `T\|E` | `U\|F` | `R12` | `e` hat Typ `F` |
  | `?T` | `?U` | gibt `none` weiter | `R12` |
  | `?T` | `U\|F` | `R12` | `e` hat Typ `F` |
  | `T\|E`, `?T` | `?U` bei `T\|E`, sonst ohne Fehler (`int`, `void`, …) | `R12` | `R12` |

- Die Meldungen von `try`, jeweils an `try` bzw. `or`:
  - Funktion kann nicht scheitern: `` `try` hands a failure to the caller, but this function returns … ``, Hinweis `change the return type to int|E, or use ?? or switch` (mit dem `T` der Funktion, `?int` bei `?T`; ohne Hinweis außerhalb einer Funktion). `T` steht wie zu schreiben (`?(int(int))`, `?(int|str)`); lässt sich `T|E` nicht schreiben, ist der Hinweis `use ?? or switch`.
  - falsche Form oder falscher Fehlertyp: `` `try` gives AgeErr, but the function returns int|FormErr `` (statt `AgeErr` steht `none` bei `?T`), ein Hinweis, der das `or` nennt (unten); bei einer Funktion `?U` stattdessen `handle the error with ?? or switch`.
  - Der Hinweis schreibt den `try` so, wie er dasteht (über mehrere Zeilen `try …`). Beim Fehlertyp `enum` nennt er eine Variante mit genau einem Wert vom Typ der Ursache (`or F.V`), sonst eine ohne Werte: `translate it with try check(n) or FormErr.Wrapped`. Passen mehrere, ist die erste der Deklaration ein Beispiel: `translate it with a variant of FormErr that fits, for example try check(n) or FormErr.Young`. Passt keine, nennt er die Zeile für das `enum` (`Cause(E cause)`, bei `?T` `Missing`, belegte Namen mit Ziffer): `` `FormErr` has no variant for it: add `Cause(AgeErr cause)` to enum FormErr, then try check(n) or FormErr.Cause ``; bei einem `enum` einer anderen Datei `` `m.E` has no variant for it: add one where it is declared ``, bei einem der Standardbibliothek `` `io.Err` has no variant for it: return an error type of your own ``. Beim Fehlertyp `str`: `translate it with try check(n) or "what went wrong"`; bei jedem anderen `translate it with a value of Fail: try check(n) or …`.
  - `x` kann nicht scheitern: `` `try` needs a result of type T|E or ?T, found int ``, Hinweis `remove try`.
  - `or` in einer Funktion, die kein `U|F` liefert: `` `or` changes the error for the caller, but this function returns …, without an error `` (in einem Test: `` but a test has none ``), Hinweis `remove the or part, or return int|F` (bei einer Funktion `?(U|G)`: `remove the or part, or return U|G`; bei `?` vor einem Funktionstyp nur `remove the or part`).
  - `or` ohne `try` ist `S1`, Meldung `` unexpected `or` after `)` ``, Hinweis `or belongs to try: write try before the call that can fail`.
- **`try x or e`:** `e` wird nur ausgewertet, wenn `x` scheitert; es ersetzt den ursprünglichen Fehler (er ist danach nicht mehr erreichbar). Für `?T` ersetzt es `none`. Hat `e` nicht den Fehlertyp der Funktion, ist es `R8`. `or` gehört zum unmittelbar davorstehenden `try` und umfasst genau einen `postfix`-Ausdruck: `try f() or E.V(1) + 2` ist `(try f() or E.V(1)) + 2`.
- **`or F.V`.** Der Ausdruck hinter `or` hat eine von zwei Formen, nach seinem Typ: ein Wert vom Fehlertyp `F` der Funktion (wie bei `or e`), oder ein Varianten-Konstruktor `F.V` ohne Klammern (R26), dessen **genau eine** Nutzlast den Fehlertyp von `x` hat: bei `try io.read_file(path) or AppErr.Io` wandert die Ursache unverändert in die Variante. Hat `V` eine andere Nutzlast, ist es `R8` am Konstruktor, Meldung `` `AppErr.Msg` holds str, but the cause is ParseErr ``; hat `V` mehrere, `` `AppErr.Two` has 2 values, but the cause is one ``; Hinweis jeweils `handle the error with switch: case ok(…): … case err(…): …`. Eine Variante ohne Nutzlast ist ein gewöhnlicher Wert. Für `?T` gibt es die Form `F.V` nicht (`F.V` mit Nutzlast ist dort `R8`, Meldung `` `F.V` needs its values: F.V(…) ``).
- **Die entfallene Form `or err(E e): w`** ist `R12` am `err`, Meldung `` `or err(…): …` does not exist ``. Steht als `w` genau `F.V(e)`, ein Varianten-Konstruktor mit dem gebundenen Namen als einzigem Argument, ist der Hinweis `or F.V` und `dif fix` ersetzt `err(E e): F.V(e)` durch `F.V`; ob die Variante passt, prüft danach die Regel oben. Sonst, auch bei einer Methode oder Funktion, die die Ursache nimmt (`w.make(e)`, `wrap(e)`), ist der Hinweis `handle the error with switch: case ok(…): … case err(…): …`, ohne Fix. Der Checker meldet die Form (der Fix braucht die Typen); `w` wird nicht weiter geprüft. Ob hinter `or` diese Form oder ein Wert `err(x)` steht, entscheidet das `:` hinter der schließenden Klammer.
- **`a ?? b`** ist `a`, wenn `a` einen Wert hat, sonst `b`; `a` ist ein `?T` oder `T|E`, `b` und das Ergebnis sind `T`. `b` wird nur ausgewertet, wenn es gebraucht wird. `??` bindet am schwächsten und ist rechtsassoziativ: `a ?? b ?? c` ist `a ?? (b ?? c)`. Ist `a` weder `?T` noch `T|E`, ist es `R12` am `??`, Meldung `` `??` needs a ?T or T|E on the left, found int ``, Hinweis `remove the ?? and its default`. Ein `b` anderen Typs ist `R8`. Ein generischer Aufruf als `a` bekommt die Stelle von `a ?? b` wie hinter `try` (`[]User us = decode(s) ?? []`); ob er ein `?T` oder `T|E` gibt, sagt seine Signatur, und `b` legt für ihn nichts fest.
- **`try` an einer Schleife.** `for T x in try xs` (R11) wendet `try` auf jedes Element einer Folge von Ergebnissen an (Liste `[](T|E)` oder `[](?T)`, `io.lines()`): `x` hat den Typ `T`, ein Element, das ein Fehler oder `none` ist, beendet die Schleife und kehrt aus der Funktion zurück, genau wie `try` an einem Einzelwert. Für Fehlertyp der Funktion, `or` und die Tabelle oben gilt jeweils das Element als `x`; alle Meldungen von `try` stehen unverändert an dem `try` vor der Quelle. Ist die Quelle selbst ein `T|E` oder `?T`, gilt `try` ihr und nicht den Elementen: es wird einmal vor der Schleife ausgewertet (R11, „Ergebnis mit Liste oder Map“). Jede andere Quelle ist `R12`, Meldung `` `try` needs a result of type T|E or ?T, found []int ``, Hinweis `remove try`. Eine Schleife mit `try` darf nur in einer Funktion oder einem `test`-Block stehen (wie `try`).
- **`void|E main()`** ist neben `void main()` erlaubt; `E` ist jeder Typ; jede andere Form von `main` der Startdatei ist bei `dif run`/`dif build` `R1`, Meldung `` `main` returns …, but must return void or void|E ``. Kommt ein Fehler aus `main` heraus, schreibt das Programm `error: ` und den Text des Fehlers mit einem Zeilenumbruch auf stderr und endet mit Exit-Code 1; was vorher auf stdout stand, bleibt erhalten. Hat `E` eine Methode `str E.text()`, ist der Text ihr Ergebnis, sonst die Textform (R28; ein `str` unverändert, wie bei `print`). Einen Fehler gibt `main` an die Umgebung, ein Panic (R14) endet mit Exit-Code 2.
- **`str E.text()`** ist eine gewöhnliche Methode (R7), die auch das Programm selbst aufrufen kann; nur das Ende von `main` ruft sie von sich aus auf. Es zählt genau diese Form: ohne Parameter, ohne `mut self`, Ergebnis `str`. Eine Methode `text` mit anderer Signatur bleibt ohne Meldung eine Methode wie jede andere, und am Ende steht die Textform. Eine Methode gehört zu ihrem Typ (R16), darum gilt sie auch für den Typ eines Moduls und für einen generischen Typ. `io.Err` (§4.6), `process.Err` (§4.6e), `json.Err` (§4.6f) und `http.Err` (§4.6j) haben sie. Enthält ein Fehler einen anderen, ruft seine Methode dessen `text()` selbst auf; ohne eigene Methode bleibt die ganze Textform, denn der Compiler kennt keinen Satz dafür, ohne zu raten. Bricht `text()` ab, gilt der gewöhnliche Abbruch.
- **Warum nur dort.** Die Zeile am Ende von `main` liest meist jemand, der das Programm benutzt und nicht schreibt; er braucht einen Satz. `print`, `"{err}"`, `assert` und ein Test, der mit dem Fehler endet, zeigen weiter die Textform: wer einen Fehler sucht, braucht die Variante und ihre Werte, und die Textform bleibt so für jeden Typ dieselbe Regel.
- **Ganz oder gar nicht.** `try` und `return err` machen nichts rückgängig: Hat eine Funktion ihren `mut`-Parameter schon zum Teil geändert, bleibt das so. Wer das nicht will, kopiert den Wert vor der ersten Änderung und setzt ihn bei einem Fehler zurück. Die Kopie kostet wenig: Listen und Maps teilen ihren Inhalt bis zur ersten Änderung (R5).
- `switch` über `T|E` und `?T` steht in R10, Verwendungspflicht in R13, Gleichheit und Textform in R28.

```dif
struct Stock {
	map[str]int count
}

enum Err {
	Missing(str name)
}

void|Err take(mut Stock stock, str name) {
	int there = stock.count[name] ?? 0
	if there == 0: return err Missing(name)
	stock.count[name] = there - 1
}

// Takes all of `names`, or none of them.
void|Err take_all(mut Stock stock, []str names) {
	Stock before = stock
	for str name in names {
		switch take(mut stock, name) {
		case ok:
		case err e:
			stock = before
			return err e
		}
	}
}

void main() {
	Stock stock = Stock{count: {"cup": 1, "tea": 1}}
	print(take_all(mut stock, ["tea", "cake"]))
	print(stock)
	print(take_all(mut stock, ["tea", "cup"]))
	print(stock)
}
```

Ausgabe: `err(Err.Missing("cake"))`, `Stock{count: {"cup": 1, "tea": 1}}`, `ok`, `Stock{count: {"cup": 0, "tea": 0}}`

```dif
enum AgeErr {
	Negative
	TooOld(int n)
}

enum FormErr {
	BadAge(int n)
}

int|AgeErr check_age(int n) {
	if n < 0: return err Negative
	if n > 150: return err TooOld(n)
	return n
}

?int half(int n) {
	if n % 2 != 0: return none
	return n / 2
}

int|AgeErr double_age(int n): try check_age(n) * 2

int|FormErr form_age(int n) {
	int a = try check_age(n) or BadAge(n)
	return a
}

void main() {
	print(check_age(30) ?? 0)
	print(check_age(-1) ?? 0)
	print(half(7) ?? half(8) ?? -1)
	print(half(8))
	print(half(7))
	print(check_age(-1))
	switch double_age(200) {
	case ok n: print("ok {n}")
	case err e: print("error {e}")
	}
	switch form_age(200) {
	case ok a: print("age {a}")
	case err e: print("form error {e}")
	}
}
```

Ausgabe: `30`, `0`, `4`, `some(4)`, `none`, `err(AgeErr.Negative)`, `error AgeErr.TooOld(200)`, `form error FormErr.BadAge(200)`.

```dif error S2
?int after(int n) {
	return some n + 1
}

void main() {
	print(after(1))
}
```

```
main.dif:2:9: error[S2]: `some` takes only `n` here, not `n + 1`
  hint: write some (n + 1)
```

Die Ursache in eine Variante legen (`or F.V`):

```dif
use std.io

enum ParseErr {
	Empty
	NotANumber(str text)
}

enum AppErr {
	BadAmount(ParseErr cause)
	Io(io.Err cause)
}

int|ParseErr parse_amount(str raw) {
	if raw.is_empty(): return err Empty
	int n = raw.parse_int() ?? -1
	if n < 0: return err NotANumber(raw)
	return n
}

int|AppErr order(str raw) {
	int n = try parse_amount(raw) or BadAmount
	return n * 10
}

str|AppErr load(str path) {
	str text = try io.read_file(path) or Io
	return text
}

void main() {
	print(order("12"))
	print(order(""))
	print(order("abc"))
	print(load("no/such/file.txt"))
}
```

Ausgabe: `ok(120)`, `err(AppErr.BadAmount(ParseErr.Empty))`, `err(AppErr.BadAmount(ParseErr.NotANumber("abc")))`, `err(AppErr.Io(Err.NotFound("no/such/file.txt")))`.

Ein Fehler aus `main`:

```dif fails "HallErr.NoSeat(7)"
enum HallErr {
	NoSeat(int n)
}

void|HallErr book(int n) {
	if n > 5: return err NoSeat(n)
	print("booked {n}")
}

void|HallErr main() {
	try book(3)
	try book(7)
	print("not reached")
}
```

Ausgabe: `booked 3` auf stdout; auf stderr `error: HallErr.NoSeat(7)`; Exit-Code 1.

```dif fails "seat 7 is taken"
enum HallErr {
	NoSeat(int n)
}

str HallErr.text(): switch self {
case NoSeat(n): "seat {n} is taken"
}

void|HallErr main(): err NoSeat(7)
```

```dif error R12
enum E { Bad }

int|E parse(int n) {
	return n
}

int twice(int n) {
	return try parse(n) * 2
}
```

```
main.dif:8:9: error[R12]: `try` hands a failure to the caller, but this function returns int
  hint: change the return type to int|E, or use ?? or switch
```

```dif error R12
enum AgeErr { Negative }
enum FormErr { BadAge }

int|AgeErr check(int n) {
	return n
}

int|FormErr form(int n) {
	return try check(n)
}
```

```
main.dif:9:9: error[R12]: `try` gives AgeErr, but the function returns int|FormErr
  hint: translate it with try check(n) or FormErr.BadAge
```

```dif error R8
enum AppErr {
	Msg(str text)
}

enum ParseErr {
	Empty
}

int|ParseErr parse(str raw) {
	return 1
}

int|AppErr order(str raw) {
	return try parse(raw) or AppErr.Msg
}
```

```
main.dif:14:27: error[R8]: `AppErr.Msg` holds str, but the cause is ParseErr
  hint: handle the error with switch: case ok(…): … case err(…): …
```

```dif error R12
enum AppErr {
	Msg(str text)
}

enum ParseErr {
	Empty
}

int|ParseErr parse(str raw) {
	return 1
}

int|AppErr order(str raw) {
	return try parse(raw) or err(ParseErr e): AppErr.Msg("{e}")
}
```

```
main.dif:14:27: error[R12]: `or err(…): …` does not exist
  hint: handle the error with switch: case ok(…): … case err(…): …
```


```dif error R12
void main() {
	int n = 3
	print(n ?? 0)
}
```

```
main.dif:3:10: error[R12]: `??` needs a ?T or T|E on the left, found int
  hint: remove the ?? and its default
```

```dif error R8
void main() {
	int n = none
	print(n)
}
```

```
main.dif:2:10: error[R8]: expected int, found none
  hint: declare it as ?int n
```

```dif error R12
enum E { Bad }

int|E get() {
	return ok(1)
}
```

```
main.dif:4:9: error[R12]: `ok(1)` is used as a value, but `ok` works only in a case of a switch
  hint: write the value itself: return 1
```

Beispiele zu R8, R10 und R13 in Teil 2b:

```dif error R8
void main() {
	?int x = 4
	print(x == "4")
}
```

```
main.dif:3:10: error[R8]: cannot apply `==` to ?int and str
```

Weitere Beispiele:

```dif error R10
?int half(int n) {
	if n % 2 != 0 {
		return none
	}
	return n / 2
}

void main() {
	switch half(8) {
	case some(h):
		print(h)
	}
}
```

```
main.dif:9:2: error[R10]: switch does not handle none
  hint: add case none: …, or default:
```

```dif error R10
enum E { Bad }

int|E get() {
	return 1
}

void main() {
	switch get() {
	case ok(str s):
		print(s)
	case err(e):
		print(e)
	}
}
```

```
main.dif:9:10: error[R10]: this pattern gives `s` a type, but `ok` already tells it
  hint: case ok(s):
```

```dif error R13
enum HallErr { Full }

void|HallErr book(int n) {
	if n > 5 {
		return err(HallErr.Full)
	}
	print("booked {n}")
}

void main() {
	book(3)
}
```

```
main.dif:11:2: error[R13]: result of `book(3)` is never used
  hint: use it with try, ?? or switch, or discard it explicitly with `_ = book(3)`
```

### R13 — Jeder Aufruf hat eine Wirkung

**Regel.** Ein Ergebnis vom Typ `T|E` oder `?T` wird immer verwendet: `try`, `??`, `switch` oder bewusst `_ =`. Jeder andere Aufruf braucht eine Wirkung: sein Ergebnis wird verwendet, oder er ändert etwas (`mut`, `self`), macht Ein-/Ausgabe oder ruft C. Ein Aufruf ohne Wirkung ist ein Fehler.

**Grammatik:** `call_stmt` und `discard` aus R3.

Teil 1 und Teil 2a legen fest:

- Ein Aufruf als Anweisung, dessen Ergebnis nicht `void` ist, ist `R13`, Hinweis `use it, or discard it explicitly with _ = …` — außer die Funktion hat eine Wirkung (ab Teil 2a).
- **Wirkung (Teil 2a).** Eine Funktion oder Methode hat eine Wirkung, wenn sie einen `mut`-Parameter oder `self` ändert, `print` aufruft, C ruft (jede `extern`-Funktion, R17) oder eine Funktion mit Wirkung aufruft; der Compiler leitet das über alle Aufrufe hinweg ab (auch rekursiv). Ein Aufruf mit Wirkung darf als Anweisung stehen, auch wenn er einen Wert liefert. Ergebnisse vom Typ `T|E` und `?T` werden trotzdem immer verwendet (Teil 2b).
- `_ = f()` verwirft ein Ergebnis bewusst.
- Ein Aufruf ohne Wert (`void hi()`) steht nie, wo ein Wert stehen muss. Nennt die Stelle einen Typ, ist es `R8`, Meldung `` expected int, found void ``. Sonst ist es `R8` am Aufruf, Hinweis `it returns nothing: put the call on a line of its own`: `[hi()]`, `{1: hi()}` und `some(hi())` mit der Meldung `` `hi()` has no value to put into a list `` (bzw. `a map`, `` `some` ``), ein Argument und ein Feld, das einen Typparameter festlegen müsste, mit `` `hi()` has no value for `x` ``.
- Ein Aufruf einer `void`-Funktion als Anweisung braucht ebenfalls eine Wirkung: sonst `R13`, Meldung `` call of `f(1)` has no effect ``, Hinweis `remove the call, or return a result and use it`, an der Stelle des Aufrufs. Das gilt auch für eine Methode ohne `mut self`, die nur ihre Kopie von `self` ändert (R7). `try f()` zählt als Verwendung des Ergebnisses, weil der Fehler weitergegeben wird.
- Was keine Wirkung ist: ein möglicher Abbruch (`R14`, `assert` ist dagegen eine Ein-/Ausgabe wie `print`) und die bloße Berechnung. Eine Funktion, die nur sich selbst aufruft, hat keine Wirkung. Ein `test`-Block ist kein Aufruf und braucht keine Wirkung; `assert_panic` ist im Test eine Wirkung.

Teil 2b legt fest:

- Ein Aufruf als Anweisung, dessen Ergebnis ein `T|E` oder `?T` ist (auch `void|E`), ist immer `R13`, gleich ob die Funktion eine Wirkung hat. Meldung `` result of `book(3)` is never used ``, Hinweis `` use it with try, ?? or switch, or discard it explicitly with `_ = book(3)` ``. Verwendet ist es durch `try`, `??`, `switch`, `_ =`, aber auch als Argument, Rückgabewert oder Initialwert einer Variablen.
- `try f()` als Anweisung ist der Aufruf `f()` mit entpacktem Ergebnis: ist es nicht `void`, gilt dafür die Regel von oben (R13 bei einer Funktion ohne Wirkung).
- `_ = f()` verwirft auch ein `T|E` und `?T` bewusst; der Fehler geht dabei verloren.

Teil 2c legt fest:

- Eine eingebaute Methode hat eine Wirkung, wenn die Tabellen in §4 sie als „ändert“ führen (`push`, `sort`, `remove` …); ebenso `print`, `io.eprint`, `io.write`, `io.write_file`, `io.copy_file`, `os.cache_dir`, `fs.make_dir`, `fs.remove`, `fs.rename`, `process.run`, `process.output`, `time.sleep`, `cli.options` und `os.exit`. Alle anderen (`len`, `trim`, `slice`, …) haben keine: ein Aufruf als Anweisung ohne Verwendung des Ergebnisses ist `R13`. Ergebnisse vom Typ `?T` (`xs.pop()`, `s.find("x")`) und `T|E` (`io.read_file`, `fs.info`) werden immer verwendet (Teil 2b), auch wenn die Methode `self` ändert: `_ = xs.pop()`.

Teil 2d legt fest (Funktionsliterale, R26):

- **Wirkung eines Aufrufs mit Literal.** Ein Aufruf hat eine Wirkung, wenn die Funktion oder Methode eine hat (wie oben) oder eines seiner Literale . Ein Literal hat eine Wirkung, wenn sein Rumpf `print`, `io.eprint` oder `io.write` aufruft, C ruft oder einen Aufruf mit Wirkung enthält, darunter eine Methode, die hinter einen Griff schreibt; ändert er nur seine eigenen Parameter und Variablen, hat er keine (an einem Namen der Umgebung darf er nichts ändern, R6). Ein Aufruf einer eingebauten Methode wie `any` hat nur die Wirkung seines Literals. Darum ist `xs.any(int x { print(x) … })` als Anweisung gültig, `xs.filter(int x: x > 1)` dagegen `R13`, Meldung `` result of `xs.filter(int x: x > 1)` is never used ``, Hinweis `` use it, or discard it explicitly with `_ = xs.filter(int x: x > 1)` ``. Steht der Aufruf über mehrere Zeilen, zeigt die Meldung seinen Text mit einem Leerzeichen für jeden Zeilenumbruch samt Einrückung.
- Der Aufruf eines Funktionsparameters im Rumpf (`f(x)`) als Anweisung (`body()`) zählt als Wirkung, weil der Aufrufer bestimmt, was die Funktion tut. Die Funktion, die ihn aufruft, hat dadurch keine eigene Wirkung: sie kommt vom Literal oder der Funktion am Aufruf (`times(2, (): print(1))` ist gültig); gibt sie einen eigenen Funktionsparameter weiter, zählt auch das als Wirkung. Ein Ergebnis, das nicht `void` ist, wird trotzdem verwendet oder mit `_ =` verworfen.

```dif
int square(int n): n * n

void main() {
	int a = square(3)
	_ = square(4)
	print(a)
}
```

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

```dif error R13
void note(int n) {
	int y = n + 1
}

void main() {
	note(1)
}
```

```
main.dif:6:2: error[R13]: call of `note(1)` has no effect
  hint: remove the call, or return a result and use it
```

### R13, Teil 2d — Wirkung eines Aufrufs mit Literal

Die Regeln stehen bei R13 oben (Teil 2d). Ein Literal mit Wirkung (`print`, ein Aufruf mit Wirkung, eine Methode auf einem Griff) macht den Aufruf als Anweisung gültig; ohne sie bleibt der Aufruf `R13`. Ein Literal, das etwas ringsum ändern wollte, ist stattdessen `R6` (Teil 2d).

```dif snippet
[]int xs = [1, 2, 3]
xs.any(int x {
	print(x)
	return x == 2
})
```

Ausgabe: `1`, `2`.

```dif error R13
void main() {
	[]int xs = [1, 2, 3]
	xs.filter(int x: x > 1)
}
```

```
main.dif:3:2: error[R13]: result of `xs.filter(int x: x > 1)` is never used
  hint: use it, or discard it explicitly with `_ = xs.filter(int x: x > 1)`
```

### R14 — Abbruch bei Programmierfehlern

**Regel.** Programmierfehler brechen mit Meldung und Position ab: Index außerhalb, Überlauf, Division durch 0, ungenaue Umwandlung, `assert`. Immer, auch im Release.

**Grammatik:** keine eigene; die Regel gilt zur Laufzeit für die Operatoren aus §2.

Teil 1 legt fest (alle für `int`, siehe R29):

| Fall | Meldung |
|---|---|
| Überlauf bei `+ - *`, auch `+=` usw. | `integer overflow in +: <a> + <b>` (bzw. `-`, `*`) |
| Überlauf beim Vorzeichen `-` | `integer overflow in -: -(<a>)` |
| Division oder `%` durch 0 | `` division by zero `` |
| `INT_MIN / -1` | `integer overflow in /: -9223372036854775808 / -1` |
| Shift mit Weite < 0 oder ≥ 64 | `shift by <n> out of range 0..63` |

- Die Position ist die des Operators. Der Abbruch läuft ohne `defer` (R23) und endet mit Exit-Code 2.
- Eine zu tiefe Rekursion des Programms (eigene Funktionen) bricht mit `panic: stack overflow` ohne Position ab, Exit-Code 2; stdout wird vorher geleert. Die Grenze ist der Stapel des Betriebssystems (meist 8 MB, rund 100 000 bis 200 000 Aufrufe), sie ist nicht Teil der Sprache. Das Auffangen setzt ein POSIX-System voraus (sigaltstack).
- `wrap_add`, `wrap_sub` und `wrap_mul` (§4.3) rechnen bewusst modulo 2⁶⁴ und brechen nie ab.
- Steht der Abbruch schon beim Kompilieren fest (nur Literale und `const`, z. B. `1 / 0`, `1 << 64`), meldet ihn der Compiler als `error[R14]`. Ein Überlauf ist dort kein Abbruch: Konstanten rechnen exakt, und ein Ergebnis, das nicht in `int` passt (auch `INT_MIN / -1`), ist `R8` (siehe R8).

Ein Überlauf nennt die Werte dezimal in ihrem Typ (`u64` ohne Vorzeichen).

Teil 2c ergänzt (alle Meldungen auf englisch, wie in Teil 1; `<…>` sind die tatsächlichen Werte):

| Fall | Meldung |
|---|---|
| Überlauf bei `+ - *`, Vorzeichen `-` und `/` in jedem Ganzzahltyp (`u8`: `200 + 100`, `i8`: `-128 / -1`) | wie oben: `integer overflow in +: 200 + 100`, `integer overflow in /: -128 / -1`, `integer overflow in -: -(-128)`; bei `map.add` `+: <alter Wert> + <x>`, ohne Schlüssel |
| Shift mit Weite außerhalb `0 … Bits-1` des Typs | `shift by <n> out of range 0..<Bits-1>`, z. B. `shift by 8 out of range 0..7` |
| `abs()` von `-128`, `-32768`, … und dem kleinsten `int` | `integer overflow in abs: -128` |
| Index außerhalb einer Liste, auch `remove` | `index <i> out of bounds for length <n>` |
| `insert` mit Index außerhalb `0 … n` | `insert index <i> out of bounds for length <n>` |
| `slice(a, b)` mit `a < 0`, `a > b` oder `b > n` (Liste, `str`); bei `slice(a)` ist `b` gleich `n` | `slice <a>..<b> out of bounds for length <n>` |
| `str.slice` mitten in einem Zeichen | `slice <a>..<b> is not on character boundaries` |
| `s[i]` eines `str` außerhalb `0 … len()-1` | `index <i> out of bounds for length <n>` (`<n>` in Bytes) |
| `s[i]` mitten in einem Zeichen | `index <i> is not on a character boundary` |
| `T(x)` ungenau (R31) | `300 does not fit in u8`, `2.5 is not an exact int`, `NaN is not an exact int`, `9007199254740993 is not an exact f64`, `55296 is not a valid rune` |
| `repeat` und `str.repeat` mit negativer Anzahl | `repeat count <n> is negative` |
| `fixed(n)` mit `n > 20` oder `n < 0` | `fixed: <n> digits, at most 20` bzw. `fixed: <n> digits, at least 0` |
| `split` mit leerem Trenner | `split needs a non-empty separator` |
| `split_once` mit leerem Trenner | `split_once needs a non-empty separator` |
| `replace` mit leerem Suchtext | `replace needs a non-empty text to find` |
| `NaN` als Schlüssel einer Map | `NaN cannot be a map key` |
| gleiche Elemente zweimal mit `mut` in einem Aufruf (R6) | `overlapping mut arguments: index <i>` |
| `os.exit` mit einem Code außerhalb `0 … 255` | `exit code <n> out of range 0..255` |
| `assert(false)` | `assertion failed: <Bedingung>` (Quelltext, Zeilenumbrüche als Leerzeichen), darunter die Werte |
| ein Argument von `os.args()` ist kein gültiges UTF-8 | `invalid UTF-8 in argument <i>` (`<i>` ab 0, wie der Index in `os.args()`) |
| ein Wert von `os.env(name)` ist kein gültiges UTF-8 | `invalid UTF-8 in environment variable <name>` |
| Speicher erschöpft | `out of memory` (ohne Zeile und Spalte: der Speichermangel hängt an keiner Stelle im Quelltext) |

Die Position ist die des Operators, bei einem Index die des `[`, bei einem Aufruf (`T(x)`, Methode, `os.args()`, `os.env(…)`) die des Namens vor der `(`. Nur `out of memory` hat keine Position: die Meldung nennt statt Zeile und Spalte nur die Datei, `panic: out of memory (main.dif)`. Was beim Kompilieren feststeht (nur Literale und `const`: `T(x)`, Shifts), ist `error[R14]` mit derselben Meldung.

**Werte bei `assert`.** Unter der Zeile `panic: …` steht, um 4 Leerzeichen eingerückt, je Teilausdruck der Bedingung eine Zeile `<Quelltext> = <Wert>`, in der Auswahl und Textform von R18 (Teilausdrücke). Im Programm endet ein Wert nach 200 Zeichen (Codepunkten der Textform) mit `…`; kürzere Werte stehen ganz da. Ein Geheimnis steht als `***` da, wenn es ein `secret.Text` ist oder die Bedingung sein `plain` liest (R18, §4.6i); jeder andere Text ist für diese Regel gewöhnlich. Unter `dif test` steht jeder Wert ganz da: was zwei lange Werte unterscheidet, kann am Ende stehen. Eine Bedingung nur aus Literalen (`assert(false)`) hat keine solche Zeile. Die Werte gehören nicht zur Meldung, `assert_panic` vergleicht sie nicht. Ein `assert`, das hält, baut keine Textform.

```
panic: assertion failed: xs.len() == want (main.dif:4:2)
    xs.len() = 1
    want = 2
```

```dif snippet
int big = 9223372036854775807
print(big.wrap_add(1))
```

Ausgabe: `-9223372036854775808`.

```dif panic "integer overflow in +"
int big = 9223372036854775807
print(big + 1)
```

```
panic: integer overflow in +: 9223372036854775807 + 1 (main.dif:3:15)
```

### R15 — `if` als Ausdruck

**Regel.** `if` mit `else` liefert einen Wert, wenn jeder Zweig mit einem Ausdruck endet; kurz `if c: a else: b`.

```ebnf
if_expr     = "if" expr branch { "else" "if" expr branch } "else" branch ;
branch      = value_block | ":" ( expr | leave ) ;         (* leave: R10 *)
value_block = "{" { NL } { stmt NL { NL } } expr { NL } "}" ;
```

Teil 2a legt fest:

- `if` als Ausdruck steht überall, wo ein Ausdruck stehen kann, außer am Anfang einer Anweisung (dort ist es die `if`-Anweisung aus R3) und ungeklammert in einer Kopfzeile (R3).
- Jeder Zweig ist ein Block, dessen letzte Zeile ein Ausdruck ist; davor dürfen Anweisungen stehen. Der Wert des Zweigs ist dieser Ausdruck; ein `if`-Ausdruck in der letzten Zeile ist erlaubt.
- **Zweige, die nie ankommen.** Ein Zweig darf statt mit einem Wert mit `return`, `break` oder `continue` enden; er gibt dann keinen Wert und gilt für den Typ nicht, mindestens ein Zweig muss einen Wert geben, sonst `R15` am `if`, Meldung `no branch of this if gives a value`. Beim Rücksprung wird alles Gehaltene freigegeben wie bei `try` (R12, R29); `break` und `continue` brauchen eine umgebende Schleife (R3).
- **Kurzer Zweig.** Hinter `:` steht der Wert allein, in derselben Zeile: `int m = if a < b: a else: b`, `if n < 0: "neg" else if n == 0: "zero" else: "pos"`. `else` steht in der Zeile des Werts davor (`R3.else_next_line`) und hat selbst ein `:`, sonst `R3`, Meldung `` expected `:` behind `else`, found `false` ``, Hinweis `else: false`. Der Wert hinter dem letzten `:` reicht so weit wie jeder Ausdruck: `if c: 1 else: 2 * 4` gibt 1 oder 8; mit Klammern `(if c: 1 else: 2) * 4`. Braucht ein Zweig mehrere Zeilen, steht er in `{ }` ohne `:`; hinter `:` ist `{` eine Map (`R3.colon_before_block`). Eine Deklaration hinter dem `:` (`if n > 1: int k = 3 else: 3`) ist `R3`, Meldung `` a declaration stands behind the `:` of `if`, which takes only a value ``. In einem String steht die kurze Form in Klammern, `"{(if n > 1: 1 else: 2)}"`; ohne sie ist sie `S1` am `if`, Meldung `` the `:` of this `if` starts a format, because it stands in the `{…}` of a string ``.
- `else` ist Pflicht: `R15` am `if`, Meldung `` this `if` is used as a value, but has none when its condition is false ``, Hinweis mit `else { … }`. Endet ein Zweig nicht mit einem Ausdruck mit Wert (sondern mit einer Anweisung oder einem `void`-Aufruf), ist das `R15`, Meldung `this branch of if gives no value`.
- **Stelle der Zweige.** Hat das `if` eine Stelle (R8: Deklaration, Zuweisung mit `=`, Argument, `return`, Feld, Element einer Liste oder Map, anderer Operand von `==` und `!=`), gilt sie in jedem Zweig, als stünde der Wert des Zweigs direkt dort: Literale, `[]`, `{}`, `none`, `err(e)` und Generics nehmen ihren Typ von ihr, und ein `T` passt an `?T` und `T|E` (R31), auch als Operand von `==` und `!=` (R28). Ein `if` im Zweig gibt sie weiter. Ein Wert, der nicht passt, ist `R8` an diesem Wert, nicht am `if`, mit der Meldung und dem Hinweis dieser Stelle.
- Ohne Stelle (`print(if …)`, Operand von `+`, Argument für einen offenen Typparameter) haben alle Zweige denselben Typ, sonst `R8` am `if`, Meldung `` the branches of if give int and str ``; ein Literal ist dann `int` oder `f64`.
- Der Ausdruck endet mit dem `}` seines letzten Zweigs: `if c { 1 } else { 2 } + 3` addiert 3 zum gewählten Wert.
- Ausgewertet wird nur der gewählte Zweig.

```dif snippet
int n = -3
str sign = if n < 0: "negativ" else if n == 0: "null" else: "positiv"
int abs = if n < 0 {
	int m = -n
	m
} else {
	n
}
print("{sign} {abs}")
```

Ausgabe: `negativ 3`.

```dif snippet
int n = 0
print(if n < 0: "neg" else if n == 0: "zero" else: "pos")
int small = if n < 5: n else: 5
print(small)
```

Ausgabe: `zero`, `0`.

```dif
enum E { Neg }

int|E root(int n) {
	int x = if n >= 0: n else: return err Neg
	return x
}

void main() {
	for int v in [3, -1, 5] {
		int y = if v >= 0: v else: continue
		print(y)
	}
	print(root(-1))
}
```

Ausgabe: `3`, `5`, `err(E.Neg)`. Der Zweig mit return kommt nie bei x an und gibt vorher frei, was gehalten wird.

```dif
?int even(int n): if n % 2 == 0: n else: none

void main() {
	bool c = even(3) == none
	[]int xs = if c: [] else: [1]
	u8 y = if c: 3 else: 4
	print("{even(4)} {xs} {y}")
}
```

Ausgabe: `some(4) [] 3`.

```dif error R8
void main() {
	int n = 3
	u8 y = if n > 2 { n } else { 4 }
	print(y)
}
```

```
main.dif:3:20: error[R8]: expected u8, found int
  hint: u8(n)
```

```dif error R15
void main() {
	int x = if true { return } else { return }
	print(x)
}
```

```
main.dif:2:10: error[R15]: no branch of this if gives a value
```

```dif error R15
void main() {
	int n = 3
	int x = if n > 0 { n } else {
		n = 1
	}
	print(x)
}
```

```
main.dif:3:30: error[R15]: this branch of if gives no value
  hint: end the branch with the value on a line of its own
```

```dif error R15
void main() {
	int n = 3
	str s = if n > 0 { "positiv" }
	print(s)
}
```

```
main.dif:3:10: error[R15]: this `if` is used as a value, but has none when its condition is false
  hint: if n > 0 { "positiv" } else { … }
```

### R16 — Module

**Regel.** Eine Datei ist ein Modul. `use name` lädt `name.dif` aus dem Ordner der Startdatei, `use ordner.name` die Datei `ordner/name.dif` darunter, `use std.x` die Standardbibliothek; C-Funktionen deklariert `extern` (R17); `as` gibt jedem Modul einen anderen Namen; zyklische `use` sind ein Fehler. `pub` vor Typen, Funktionen und Konstanten macht sie sichtbar; Felder und Methoden eines `pub`-Typs sind es mit ihm. Funktionen ohne `self` gehören in ein Modul, nicht an einen Typ (`c.to_str(p)`, `chan[int] c = chan.new(64)`).

*Ausgearbeitet sind das Laden sowie Funktionen, `const`, Typen und Generics anderer Module; der Import eines C-Headers folgt mit M5.*

```ebnf
use_decl = "use" ( "std" "." IDENT | IDENT { "." IDENT } ) [ "as" IDENT ] ;
```

**Die `use`-Zeilen.**

- Sie stehen am Anfang der Datei vor allen anderen Deklarationen (R1; die Reihenfolge der übrigen ist beliebig). Ein `use` dahinter ist `R16` am `use`, Meldung `` `use …` comes after another declaration, but every `use` belongs above them ``, Hinweis `move it to the top of the file`; geladen wird es trotzdem.
- Der Name im Code ist der letzte Teil des Pfads oder der Alias: `use net.http` macht `http`, `use net.http as h` macht `h`. `std` als erster Teil ist immer die Standardbibliothek. `use` ohne Pfad, `use std` allein und `use "x.h"` sind `S1`; ein Schlüsselwort als Teil ist `S1` wie an jeder Namensstelle.
- Dasselbe Modul zweimal in einer Datei ist `R16` am `use`, Meldung `` `net.http` is already used ``, Hinweis `remove this line`; führt ein symbolischer Link zweimal zu derselben Datei, lautet er `` `b` is the same file as `a`: remove this line ``.
- Ein gebundener Name ist im Modul-Bereich der Datei vergeben (R4). Gegen ein anderes `use` oder eine Deklaration der Datei steht `R4` am gebundenen Namen, Hinweis `` give the module another name with `as` `` (bei zwei Ordnern mit gleichem letzten Teil `give one of them another name: use b.x as bx`); eine lokale Variable, ein Parameter oder ein Typparameter dieses Namens ist `R4` am lokalen Namen. Felder und Methoden dürfen so heißen. Ein vordefinierter Name (`use print`) ist `R4`.

**Standardbibliothek.**

- `use std.io`, `std.os`, `std.cli`, `std.csv`, `std.fs`, `std.http`, `std.json`, `std.math`, `std.process`, `std.random`, `std.secret` und `std.time` machen den Namen `io`, `os`, `cli`, `csv`, `fs`, `http`, `json`, `math`, `process`, `random`, `secret` bzw. `time` bekannt, mit `as` den Alias; Funktionen und Typen daraus schreibt man mit diesem Namen davor: `io.read_file(path)`, `io.Err`, `io.Err.NotFound(path)`, `os.args()`. Nach `use std.io as sio` sind `sio.read_file(path)` und `sio.Err` die Namen, und `io` ist frei. Meldungen nennen den Typ weiter `io.Err`; Typen anderer Module der Standardbibliothek schreiben sie ebenso mit dem Namen, den das Programm bindet (`json.Err`, nach `as js` `js.Err`), außer ein eigenes Modul heißt so, dann mit `std.` davor; Hinweise zum Einsetzen schreiben den Alias. Zeigt ein eigenes Modul `io` selbst ein `pub` `Err`, heißt der Standardtyp in Meldungen `std.io.Err`; in einer Datei mit `use std.io` ist `io.Err` nie der Typ des Moduls, den sie nur unter einem anderen Namen erreicht (`use io as mine`).
- Ein Modul, das nicht existiert (`use std.net`), ist `R16` am Namen, Meldung `` unknown standard module `net` ``, Hinweis `available: c, cli, csv, fs, http, io, json, math, os, process, random, secret, time`. Die Platte wird für `std.…` nie gelesen.
- Ein Teil der Funktionen ist selbst in difficulty geschrieben (`std/*.dif` im Compiler). Das ist nirgends zu sehen: Meldungen stehen am Aufruf, und ein Abbruch in einer solchen Funktion nennt die Stelle, an der das Programm sie aufruft (R14). Ganz so geschrieben sind `std.fs`, `std.http`, `std.json`, `std.math`, `std.process`, `std.random`, `std.secret` und `std.time`: ihre Namen gelten wie die eines eigenen Moduls (`fs.join` ist auch ein Funktionswert, Meldungen nennen den Typ `std.fs.Info`); was sie nicht zeigen, gibt es für ein Programm nicht (`R4`).
- Die Benutzung von `io.…`, `os.…`, `fs.…`, `http.…`, `json.…`, `math.…`, `process.…`, `random.…`, `secret.…` oder `time.…` ohne `use` ist `R16` am Namen, Meldung `` `io` is not imported ``, Hinweis `add use std.io at the top of the file` (nach einem Alias `` `io` is imported as `sio` ``). `use std.c` bringt nur Typen und keine Funktionen (R17). Ein solcher Name oder `c` als Variable, Parameter oder Funktion ist `R4`, sobald das passende `use std.…` ohne `as` in der Datei steht.
- Die Textform eines Typs aus einem Modul nennt ihn ohne Modul (`Err.NotFound("a.txt")`, R28).

**Laden.**

- `use a.b.c` lädt `a/b/c.dif` relativ zum Ordner der Startdatei, in jeder Datei des Programms gleich: nie zum Arbeitsordner, nie zum Ordner der Datei mit dem `use`. Bei `dif test <ordner>` und `dif fix <ordner>` ist jede Datei Startdatei, und alle lösen vom übergebenen Ordner aus auf.
- Jede Datei wird einmal gelesen; ihre Identität ist der kanonische Pfad. Die `use` werden von der Startdatei aus von oben nach unten, je in die Tiefe verfolgt. Eine fehlende Datei oder ein fehlender Ordner ist `R16` am Pfad, Meldung `` module `net.http` not found ``, Hinweis `create net/http.dif next to main.dif` (im Ordner-Lauf `create net/http.dif` mit dem übergebenen Ordner davor); eine Datei, die sich nicht lesen lässt, ist `R16`, `` cannot read module `net.http`: … ``.
- Ein Zyklus ist `R16` am `use`, das ihn schließt: `` `use` makes a cycle: main -> net.a -> net.b -> net.a ``, Hinweis `move what both need into a third module`.
- Jede Datei wird für sich geprüft, und jede Meldung nennt ihre Datei mit dem gebauten Pfad. Hat eine Datei Lade-, Lexik- oder Syntaxfehler, stehen die aller Dateien da, und Namen und Typen werden nirgends geprüft. Reihenfolge: die Startdatei, dann nach Pfad, in der Datei nach Stelle. Ein Ordner-Lauf nennt jede Meldung und jeden Zyklus einmal.
- `dif run`, `build`, `test` prüfen und übersetzen alle Dateien zu einem Programm; Tests laufen nur die der Startdatei. `dif fix` schreibt nur die genannten Dateien, nie ein geladenes Modul.

**Namen aus Modulen.**

- `pub` steht vor `struct`, `enum`, `const` und vor einer Funktion ohne Empfänger. Außerhalb ihrer Datei sind nur so deklarierte Namen zu nennen, und zwar immer mit dem gebundenen Modulnamen davor: `geo.dist(x, y)`, `geo.LIMIT`, `geo.dist` als Funktionswert. Eine `pub const` ist auch dort ein Wert, der beim Kompilieren feststeht.
- Falsch steht `pub` vor einem Feld, einer Variante, einem Parameter, einer Schleifenvariablen, einem `case`, einer Methode, einer Anweisung in einem Block und auf oberster Ebene vor allem, was kein Ziel ist. Das ist `R16` am `pub`; der Fix entfernt es mit den Leerzeichen dahinter. Mitten in einem Ausdruck, Typ oder Muster bleibt `pub` der gewöhnliche Syntaxfehler. Vor einem Feld, einer Variante, einem Parameter, einer Methode und in einem Block: `` this `pub` is before …, but only a declaration at the top level can be public ``, Hinweis `fields and methods of a pub type are visible; remove pub`. Sonst auf oberster Ebene (vor `use`, `test`, einer Variablen, einem weiteren `pub` …): `` `pub` cannot go before …: only a struct, enum, function or const can be public ``, Hinweis `remove pub`; ist das Wort hinter einem `pub` in Spalte 1 ein vertipptes `const`, `struct` oder `enum` (und kein Typname der Datei), ist der Hinweis stattdessen `did you mean const?` (entsprechend das gemeinte Wort). Vor der Form einer anderen Sprache (`fn`, `let`, `type A = …`) steht nur deren `R2`.
- `R16` an `pub` gibt es nur, wenn alle Klammern `{} () []` der Datei paarweise stimmen (sonst steht die Klammermeldung ohne `R16`, die nach der Reparatur folgt), und in Spalte 1 hat es einen Fix nur vor `use`, `test`, `extern`, einem weiteren `pub` oder einer Methode.
- Modulnamen gelten nur in der Datei mit dem `use`; sie werden nicht weitergereicht. Zwei Module dürfen dieselben Namen deklarieren.
- Ein Name ohne `pub` ist `R16` am Modulnamen, Meldung `` `length` is not public in module `net.geo` ``, Hinweis `add pub before the declaration at net/geo.dif:5:1`.
- Ein Name, den das Modul nicht hat, ist `R4` am Modulnamen: beim Aufruf `` `geo` has no function `dst` ``, sonst `` `geo` has no name `LIMT` ``; vorgeschlagen werden nur `pub`-Namen.
- Das Modul allein ist kein Wert (`R8`, Hinweis `write geo.name(…)`). Nach `use net.geo as g` heißt es nur `g` (Hinweis `` `geo` is imported as `g` ``); `net.geo.dist` ist kein Zugriff, `net` ist unbekannt (Hinweis `` `use net.geo` makes the name `geo`: write geo.name(…) ``).
- `main` eines geladenen Moduls ist eine gewöhnliche Funktion: mit Parametern und Rückgabe nach Wahl, von außen nur mit `pub`. Ist die Datei selbst Startdatei (`dif run net/geo.dif`), gelten für sie die Regeln aus R1.
- Ein Abbruch, die Textform eines Funktionsliterals (`fn@net/geo.dif:5:9`) und jede Meldung nennen die Datei, in der die Stelle steht.

**Typen aus Modulen.**

- Ein `struct` oder `enum` mit `pub` heißt außerhalb seiner Datei `geo.Point` und steht so überall, wo ein Typ steht (`[]geo.Point`, `map[str]geo.Point`, `?geo.Point`, `geo.Point|geo.Err`). Werte schreibt man `geo.Point{x: 1.0}` (in Kopfzeilen gilt R3 wie für `Point{…}`), `geo.Shape.Rect(2.0, 3.0)` und `geo.Unit.Meter`, Muster `case geo.Shape.Rect(w, h):`. Ein Typ ist Modul und Name: gleich benannte Typen zweier Module sind verschieden. Einen Wert, dessen Typ die Datei nicht nennt, benutzt sie wie jeden anderen.
- Ein `pub`-Typ zeigt alles: jede Datei, die einen Wert hat, liest und schreibt seine Felder, ruft seine Methoden und kennt alle Varianten. Feld-Vorgaben gelten mit den Namen der Datei des `struct`.
- Methoden stehen in der Datei ihres Typs. Eine Methode an einem Typ einer anderen Datei oder der Standardbibliothek ist `R16` am Typ, Meldung `` `…` cannot be a method here: its type `…` belongs to another module ``, Hinweis `put scale in net/geo.dif` (bei `std`: `put scale in the module of the type`).
- Fehlt die `use`-Zeile, ist ein Typ eines eigenen Moduls `R16` am Modulnamen, einmal je Modul, Meldung `` `geo` is not imported ``, Hinweis `add use geo at the top of the file` (nach einem Alias `` `geo` is imported as `g` ``, bei einem fast gleichen Namen einer `use`-Zeile `did you mean shapes?`). Das gilt an jeder Stelle eines Typs, für `geo.Point{…}` und für `geo.Unit.Meter`. Als Modul gilt ein Name mit kleinem Anfangsbuchstaben, der in der Datei nur vor einem `.` steht, wenn ein großer Anfangsbuchstabe folgt oder eine ganze Deklaration (`geo.meters m = …`); eine Variable, ein Parameter oder eine Funktion ist keines: `p.x` als Anweisung bleibt `S4`. Nennt die Datei keinen Typ des Moduls (`geo.dist(x, y)` allein), ist der Name unbekannt (`R4`).
- Ein Typ ohne `pub` ist von außen `R16` am Modulnamen, `` `Hidden` is not public in module `net.geo` ``; ein unbekannter ist `R4` `unknown type`, vorgeschlagen werden nur `pub`-Typen.
- Was eine andere Datei sieht, zeigt keinen Typ ohne `pub`: nicht Parameter, Rückgabe und Fehlertyp einer `pub`-Funktion oder einer Methode eines `pub`-Typs, nicht Felder eines `pub struct`, Varianten eines `pub enum` oder der Typ einer `pub const`, auch nicht verschachtelt (`[]Hidden`). Das ist `R16` am Typ, einmal je Deklaration und Typ, Meldung `` `make` is public but its type `Hidden` is not ``, Hinweis `add pub to Hidden or keep make private` (bei einer Methode `Point.raw` und `add pub to Hidden or make raw a function without pub`).
- Die Textform nennt den Typ ohne Modul (`Point{x: 1, y: 0}`, R28). Meldungen nennen den Typ einer anderen Datei mit dem Modulpfad (`net.geo.Point`, `a.x.Point` gegen `b.x.Point`); was ein Hinweis zum Einsetzen schreibt, nennt den gebundenen Namen (`geo.Point`), ohne `use` des Moduls den Pfad.

**Generics aus Modulen.**

- Eine generische Funktion und ein generischer Typ (R27) mit `pub` heißen außerhalb ihrer Datei wie alles andere: `util.max(1, 3)`, `util.max` als Funktionswert, `util.Pair[str, int] p = util.Pair{first: "a", second: 2}`, `util.Tree.Empty`, `case util.Tree.Leaf(v):`. Für Ableitung, Typargumente und Fähigkeiten gilt R27.
- Der Rumpf und die Felder nennen die Namen ihrer eigenen Datei, auch die ohne `pub`; ein Typargument ist der Typ, den die Datei meint, die es schreibt. In `util.Box[Point]` ist `Point` deshalb der eigene Typ, auch wenn `util` selbst einen `Point` hat.
- Eine Instanz ist Modul, Name und Typargumente: verlangen mehrere Dateien `util.Box[int]`, ist es ein Typ und ein C-Exemplar; `a.util.Box[int]` und `b.util.Box[int]` sind verschiedene Typen. Die Grenzen für Instanzen (R27) gelten für das ganze Programm.
- Ein Fehler im Rumpf steht einmal in der Datei der Deklaration, gleich wie oft und mit welchen Typen sie benutzt wird; was am Aufruf fehlt (`ordered`, ein Typ aus der Stelle), steht in der Datei des Aufrufs. Ein Typ ohne `pub` in dem, was andere Dateien sehen, ist auch hier `R16` an der Deklaration, ob jemand sie benutzt oder nicht.
- Nennt ein `case` einen anderen generischen `enum` als den des `switch` und ist einer der beiden aus einem Modul, ist das `R8`, Meldung `` case Tree.Leaf is Tree, the switch is over util.Tree[int] ``.

```dif file net/http.dif
pub const int PORT = 8000 + OFFSET
const int OFFSET = 80

pub int get(int n): n + PORT
```

```dif
use std.io as sio
use net.http

void|sio.Err main(): print(http.get(1))
```

```dif file shapes.dif
pub struct Point {
	int x
	int y = ORIGIN
}

pub enum Shape {
	Dot(Point at)
	Empty
}

const int ORIGIN = 0

int Point.sum(): self.x + self.y
```

```dif
use shapes

void main() {
	shapes.Point p = shapes.Point{x: 3}
	shapes.Shape s = Dot(p)
	switch s {
	case Dot(at): print(at.sum())
	case Empty: print("empty")
	}
	print(s)
}
```

```
3
Shape.Dot(Point{x: 3, y: 0})
```

```dif file util.dif
pub T max[ordered T](T a, T b): if bigger(a, b): a else: b

bool bigger[ordered T](T a, T b): a > b

pub enum Tree[T] {
	Empty
	Leaf(T value)
}
```

```dif
use util

struct Point {
	int x
}

void main() {
	int(int, int) f = util.max
	print(f(3, 5))
	util.Tree[Point] t = Leaf(Point{x: 1})
	switch t {
	case Leaf(p): print(p.x)
	case Empty: print("empty")
	}
}
```

```
5
1
```

```dif file shapes.dif
struct Hidden {
	int x
}

pub Hidden make(): Hidden{x: 1}
```

```dif error R16
use shapes

void main() {
}
```

```
shapes.dif:5:5: error[R16]: `make` is public but its type `Hidden` is not
  hint: add pub to Hidden or keep make private
```

```dif error R16
use geo

void main() {
}
```

```
main.dif:1:5: error[R16]: module `geo` not found
  hint: create geo.dif next to main.dif
```

```dif error R16
void main() {
	geo.Point p = geo.Point{x: 1.0, y: 2.0}
	print(p.x)
}
```

```
main.dif:2:2: error[R16]: `geo` is not imported
  hint: add use geo at the top of the file
```

### R17 — C-Funktionen

**Regel.** `extern "x.h" { … }` deklariert Funktionen, die in C geschrieben sind und im Header `x.h` stehen; danach ruft man sie auf wie eigene. An C gehen Zahlen und `bool`. Jede Deklaration wird mit dem Header verglichen. Zeiger gibt es in difficulty-Code nicht.

*Texte (`c.str`) und eigene Header und Bibliotheken (`dif.build`) folgen in M4, der Import eines ganzen Headers (`use "x.h"`), Griffe und Rückrufe in M5.*

```ebnf
extern_decl = "extern" STRING "{" NL { proto NL } "}" ;
proto       = type IDENT "(" [ type IDENT { "," type IDENT } ] ")" ;
```

```dif
use std.c

extern "math.h" {
	f64 cbrt(f64 x)
}

extern "stdlib.h" {
	c.int abs(c.int n)
	c.long labs(c.long n)
}

void main() {
	print(cbrt(1.0) + 1)
	int n = -5
	print(int(abs(c.int(n))))
	print([1.0, 1.0].map(cbrt))
}
```
```
2
5
[1, 1]
```

- **Name.** Die Funktion heißt wie im Header und steht ohne Präfix im Modul-Bereich der Datei (R4). Ihre Parameter haben Namen, die aber nur der Leser braucht. Sie ist eine gewöhnliche Funktion: auch als Wert (R26) und in `defer` (R24). Eine Zeile je Funktion; ein Block darf leer sein, und zu einem Header darf es mehrere geben.
- **Header.** `STRING` ist der Name wie in `#include <…>`, mit Endung und ohne `<` `>`. Die Header kommen in der Reihenfolge der Blöcke, wichtig nur für einen, der einen anderen voraussetzt. Gesucht wird, wo der C-Compiler sucht; `CPATH` nennt ihm weitere Ordner.
- **Typen.** Parameter und Rückgabe sind `bool`, `f64`, `int`, `i8` … `u64`, `c.int`, `c.long` oder `c.size`, die Rückgabe auch `void`. Andere sind `R17.extern_type` am Typ.
- **Wirkung.** Was C tut, sieht `dif` nicht: ein Aufruf hat immer eine Wirkung (R13, R29) und darf als Anweisung stehen, auch wenn sein Ergebnis verfällt. In `const` und als Standardwert eines Feldes geht er nicht.
- **Sichtbarkeit.** `extern`-Funktionen gelten nur in ihrer Datei; `pub extern` ist `R16.pub_target`. Ein Modul gibt sie weiter, indem eine `pub`-Funktion sie aufruft.

**`std.c`.** `use std.c` bringt die Typen `c.int`, `c.long` und `c.size` (in C `int`, `long`, `size_t`), mit `as` unter dem Alias. Es sind eigene Ganzzahltypen: sie rechnen, vergleichen und drucken wie `i32` oder `u64`, sind `ordered` und `hashable` und haben deren Methoden, wandeln sich aber nie von selbst um (R8). `c.int(n)` und `int(x)` wandeln um wie `u8(n)` (R31); passt der Wert nicht, bricht das Programm ab (`3000000000 does not fit in c.int`). `c.long` ist vorzeichenbehaftet, `c.size` nicht. `to_c_int()` und die anderen `to_…` für diese Typen gibt es nicht.

**Breite.** Wie breit die drei sind, legt der C-Compiler der Zielmaschine fest; Überlauf und Umwandlung rechnen mit seiner Breite. `dif check` kennt sie nicht und nimmt für Literale und Konstanten 32 Bit für `c.int` und 64 Bit für `c.long` und `c.size` an, wie auf 64-Bit-Linux und macOS. Steht eine Konstante im Programm, die auf der Zielmaschine nicht passt, übersetzt es dort nicht.

**Vergleich mit dem Header.** `dif run`, `dif build` und `dif test` lassen den C-Compiler jede Deklaration mit dem Header vergleichen, auch von Funktionen, die niemand aufruft; verglichen werden die C-Typen: hat `int` in C 32 Bit, ist `i32 abs(i32 n)` ebenso richtig wie `c.int abs(c.int n)`. Je falscher Funktion gibt es eine Meldung an ihrem Namen, `run` und `build` enden mit 1, `test` mit 2 (§0.4). **`dif check` ruft keinen C-Compiler auf und kann deshalb grün sein, wenn `dif run` ablehnt; den letzten Beleg gibt `dif test`.**

| ID | An | Meldung | Hinweis |
|---|---|---|---|
| `R17.header` | Header | `` `math` is not the name of a C header `` | `extern "math.h" {` |
| `R17.header` | Header | ``the C compiler finds no header `x.h` `` | `check the spelling, or install the package with the header; CPATH names more folders to search` |
| `R17.header` | Header | ``the C compiler finds an error in `x.h`, first at <datei>:<zeile>:<spalte>`` | ``if it needs another header first, put an `extern` block with that header before this one`` |
| `R17.header` | Name | `` `f` cannot be called: a macro in x.h changes the call `` | `a C function under another name, in a header of your own, can call it` |
| `R17.not_in_header` | Name | ``math.h declares no function `cbrtt` ``; `` `M_PI` is a macro in math.h, not a function ``; `` `n` is a variable in x.h, not a function `` | `check the spelling, or name the header that declares it` bzw. was statt des Aufrufs geht |
| `R17.signature` | Name | `` `abs` is declared differently in stdlib.h: there it is c.int abs(c.int n) `` | `declare it so; C's int is c.int, long is c.long, size_t is c.size` |
| `R17.not_linked` | Name | `` `f` is declared in x.h, but the C library does not have it `` | `only the C library and its part for mathematics are linked; other libraries cannot be used yet` |
| `R17.extern_type` | Typ | `` `s` is `str`, which cannot go to C ``; für `*T`, `...`, `mut` und die Namen aus C (`double`) steht dort, was es ist | die erlaubten Typen, bei `double` der Name hier |
| `R17.extern_form` | Zeile | was der Zeile zur Deklaration fehlt oder was zu viel ist | die richtige Form |

Findet `dif` nicht, wie die Funktion im Header steht (Zeiger, `float`, `...`), nennt `R17.signature` nur die Abweichung oder die falsche Zahl der Parameter. Ist ein Header selbst fehlerhaft, gibt es zu seinen Funktionen keine Meldung.

Makros eines Headers wirken nicht auf das Programm: seine Namen dürfen heißen wie sie. Ein Fehler des C-Compilers, der nicht an einem `extern`-Block liegt, bleibt ein interner Fehler (Code 3).

```dif error R17
use std.c

extern "string.h" {
	c.size strlen(str text)
}

void main() {
	print(strlen("abc"))
}
```
```
main.dif:4:16: error[R17]: `text` is `str`, which cannot go to C
  hint: use bool, f64, int, i8, i16, i32, u8, u16, u32, u64, c.int, c.long or c.size
```

**Zeiger in difficulty-Code** sind `R17`, ID `R17.pointer`, Meldung `` `int*` is a pointer, and pointers do not exist ``, ohne Fix (ob Kopie oder `mut`, entscheidet der Autor), je Anweisung eine Meldung. Ist ein Parameter oder eine Variable `name` mit `*` deklariert und dort gemeldet, bleiben `*name` und `**name` in derselben Funktion (samt ihren Funktionsliteralen) still, und der Hinweis an der Deklaration endet dann mit `; in the body write name, not *name`:

| Stelle | Meldung an | Hinweis |
|---|---|---|
| Parameter `int *p` | `*` | `int p, or mut int p if the function changes the caller's variable (called with mut)` |
| Variable `int *p = &n` | `*` | `a variable holds its own value: int p = n` |
| Rückgabe `int *next(…)` | `*` | `return the value: int next(…)` |
| Feld `Node *next` in `struct Node` | `*` | ``keep linked values in a list: []Node next = []`` (andere Felder `T *p`: `T p`) |
| `char *s` | `*` | `str s` |
| `void *p`, `int **p` | `*` | `pass the value itself` |
| `f(&n)`, `f(&mut n)` | `&` | `mut n if the function changes it, else n` |
| `*p = 3`, `int r = *p` | `*` | `write p` |

`x * y`, `x & y` und eine Zeile, die die darüber mit einem Operator fortsetzen soll, sind keine Zeiger; am Zeilenanfang zählt `*p` nur vor einer Zuweisung.

### R18 — Tests

**Regel.** Tests stehen neben dem Code: `test "name" { }`, geprüft mit `assert(cond)`. `dif test` führt sie aus, dazu die Beispiele im `//`-Block über einer Funktion (unten).

```ebnf
test_decl = "test" STRING block ;
```

Teil 2b legt fest:

- **`test`-Blöcke** stehen nur auf oberster Ebene (R1); in einer Funktion ist `test` `R18`, Meldung `this test is inside a function, but tests belong at the top level`, Hinweis `move it out of the function`. Ein Test hat keinen Parameter und keinen Rückgabewert; `return` ohne Wert beendet ihn erfolgreich. Alle Deklarationen des Moduls sind darin sichtbar. `dif build` und `dif run` übergehen Tests, `dif check` prüft sie.
- **Der Name** ist ein einfacher String ohne `{ }` und nicht leer; sonst `R18`, Meldung `this test has no name` bzw. `` this test name contains `{…}`, but a test name is plain text ``, Hinweis `remove the { }`. Zwei Tests desselben Moduls mit gleichem Namen sind `R18` am zweiten Namen, Meldung `` test "sum" is declared twice ``, Hinweis `first declared at main.dif:1:6`.
- **`assert(cond)`** ist eine eingebaute Funktion (§4) mit einer `bool`-Bedingung (R9) und prüft überall dasselbe: im Test, in einer Hilfsfunktion, im Programm. Ist die Bedingung `false`, bricht es ab (R14); in einem Test scheitert damit dieser Test an dieser Stelle, und die übrigen Anweisungen laufen nicht mehr. Bis v0.3.0 hieß die Prüfung im Test `expect` und die eines Abbruchs `expect_panic`. Ruft ein Programm einen dieser Namen auf, ohne ihn selbst zu deklarieren, ist es `R18`, Meldung `` `expect` does not exist, this check is called `assert` ``, Hinweis `assert(n > 0)` (der Aufruf mit dem ersten Argument, für weitere steht `…`); das `fix` ersetzt nur den Namen.
- **Teilausdrücke.** Die Bedingung wird als Baum gelesen: `&&`, `||`, `!` und Klammern bilden das Gerüst, jeder Vergleich (`==`, `!=`, `<`, `<=`, `>`, `>=`) hat zwei Operanden, jeder andere Ausdruck am Blatt zählt für sich. Zu jedem Operanden und Blatt, das kein Literal und weder `true` noch `false` ist, zeigt der Fehlschlag die Zeile `<Quelltext> = <Wert>`; Werte stehen in der Textform von R28, ein `str` in Anführungszeichen. Jeder Quelltext erscheint einmal, in der Reihenfolge des Quelltexts; was wegen `&&`/`||` nicht ausgewertet wurde, fehlt, ebenso ein Wert, der nur den Quelltext wiederholt: `[1, 3]`, `E.B(3)` und auch `B(3)` bei `xs == [1, 3]` und `e == B(3)`, nicht aber `[n, 3] = [1, 3]`. Klammern um ein Struct-Literal (`p == (P{x: 1})`) stehen nicht in der Zeile. Jeder Teilausdruck wird nur einmal ausgewertet. Liest ein Operand oder Blatt das Feld `plain` eines `secret.Text` (§4.6i), auch als Argument, Empfänger einer Methode, in `"{…}"` oder in einem Funktionsliteral, steht als Wert `***`, ebenso für die andere Seite desselben Vergleichs (bei `a < b < c` für alle drei) und für denselben Quelltext an anderer Stelle der Bedingung. Der Quelltext links bleibt stehen.
- **`try` und `defer` im Test.** `try` gilt für jedes `T|E` und `?T`, ohne dass der Test einen Fehlertyp hat (R12). Scheitert es, scheitert der Test an der Stelle des `try` mit `try failed: ` und der Textform des Fehlers bzw. `none`. Wie bei einem falschen `assert` endet der Testprozess dort, ohne die `defer` der offenen Blöcke (R23); endet der Rumpf ohne Fehler, laufen sie.
- **`assert_panic("text", () { … })`** ist eine eingebaute Funktion (§4) und steht nur in einem `test`-Block (auch in einem Funktionsliteral darin); sonst `R18`, Meldung `` `assert_panic` is used in `…`, but works only inside a test ``, Hinweis `in a program assert(cond) aborts`. `text` ist ein String-Literal ohne `{ }` und nicht leer: ein leerer Text ist `R18`, Meldung `` the text for assert_panic is empty ``, Hinweis `give the part of the panic message to look for`; ist er kein reines Literal (ein Name, eine Interpolation, eine Verkettung), ist es `R18`, Meldung `` `…` is not a fixed string, but assert_panic needs its text written out ``. Das zweite Argument ist ein Wert vom Typ `void()`, meist ein Literal; für `try` darin gilt R12 (ein `void()` hat keinen Ergebnistyp). Der Aufruf führt es in einem eigenen Prozess aus (Unix; Windows gehört nicht zu v0) und besteht, wenn es mit einem Panic (R14) abbricht, dessen Meldung (ohne `panic: ` und ohne Position) `text` enthält; nie wird gegen den Quelltext verglichen. Danach läuft der Test weiter, und es darf mehrere Aufrufe je Test geben. Die Ausgabe des Literals vor dem Panic erscheint wie jede Ausgabe des Tests. Bricht es nicht ab, oder mit einem anderen Panic, scheitert der Test an dem Aufruf. Ein falsches `assert` darin ist ein Panic wie jeder andere: `assert_panic("assertion failed", (): f(0))` prüft, dass `f` seine Eingabe prüft. Enthält die Meldung `text` nicht, zeigt der Fehlschlag darunter auch die Werte dieses `assert`. `assert_panic` zählt für R13 als Wirkung. Der Kopf `test "x" panics "text" { }` der früheren Fassung ist `R18`, Meldung `` `panics` in the test head does not exist ``, Hinweis `assert_panic("text", () { … })`, an `panics`; das `fix` setzt den Rumpf in ein Literal und fehlt, wenn der Rumpf ein `try` enthält oder der Text kein nicht leeres Literal ist.
- **`dif test [pfad] [filter] [--all] [--json]`** übersetzt alle `.dif`-Dateien unter `pfad` (eine Datei oder ein Ordner, rekursiv; Standard `.`) und führt Tests aus; die Form von `main` wird nicht geprüft, und ein Abbruch in einem anderen Modul nennt dessen Datei und Stelle (in `--json` steht dann `failure.file`, `offset` zählt in dieser Datei). Es laufen die Tests, deren Name `filter` enthält (Groß- und Kleinschreibung zählt; ohne `filter` alle). Der Filter braucht also einen Pfad: `dif test . addition`. **Jeder Test läuft in einem eigenen Prozess**; ein Panic, ein Absturz in C-Code oder eine Zeitüberschreitung (10 Sekunden) trifft nur diesen Test. Die Tests laufen parallel, die Ausgabe steht in der Reihenfolge der Dateien (nach Pfad) und darin der Deklaration. Was ein Test mit `print` ausgibt, wird aufgefangen und nur bei einem Fehlschlag gezeigt. `--coverage` und `--sanitize` folgen später.
- **Text.** Je gescheitertem Test eine Zeile `FAIL <datei>:<zeile> test "<name>"` (der Name wie im Quelltext, maskiert wie ein `str` in einer Textform, R28; `<zeile>` ist die des Worts `test`, der Pfad so, wie ihn `dif test` gefunden hat). Ein bestandener Test hat keine Zeile; er zählt nur in der Schlusszeile. Mit `--all` steht in der Reihenfolge der Tests auch für ihn eine Zeile, `ok   <datei>:<zeile> test "<name>"`. Nach einer `FAIL`-Zeile stehen, um 4 Leerzeichen eingerückt: der Grund `<datei>:<zeile>:<spalte>: <Meldung>` (ohne Position nur die Meldung), darunter um 8 eingerückt die Zeilen der Teilausdrücke (bei einem falschen `assert`, auch in `assert_panic`), und, wenn der Test etwas ausgegeben hat, die Zeile `    output:` mit den Zeilen der Ausgabe, um 8 eingerückt. Ein Beispiel steht als ``example `<Text>` `` statt `test "<name>"`. Zuletzt `test result: <n> passed, <m> failed`, und wenn Beispiele liefen, dahinter ihre Zahl: ` (3 examples)`. Alles geht auf stdout.
- **Gründe** (Meldung, Position):
  - `assertion failed: <Bedingung>`, an `assert`; die Bedingung wie im Quelltext, jeder Zeilenumbruch samt Einrückung durch ein Leerzeichen ersetzt.
  - `try failed: <Fehler>`, an `try`; `none` bei `?T`.
  - `panic: <Meldung>`, an der Position jedes anderen Panics (R14).
  - `` expected a panic containing "text", but the block finished `` bzw. `` expected a panic containing "text", got "<Meldung>" ``, an `assert_panic`.
  - `stack overflow` (R14), `killed by signal <n>` und `timed out after 10 s`, ohne Position.
- **Exit-Code von `dif test`:** 0, wenn alle gewählten Tests bestehen; 1, wenn einer scheitert oder keiner gewählt ist (Meldung `error: no tests found` bzw. `` error: no test matches "text" `` auf stderr); 2, wenn die Dateien nicht übersetzbar sind (die Diagnosen wie bei `dif check`, kein Test läuft) oder der Aufruf falsch ist.
- **`--json`** schreibt statt des Texts genau ein JSON-Objekt in einer Zeile auf stdout (Meldungen auf stderr und Exit-Codes bleiben). Es nennt immer jeden gewählten Test; `--all` ändert daran nichts. Es hat `"tests"` (Liste in Textreihenfolge), `"passed"`, `"failed"` und `"examples"` (wie viele davon Beispiele sind). Jeder Test hat `"kind"` (`"test"` oder `"example"`), `"file"`, `"line"`, `"name"` und `"status"` (`"ok"` oder `"fail"`); ein gescheiterter außerdem `"failure"` mit `"kind"` (`assert`, `try`, `panic`, `panics`, `crash`, `timeout`), `"line"`, `"column"` und `"offset"` (Byte-Offset ab 0; ohne Position `null`), `"message"` (wie im Text, ohne Position), `"values"` (Liste von `{"expr", "value"}`, bei einem falschen `assert`, auch in `assert_panic`; sonst leer) und `"output"` (aufgefangenes stdout).

Der Pfad und die Zeilen- und Spaltenangaben stehen in den Beispielen für die Datei `main.dif`; `dif test main.dif` gibt zu diesem Modul aus:

```dif test
int add(int a, int b): a + b

enum ParseErr {
	Empty
}

int|ParseErr first(int n) {
	if n == 0: return err Empty
	return n
}

test "addition" {
	assert(add(2, 3) == 5)
	assert(add(-1, 1) == 0)
}

test "first of zero" {
	int n = try first(7)
	assert(n == 7)
	int m = try first(0)
	assert(m == 0)
}

test "overflow" {
	int big = 9223372036854775807
	assert_panic("integer overflow", (): print(big + 1))
	assert(big > 0)
}

test "no panic" {
	assert_panic("overflow", (): print("fine"))
}

test "wrong sum" {
	int a = 2
	print("checking")
	assert(a + 2 == 5 || a == 0)
}
```

```
FAIL main.dif:17 test "first of zero"
    main.dif:20:10: try failed: ParseErr.Empty
FAIL main.dif:30 test "no panic"
    main.dif:31:2: expected a panic containing "overflow", but the block finished
    output:
        fine
FAIL main.dif:34 test "wrong sum"
    main.dif:37:2: assertion failed: a + 2 == 5 || a == 0
        a + 2 = 4
        a = 2
    output:
        checking
test result: 2 passed, 3 failed
```

Mit `--json` (eine Zeile, Exit-Code 1):

```
{"tests":[{"kind":"test","file":"main.dif","line":12,"name":"addition","status":"ok"},{"kind":"test","file":"main.dif","line":17,"name":"first of zero","status":"fail","failure":{"kind":"try","line":20,"column":10,"offset":266,"message":"try failed: ParseErr.Empty","values":[],"output":""}},{"kind":"test","file":"main.dif","line":24,"name":"overflow","status":"ok"},{"kind":"test","file":"main.dif","line":30,"name":"no panic","status":"fail","failure":{"kind":"panics","line":31,"column":2,"offset":440,"message":"expected a panic containing \"overflow\", but the block finished","values":[],"output":"fine\n"}},{"kind":"test","file":"main.dif","line":34,"name":"wrong sum","status":"fail","failure":{"kind":"assert","line":37,"column":2,"offset":537,"message":"assertion failed: a + 2 == 5 || a == 0","values":[{"expr":"a + 2","value":"4"},{"expr":"a","value":"2"}],"output":"checking\n"}}],"passed":2,"failed":3,"examples":0}
```

```dif error R18
test "overflow" panics "integer overflow" {
	int big = 9223372036854775807
	print(big + 1)
}
```

```
main.dif:1:17: error[R18]: `panics` in the test head does not exist
  hint: assert_panic("integer overflow", () { … })
```

```dif error R18
void check(int n) {
	expect(n > 0)
}
```

```
main.dif:2:2: error[R18]: `expect` does not exist, this check is called `assert`
  hint: assert(n > 0)
```

```dif error R18
test "sum" {
	assert(1 + 1 == 2)
}

test "sum" {
	assert(2 + 2 == 4)
}
```

```
main.dif:5:6: error[R18]: test "sum" is declared twice
  hint: first declared at main.dif:1:6
```

#### Beispiele

Eine Zeile im `//`-Block direkt über einer Funktion oder Methode, die genau diese Funktion aufruft und das Ergebnis mit `==` vergleicht, ist ein **Beispiel**. `dif test` führt sie aus wie einen Test mit der einen Anweisung `assert(<Zeile>)`:

```dif test
// What a position in the cart costs.
// worth(3, 2.5) == 7.5
// worth(2, 2.5) == 4.5
f64 worth(int n, f64 price): f64(n) * price

struct Point {
	int x
	int y = 0
}

// Point{x: 1}.len() == 1
int Point.len(): self.x + self.y

// half(4) == 2
// half(3) == err "odd"
int|str half(int n) {
	if n % 2 == 1: return err "odd"
	return n / 2
}
```

```
FAIL main.dif:3 example `worth(2, 2.5) == 4.5`
    main.dif:3:4: assertion failed: worth(2, 2.5) == 4.5
        worth(2, 2.5) = 5
test result: 4 passed, 1 failed (5 examples)
```

- **Form.** Ein Beispiel ist eine Zeile, ein Aufruf und ein Wert; alles andere ist ein `test`. Der Aufruf steht am Anfang der Zeile, so wie in der Datei selbst, also ohne Namen des Moduls; bei einer Methode steht ihr Wert davor (`Point{x: 1}.len()`). Alle Deklarationen des Moduls sind sichtbar, auch private. Der Vergleich ist der von `==` (§4), bei `f64` also genau. Hinter dem Wert darf ein weiterer `//`-Kommentar stehen.
- **Ablauf.** Wie ein Test: eigener Prozess, Platz in der Reihenfolge der Datei, ein Panic trifft nur dieses Beispiel. Der Text ist sein Name, auch für `filter`; gleiche Namen sind erlaubt.
- **Ein Satz ist kein Beispiel.** Eine Zeile, die mit dem Aufruf beginnt und danach mit Worten weitergeht (`worth(n, p) grows with n`), ist Text, ebenso ein Aufruf mitten im Satz und ein Kommentar in einem Rumpf oder hinter Code.
- **Nichts wird still übergangen.** Was wie ein Beispiel beginnt und keines ist, ist ein Fehler von `dif test` mit Stelle und Hinweis; kein Test läuft (Exit-Code 2):
  - `R18.example_form`: eine nicht geschlossene Klammer, `=` statt `==`, kein Wert, mehr als ein Vergleich, Code hinter dem Aufruf (`worth(3, 2.5) + 1.0 == 8.5`), mehr als eine Zeile.
  - `R18.example_place`: Die Zeile ist ein ganzes Beispiel, ruft aber eine andere Funktion auf (etwa nach einem neuen Namen) oder steht nicht direkt über ihrer Funktion.
  - `R18.example_function`: Die Funktion gibt `void` zurück oder ändert mit `mut` eine Variable.
  - Jeder andere Fehler behält seinen Code; die Meldung beginnt mit `this example does not compile: `.
- **Falscher Aufruf.** Stimmt die Zahl der Argumente (`R8.arg_count`) oder der Typ eines Arguments nicht (`R8.type_mismatch`, `R27.infer_conflict`), zeigt die Meldung nach dem Hinweis das erste Beispiel der aufgerufenen Funktion, je Aufruf einmal und so, wie der Aufruf sie nennt: `  example: geo.area(2.0) == 12.0`. Das gilt auch für Funktionen der Standardbibliothek, die in difficulty geschrieben sind und ein Beispiel haben.
- **Andere Befehle** lesen Beispiele als Kommentar: Ein Kommentar entscheidet nie, ob ein Programm gültig ist, darum meldet `dif check` nichts, und `dif fix` ändert nie einen Kommentar (§0.3a). `dif doc` zeigt ein Beispiel der Standardbibliothek als Code, mit dem Namen des Moduls: `fs.join("/etc", "hosts") == "/etc/hosts"`.

### R19 — *gestrichen*

*Gestrichen am 2026-12-31. Die Nummer bleibt frei.*

### R20 — *gestrichen*

*Gestrichen am 2026-12-31. Die Nummer bleibt frei.*

### R21 — Listen parallel abarbeiten *(später)*

**Regel.** `xs.par_map(f)` verteilt die Aufrufe von `f` auf alle Kerne und liefert die Ergebnisse als Liste in der Reihenfolge der Eingabe. `f` ändert nichts ringsum (R26).

*Noch nicht gebaut.*

### R22 — *gestrichen*

*Gestrichen am 2026-12-31. Die Nummer bleibt frei.*

### R23 — `defer`

**Regel.** `defer X` merkt den Aufruf X vor: Empfänger und Argumente werden sofort ausgewertet, der Aufruf läuft am Ende des umgebenden Blocks, auf jedem Weg hinaus (Ende, `return`, `try`, `break`, `continue`). Von einem Ort, den er ändert (`mut`, `mut self`), stehen sofort nur die Indizes fest; sein Wert ist der am Blockende. Mehrere `defer` laufen in umgekehrter Reihenfolge. Ein Ergebnis vom Typ `T|E` braucht `_ =`. Ein Abbruch (R14) beendet das Programm ohne `defer`.

```ebnf
defer_stmt  = "defer" ( call_stmt | discard ) ;   (* ein Aufruf ohne try *)
```

- **Auswertung.** An der `defer`-Zeile werden der Funktionswert oder der Empfänger und dann die Argumente ausgewertet, von links nach rechts (R29). Der Aufruf bekommt diese Werte, auch wenn sich die Variablen danach ändern. `try` in einem Argument ist erlaubt und läuft sofort; scheitert es, ist das `defer` nicht erreicht. Auch die Bedingung von `defer assert(a == b)` wird sofort ausgewertet; ist sie falsch, zeigt der Fehlschlag am Blockende ihren Text ohne die Werte der Teilausdrücke.
- **Änderungen.** Ein `mut`-Argument und der Empfänger einer Methode mit `mut self` sind Orte, wie `&x` in Go. Welcher Ort es ist, steht an der `defer`-Zeile fest: die Variable und die dort ausgewerteten Indizes. Gelesen und geändert wird er erst beim Aufruf, mit dem Wert, den die Variable dann hat; `xs[i]` ist das Element der Liste, die am Blockende in `xs` steht. Erst der Aufruf prüft, ob es das Element gibt und ob sich zwei Orte überlappen (R6); der Abbruch nennt die Stelle der `defer`-Zeile. Ein Rückgabewert steht vorher fest: nach `defer xs.push(1)` liefert `return xs` die Liste ohne die 1.
- **Block.** Es zählt der innerste Block, auch ein Zweig von `if` als Wert, ein `case` und der Rumpf einer Schleife, eines Funktionsliterals oder eines Tests. Anders als in Go wartet `defer` nicht auf das Ende der Funktion: in einer Schleife läuft es am Ende jedes Durchlaufs.
- **Wege hinaus.**

| Weg | Verhalten |
|---|---|
| Blockende, `break`, `continue` | die `defer` aller Blöcke, die verlassen werden, von innen nach außen |
| `return e`, `try x`, `try x or e` | erst der Wert bzw. der Fehler, dann die `defer`, dann zurück; der Rückgabewert ändert sich nicht mehr |
| `if` als Wert | erst der Wert des Zweigs, dann dessen `defer` |
| Abbruch (R14), `os.exit`, Signal | kein `defer` |
| `assert` falsch oder `try` gescheitert in einem `test` | kein `defer`: der Testprozess endet dort |
| Abbruch in einem `defer`-Aufruf | wie jeder Abbruch, mit der Stelle des Aufrufs; weitere `defer` entfallen |
| `defer` nicht erreicht | läuft nicht |

- **Lebensdauer.** Die ausgewerteten Werte gehören dem Block wie Variablen (R5): was vor dem `defer` deklariert ist, lebt beim Aufruf noch, was danach kam, ist schon frei.
- **R13** gilt für X wie für die Anweisung ohne `defer`; der Hinweis nennt das `defer` mit: `` discard it explicitly with `defer _ = f()` ``. Ein Aufruf ohne Wirkung hat den Hinweis `remove the line`.
- **`try`.** `defer try f()` ist `R23` am `try`, ID `R23.try`, Meldung `` defer cannot use `try`: `f()` runs when the block ends and cannot leave the function there ``, Hinweis `defer _ = f()` (`defer f()`, wenn `f` nichts liefert).
- **Nur ein Aufruf.** Jede andere Anweisung hinter `defer` und jeder andere Ausdruck, auch hinter `_ =`, ist `R23` an ihrem Anfang, ID `R23.not_a_call`, Meldung `defer takes a call, not …` mit dem Text der Zuweisung, der Deklaration oder des Ausdrucks, dem ersten Wort jeder anderen Anweisung, `a block`, `a function literal` oder `the call of a function literal`; Hinweis `put the statements in a function and defer its call`, hinter einem Namen `to call it, write defer bye(…)`. Steht nichts hinter `defer`, zeigt die Meldung auf das `defer`: `defer takes a call, and none follows`, Hinweis `write the call on the same line: defer f(…)`.
- Keine dieser Meldungen hat einen Fix.

```dif
void bye(str s): print("bye {s}")

int f() {
	int n = 1
	defer bye("{n}")
	n = 2
	defer bye("second")
	return n
}

void main(): print(f())
```

Ausgabe: `bye second`, `bye 1`, `2`.

```dif
int|str part(int n) {
	if n > 2: return err "too big"
	return n
}

int|str sum() {
	defer print("sum ends")
	int s = 0
	for int i in range(5) {
		defer print("round {i} ends")
		if i == 1: continue
		s += try part(i + 1)
	}
	return s
}

void main(): print(sum())
```

Ausgabe: `round 0 ends`, `round 1 ends`, `round 2 ends`, `sum ends`, `err("too big")`.

```dif error R23
int|str close(int n) { return err("cannot close {n}") }

void main() {
	defer try close(1)
}
```

```
main.dif:4:8: error[R23]: defer cannot use `try`: `close(1)` runs when the block ends and cannot leave the function there
  hint: defer _ = close(1)
```

```dif error R23
void main() {
	int x = 0
	defer x = 1
	print(x)
}
```

```
main.dif:3:8: error[R23]: defer takes a call, not `x = 1`
  hint: put the statements in a function and defer its call
```

```dif
void add(mut []int xs, int n): xs.push(n)

void run(mut []int log) {
	int n = 1
	defer add(mut log, n)
	n = 5
	log.push(n)
}

void main() {
	[]int log = []
	run(mut log)
	print(log)
}
```

Ausgabe: `[5, 1]`.

```dif error R6
void main() {
	[]int xs = []
	defer xs.push(1)
	print(xs)
}
```

```
main.dif:3:8: error[R6]: `xs` is changed but never read afterwards
  hint: `xs.push(1)` runs when the block ends, and nothing reads `xs` after that: call it without defer before `xs` is read, or read `xs` after the block
```

### R24 — C-Callbacks mit Kontext

**Regel.** Erwartet C ein Paar aus Funktion und `void *user`, übergibt man eine dif-Funktion und, wenn sie Zustand braucht, eine Variable; die Funktion bekommt die Variable als ersten Parameter, mit `mut`, wenn sie sie ändert (R6). Keine Funktion: `none`. Der Kontext gilt, solange der Aufruf läuft, in den die Variable mit `mut` hineinging; ein Callback außerhalb dieses Aufrufs oder aus einem anderen Thread bricht mit Meldung ab.

*Ausarbeitung mit v0.2.*

### R25 — Argumente und Optionen

**Regel.** Ein Parameter ohne Vorgabe ist ein Argument: Es steht im Aufruf an seinem Platz, ohne Namen. Ein Parameter mit Vorgabe (`int port = 443`) ist eine Option: Sie darf im Aufruf fehlen und steht sonst immer mit ihrem Namen, hinter den Argumenten, in beliebiger Reihenfolge. Es gibt je Parameter genau eine Schreibweise. Dieselbe Regel gilt für die Felder einer Kommandozeile (`std.cli`).

**Grammatik:** `param` (R2) und `arg` (§2).

- **Wo.** Optionen haben Funktionen und Methoden mit eigenem Namen und Rumpf, auch generische und `pub`-Funktionen anderer Module. Funktionsliterale, Funktionstypen, Varianten und Funktionen in `extern` haben keine, ebenso die eingebauten Funktionen.
- **Deklaration.** Optionen stehen hinter den Argumenten. Ein `mut`-Parameter ist immer ein Argument: Jeder Aufruf nennt den Ort, der sich ändert (R6).
- **Vorgabe.** Was als Default eines Feldes erlaubt ist (R5), ist es auch hier: Konstanten und Aufrufe ohne Wirkung (R13). Die Stelle gibt den Typ (`none`, `[]`, eine Variante ohne ihren `enum`). Die Vorgabe wird mit den Namen der Datei der Deklaration gelesen, auch denen ohne `pub`, nie mit denen des Aufrufers. Sie sieht weder andere Parameter noch `self`; wer davon abhängt, nimmt `?T` mit `none` und wählt den Wert im Rumpf. In einer generischen Funktion passt die Vorgabe zu jedem `T` (`none`, `[]`); sie legt `T` nie fest, das tun die Argumente, die geschriebenen Optionen und die Stelle des Aufrufs (R27).
- **Auswertung (R29).** Der Aufruf wertet aus, was er schreibt, von links nach rechts, so wie es dasteht; danach die Vorgaben der Optionen, die fehlen, in der Reihenfolge der Deklaration. Eine Vorgabe wird bei jedem Aufruf neu berechnet, der sie braucht, und bei keinem anderen. Bei `defer` (R23) gehört das Geschriebene zum `defer`, die Vorgaben werden berechnet, wenn der Aufruf läuft; weil sie keine Wirkung haben und nur Konstanten sehen, ist ihr Wert derselbe. Bricht eine Vorgabe ab, nennt die Meldung ihre Stelle in der Deklaration.
- **Als Wert (R26).** Der Funktionstyp einer Funktion mit Optionen hat nur ihre Argumente: `twice` mit `int twice(int x, int by = 2)` ist ein `int(int)`. Jeder Aufruf des Werts nimmt die Vorgaben. Wer eine Option setzen will, schreibt ein Literal: `int x: twice(x, by: 3)`.
- **Struct mit Optionen.** Ein struct mit Feld-Defaults als Argument bleibt erlaubt und lohnt sich, wo dieselben Einstellungen durch mehrere Funktionen gehen. Für eine einzelne Funktion sind Optionen der Weg.

**Meldungen zur Deklaration**, je eine:

- `R25.option_order` am Argument, das hinter einer Option steht. Der Hinweis ist die Parameterliste mit den Argumenten zuerst, ohne Fix: In Aufrufen ohne Namen tauschten die Werte sonst ihre Plätze. Aufrufe dieser Funktion melden nichts weiter.
- `R25.mut_option` am `mut` eines Parameters mit Vorgabe. Aufrufe, die diese Option setzen, melden nichts weiter.
- `R25.default_reads_param` am Namen eines Parameters oder an `self` in einer Vorgabe.
- `R25.default_effect` an einem Aufruf mit Wirkung in einer Vorgabe.
- `R25.no_options` am `=` hinter einem Parameter eines Funktionsliterals, eines Funktionstyps, einer Variante oder einer Funktion in `extern`.

**Meldungen zum Aufruf**, höchstens eine je Aufruf:

- `R25.option_without_name` am ersten Wert hinter den Argumenten, der keinen Namen hat. Passen alle diese Werte zu den Optionen, die in der Deklaration an ihrem Platz stehen, schreibt der Fix die Namen davor. Sonst nennt der Hinweis die Optionen, ohne Fix.
- `R25.named_argument` am Namen eines Arguments. Steht jedes Argument an seinem Platz, entfernt der Fix die Namen; sonst ist der Hinweis der Aufruf in der richtigen Reihenfolge, ohne Fix. Dieselbe ID haben Namen am Aufruf eines Funktionswerts und einer eingebauten Funktion.
- `R25.option_first` an einem Argument hinter einer Option. Hinweis und Fix: die Argumente zuerst.
- `R25.unknown_option` an einem Namen, den kein Parameter hat, mit dem ähnlichsten Namen oder der Liste der Optionen als Hinweis.
- `R25.option_twice` am zweiten Namen derselben Option.
- Fehlt ein Argument, ist es `R8.arg_count` am Aufruf; hat die Funktion Optionen, nennt die Meldung das Argument, das fehlt.

Der Fix von `option_first` fällt weg, wenn die Liste über mehrere Zeilen geht oder einen Kommentar enthält.

```dif
const int PORT = 443

str connect(str host, int port = PORT, bool tls = true): "{host}:{port} tls={tls}"

void main() {
	print(connect("a.de"))
	print(connect("a.de", tls: false))
	print(connect("a.de", tls: false, port: 80))
	print(["b.de", "c.de"].map(connect))
}
```

Ausgabe:

```
a.de:443 tls=true
a.de:443 tls=false
a.de:80 tls=false
["b.de:443 tls=true", "c.de:443 tls=true"]
```

```dif error R25
str connect(str host, int port = 443, bool tls = true): "{host}:{port} {tls}"

void main(): print(connect("a.de", 8080))
```

```
main.dif:3:36: error[R25]: `port` is an option of `connect`, so its value needs the name
  hint: connect("a.de", port: 8080)
```

```dif error R25
str connect(str host, int port = 443): "{host}:{port}"

void main(): print(connect(host: "a.de"))
```

```
main.dif:3:28: error[R25]: `host` is an argument of `connect`, so its value stands without the name
  hint: connect("a.de")
```

### R26 — Funktionswerte

**Regel.** Ein Funktionswert hat den Typ `R(T1, T2)` und wird geschrieben wie eine Funktion ohne Namen und Rückgabetyp: `T1 a, T2 b: wert` oder `T1 a, T2 b { … }`, ohne Parameter `(): wert`; den Rückgabetyp legt die Stelle fest, sonst der Wert. Ein Literal ist ein Wert wie jeder andere: es steht als Argument, in einer Variable, einem Feld, einem Element einer Liste oder einer Map und als Rückgabewert, und lebt, solange ein Wert es hält. Beim Auswerten nimmt es eine Momentaufnahme (eine Kopie) jedes Namens ringsum, den es benutzt, und ändert nie etwas ringsum. `return` und `try` darin beenden das Literal. Benannte Funktionen und Varianten-Konstruktoren haben keine Umgebung und sind ebenso gewöhnliche Werte (unten, „Funktionswerte speichern“). Ändert ein Funktionswert einen Parameter, steht `mut` in seinem Typ.

```ebnf
func_type   = type "(" [ ftype_param { "," ftype_param } [ "," ] ] ")" ;   (* überall, wo ein Typ steht, R2 *)
ftype_param = [ "mut" ] type ;
func_lit    = short_params ( ":" gives | block )      (* überall, wo ein Ausdruck steht, §2 *)
            | type "(" [ lit_param { "," lit_param } [ "," ] ] ")" block ;
short_params = "(" ")" | lit_param { "," lit_param } ;
gives       = expr | assign | discard ;
lit_param   = [ "mut" ] type IDENT ;
```

**Grammatik:** `func_type`, `func_lit` hier; `param` (R2), `arg` (§2), `block` (R3).

Teil 2d legt fest, was zu M2 gehört: Literale an Aufrufen, Funktionstypen als Typ eines Parameters, die Methoden aus §4.7. Teil 3 hebt die Einschränkung auf: Funktionen in Variablen, Feldern und Listen (unten, „Funktionswerte speichern“); eigene Generics (R27) sind eine eigene Regel; Funktionstypen in `extern`-Deklarationen und C-Callbacks (R24) folgen mit einer späteren Scheibe. An einen Funktionstyp passt ein Literal, eine benannte Funktion, ein Varianten-Konstruktor oder jeder Wert dieses Typs; bei einer generischen Funktion oder einem Konstruktor eines generischen `enum` legt der Funktionstyp die Typparameter fest (R27).

**Literal.**

- **Alte Form.** Bis 0.3 durfte ein Literal seinen Rückgabetyp vorn nennen: `?int(Person p) { return none }`. Der Parser liest sie weiter in den Syntaxbaum, der Checker meldet sie als `R26.literal_return_type` (unten). **Erkennung.** Ein Ausdruck hat diese Form, wenn es mit `X (` beginnt, direkt danach `mut` oder ein `type` mit Namen (`int x`, `mut int x`) steht oder die Klammer leer ist, und hinter der `)` ein `{` folgt. „Dieselbe Zeile“ heißt dabei die Zeile im Quelltext: in Klammern erzeugt der Lexer kein Zeilenende (§1.3), die Regel prüft die physische Zeile. Die Form entscheidet so: `mut` oder `type Name` nach der `(` ist nur bei einem Literal möglich (ein Ausdruck, `int x` ist keiner); beginnt `X` mit `?`, `[` oder `map[` oder ist ein eingebauter Typname, ist es immer ein Literal. `Name() { … }` mit einem Namen und leerer Klammer ist ein Literal ohne Parameter mit dem Rückgabetyp `Name`; der Parser braucht dafür keinen Namen aufzulösen. `Name(x) { … }` mit Ausdrücken und `Name() { … }` einer Funktion sind die alte Form des Blocks (unten, `R26.block_argument`), `T(x)` ohne `{` die Umwandlung (R31).
- Sein Typ ist `R(T1, T2)`; er muss dem Funktionstyp des Parameters genau gleichen: Rückgabetyp, Parametertypen und `mut` (Namen zählen nicht). Sonst `R8` am Literal, Meldung `` expected bool(int), found int(int) ``, ohne Hinweis. In Meldungen stehen Funktionstypen so: `bool(int)`, `void(mut App, Msg)`, `int|ParseErr(int)`.
- Der Rumpf ist ein eigener Funktionsrumpf (R3, R8): `return` verlässt nur das Literal und liefert einen `R`; ein Literal mit Rückgabetyp endet auf jedem Weg mit `return` und Wert, sonst `R8` am ersten Zeichen des Literals, Meldung `` the literal does not return a value on every path ``, Hinweis `end it with return, e.g. return false` (wie bei Funktionen mit `0`, `false`, `""` oder `…`). `try` gilt für das Literal wie für eine Funktion (R12): es ist `R12`, wenn der Rückgabetyp `R` kein `T|E` oder `?T` ist; ein Fehler beendet nur das Literal, nicht die Funktion ringsum. `break` und `continue` sehen keine Schleife außerhalb des Literals: sie sind dort `R11` (`` `break` outside a loop ``), auch wenn das Literal in einer Schleife steht.
- **Namen.** Parameter und Variablen des Literals folgen R4 ohne Ausnahme: ein Name, der an dieser Stelle schon gilt (auch ein Parameter der umgebenden Funktion oder eines äußeren Literals), wird nicht noch einmal deklariert. Literale dürfen in Literalen stehen; ein inneres sieht die Namen aller äußeren.

**Literal ohne Rückgabetyp.**

- **Form.** Ein Typ und ein Name nebeneinander (`Item a`) sind nie ein Wert; folgt ihnen `:` oder `{`, ist es ein Literal: `items.map(Item a: a.name)`, `items.sort_by(Item a, Item b: a.amount > b.amount)`, `(): save()`. Jeder Parameter nennt seinen Typ, auch mit `mut` davor (`mut App a: a.n += 1`). In einer Kopfzeile steht es wie jedes Literal in den Klammern eines Aufrufs.
- **Rumpf.** Hinter `:` steht in derselben Zeile der Wert, den das Literal zurückgibt; gibt es nichts zurück, ein Aufruf, eine Zuweisung oder `_ = f()`. Bei `void|E` darf beides stehen (R3). Der Wert reicht bis zum Komma, zur Klammer oder zum Ende der Zeile. Mehrere Anweisungen stehen in `{ }` ohne `:` davor und geben mit `return` zurück. `: return x`, `: {` und ein leerer Rumpf sind `R3` wie bei Funktionen; hinter `:` ist `{` eine Map.
- **Rückgabetyp.** Ein Literal nennt ihn nie. Er kommt von der Stelle: vom Funktionstyp der Variable, des Parameters, des Felds oder Elements. Der Wert im Rumpf hat damit selbst eine Stelle, `?int(str) f = str s: none` ist gültig. `map` und generische Funktionen mit einem Parameter wie `B(A) f` reichen ihre eigene Stelle durch: `[]f64 a = xs.map(int x: 1)` und `[]?int a = conv(xs, int x: none)` sind gültig, und ein Wert, der nicht passt, ist `R8` am Wert. Dasselbe tut ein anderes Argument, das den Typparameter festlegt (R27). Legt ihn weder Stelle noch Argument fest, ist es der Typ des ersten zurückgegebenen Werts; hat der keinen eigenen, bleibt es dessen Fehler. `print(xs.map(int n: none))` ist `R12`, Hinweis `declare a variable with the type first, for example []?int xs = xs.map(int n: none)`; ebenso bei `[]` und `{}`.
- **Gestrichen: Rückgabetyp vorn.** `f64(int x) { return 1 }` ist `R26` am Literal, ID `R26.literal_return_type`; der Hinweis zeigt das Literal ohne ihn (`write Item a: a.n > 2`, bei längerem Rumpf `write Item a { … }`). `dif fix` streicht ihn, wo das Programm danach dasselbe bedeutet: es ist gültig, jeder Ausdruck darin behält seinen Typ und jeder Aufruf seine Instanz. Sonst fehlt eine Stelle, die den Typ nennt (`print(xs.map(f64(int x) { return 1 }))`); dann gibt es keinen Fix, und der Hinweis lautet `declare a variable with the type first and write int x: 1 there`. Den Fehler bekommt nur ein Programm ohne andere Fehler. In generischem Text gilt die Prüfung für die Deklaration und alle ihre Instanzen zusammen. Können in einer Anweisung mehrere Typen einzeln weg, aber nicht zusammen, bekommt nur ein Teil von ihnen den Fix.
- **Zweig.** Auf der letzten Zeile eines Zweigs (R15) ist `int x: x + 1` oder `int x { … }` der Wert, keine Deklaration.

  **Erlaubt**, auch wo er nicht nötig wäre, ist er in drei Schreibweisen, die ohne ihn anders oder gar nicht gelesen würden oder ihr Layout verlören: wo das Literal allein der Wert eines Zweigs oder eines `case` ist (`case 1: int(int x) { return x }`; auf einer eigenen Zeile wäre `int x { … }` eine Deklaration), bei einem Zeilenumbruch zwischen den Parametern und mit einem Kommentar im Kopf.
- **Fehlender Typ.** `xs.map(n: n + 1)`, auch bei einer eigenen Funktion mit einem Funktionswert als letztem Parameter (`two(1, a, b: a < b)`), und `int a, b: a < b` sind `R2` am Parameter, Meldung `` the parameter `n` of this function literal has no type ``, Hinweis `write int n: …` mit den Typen der Stelle. Steht hinter `:` ein Wert, wo nichts zurückgegeben wird, ist es `R8`, Meldung `` `x` is a value, but nothing is returned here: a call or an assignment stands behind this `:` ``.

```dif
struct App {
	int n
}

struct Button {
	str label
	void(mut App) click
}

void main() {
	[]int xs = [3, 1, 2]
	xs.sort_by(int a, int b: a > b)
	print(xs.map(int x: "<{x}>").join(" "))
	App app = App{n: 1}
	Button b = Button{label: "+", click: mut App a: a.n += 1}
	void(mut App) click = b.click
	click(mut app)
	click = mut App a {
		print("{a.n} back to 0")
		a.n = 0
	}
	click(mut app)
	void() done = (): print("done with {app.n}")
	done()
}
```

Ausgabe: `<3> <2> <1>`, `2 back to 0`, `done with 0`.

```dif error R2
void main() {
	[]int xs = [2, 1]
	xs.sort_by(int a, b: a < b)
	print(xs)
}
```

```
main.dif:3:20: error[R2]: the parameter `b` of this function literal has no type
  hint: every parameter has its own: int a, int b
```

**Funktionstypen als Parameter.**

- Ein Funktionstyp `R(T1, mut T2)` steht, wo ein Typ steht: Parameter (`void times(int n, void() body)`), Variable, Feld, Rückgabetyp, Elementtyp (Teil 3, unten). Ein `?` oder `|E` vor der Klammer gehört zum Rückgabetyp `R`; `void` darf der Rückgabetyp sein.
- Im Rumpf ruft man einen solchen Parameter auf oder gibt ihn weiter: `body()`, `f(x)`, `each(xs, f)`. Aufruf und Argumente folgen den Regeln für Funktionen (R6, R8): `` `f` takes 1 argument, found 2 ``, `mut` am Argument genau dort, wo der Typ es verlangt; ein `mut` im Funktionstyp zählt für R6 als Änderung des Orts, auch wenn kein Rumpf zu sehen ist. Sonst ist er ein Wert wie jeder andere (Teil 3, unten).
- **Benannte Funktionen und Konstruktoren.** An der Stelle eines Funktionstyps darf statt eines Literals der Name einer Funktion oder ein Varianten-Konstruktor stehen (`xs.filter(is_even)`, `xs.map(Shape.Box)`); sein Typ ist der der Deklaration (`bool(int)`, `Shape(int)`, mit `mut` wie dort) und muss genau passen (`R8` wie beim Literal). Für die Wirkung (R13) zählt die übergebene Funktion wie ein Literal. Der Name einer Funktion ist auch sonst ein Wert dieses Typs (`_ = is_even`, Variable, Feld, `return`); eine Methode ist keiner (Teil 3, unten).
- Ein Aufruf eines Funktionsparameters zählt als Wirkung (R13); ein Ergebnis, das nicht `void` ist, wird verwendet oder mit `_ =` verworfen.

**Kein Block-Argument.**

- Ein Block `{ … }` hinter dem Aufruf, `times(3) { … }`, ist kein Argument. Die Form wurde in M3b gestrichen; ein Funktionsliteral steht in den Klammern: `times(3, () { … })`. Der Parser liest die alte Form weiter in den Syntaxbaum (ein `{` in der Zeile der `)` eines Aufrufs außerhalb einer Kopfzeile); der Checker meldet sie genau einmal, `R26` an dem `{`, ID `R26.block_argument`, Meldung `` the block after the call of `…` is not an argument ``, Hinweis `` pass a function literal: times(3, () { … }) `` (mit dem Aufruf des Programms und dem Funktionstyp des letzten Parameters). Sie gilt als Anweisung, als Ausdruck (`sum += try retry(2) { … }`) und für `run() { … }`, bei jedem Aufruf: Funktion, Methode, Funktionswert, eingebaute Funktion, Umwandlung, Struct-Konstruktor, Variante, generische Funktion. Der Block zählt nicht als Argument: der Checker prüft den Aufruf genau wie ohne den Block, mit denselben Meldungen, und `R26` kommt dazu (`show(1, 2) { … }` mit `show(int n)`: `R8`, `found 2`; `show() { … }`: `found 0`; `show("x") { … }`: `R8.type_mismatch`; `E.B() { … }`: `R8.variant_no_values`); kein Hinweis zeigt den Block als Argument. Die eine Ausnahme: fehlt dem Aufruf genau sein letzter Parameter und hat dieser einen Funktionstyp (`times(3) { … }` mit `times(int n, void() body)`), steht der Block für das Funktionsliteral, das ihn ersetzt. Dann stimmt die Zahl, ein Typargument, das das Literal nennen würde, fehlt nicht, und der Aufruf gilt als Aufruf mit Wirkung (R13); den Fix trägt `R26`, wenn der Funktionstyp keine Parameter hat und das Literal zuletzt stehen kann (nicht hinter einem benannten Argument). Ein unbekannter Parametertyp ist kein Funktionstyp. Der Block selbst wird nicht geprüft.
- **Fix.** Der Fix ersetzt den Text von der `)` des Aufrufs bis zur schließenden `}` durch `, () {<Rumpf unverändert>})`, bei einem Aufruf ohne Argumente ohne das Komma: `run(() { … })`. Bei einem generischen Aufruf steht der Rückgabetyp davor, denn ein Typparameter kann ihn vom Literal bekommen (`pick(1.5, f64() { … })`); `dif fix` entfernt ihn danach, wo er nicht nötig ist. Steht die `)` nach einem abschließenden Komma allein in ihrer Zeile, bleibt ihre Einrückung vor dem Literal stehen und kein zweites Komma kommt dazu; der Hinweis schreibt bei einem Aufruf über mehrere Zeilen `Name(…, () { … })`. Ist der Aufgerufene unbekannt oder der letzte Parameter kein Funktionstyp ohne Parameter (auch bei falscher Argumentzahl), gibt es dieselbe Meldung ohne Fix, mit dem Hinweis `pass a function literal: T x { … }`; bei einem unbekannten Aufgerufenen kommt die Meldung `R4` dazu.
- **`Name() { … }`.** Der Parser liest es immer als Literal ohne Parameter mit dem Rückgabetyp `Name`. Benennt `Name` einen Typ (`struct`, `enum`), bleibt es ein Literal; benennt es eine Funktion oder Methode, ist es die alte Form und `R26.block_argument` kommt mit dem Fix `Name(() { … })`, nicht `R4.unknown_type`. Das gilt auch für den Namen einer Modulfunktion (`os.exit() { … }`, `io.eprint() { … }`) und für den einer generischen Funktion (`apply() { … }`; stehen dort noch Typargumente, kommt ihre eigene Meldung `R27` hinzu); die Zahl der Argumente zählt dort wie bei jedem Aufruf ohne den Block.
- **Kopfzeilen** (R3): im Kopf von `if`, `while`, `for` und `switch` beendet ein `{` außerhalb von Klammern den Kopf, wie beim Struct-Literal. Ein Literal steht in den Klammern seines Aufrufs und ist darum im Kopf überall erlaubt: `if xs.any(int x: x > 1) {`. Ein Aufruf, dem ein Argument fehlt, ist im Kopf ein `R8` über die Argumentzahl.
- **Kanonisch.** Klammern, die nichts mehr bewirken, entfernt `dif fmt` (R3); notwendige bleiben, es entfernt nie nur Klammern, die ein Struct- oder Map-Literal im Kopf schützen. Ein Rumpf aus genau einer Anweisung steht hinter `:`, wenn die Zeile dann höchstens 100 Zeichen lang ist, sonst mehrzeilig in Klammern (§0.3b). Den überflüssigen Rückgabetyp eines Funktionsliterals entfernt `dif fix` (`R26.literal_return_type`, oben), auch in verschachtelten. Nennt ihn nur der Wert, behält `dif fmt` dort `some` und den Namen des `enum` (`Seat(int x) { return Seat.Taken }`), damit `dif fix` ihn auch danach findet; beide Reihenfolgen enden im selben Text. Aus dem Ergebnis `Item a { return a.n > 1 }` macht `dif fmt` `Item a: a.n > 1`.

**Umgebung: Werte einfangen (R6).**

- Ein Literal sieht alle Namen, die an seiner Stelle gelten (Variablen, Parameter, in einer Methode `self` der Methode, die Namen äußerer Literale), nicht ein eigenes `self`. Es **fängt ein**: beim Auswerten des Literals, also wenn der Aufruf seine Argumente auswertet (links nach rechts, mit den anderen Argumenten), wird jeder benutzte Name in seinen Wert kopiert. Der Rumpf liest nur diese Kopien, nie den Ort ringsum: eine Zuweisung zwischen zwei Aufrufen ändert ein Literal, das schon eingefangen hat, nicht; ein neu ausgewertetes Literal sieht den neuen Wert. Ein inneres Literal fängt auch ein, was es von äußeren Literalen benutzt; das äußere fängt es dann ebenfalls ein. `const`-Namen und Funktionen werden nicht eingefangen.
- Kopieren ist billig und wie überall Copy-on-Write (R5); eine Kopie eines Griffs (R5) ist derselbe Griff. Ein benutztes Feld `p.x` fängt das ganze `p` ein; eingefangen wird mit einem Zählerschritt, nie mit einer tiefen Kopie (Copy-on-Write). Ein Literal in einer Schleife fängt bei jeder Auswertung neu ein. Darum geht, was eine Wirkung auf etwas außerhalb braucht, über einen Griff: `conn.transaction(() { try conn.debit(from, amount) })` oder `page.list((): page.li(…))` (PLAN §4.10); wer eine Zahl oder Liste ringsum ändern will, schreibt eine `for`-Schleife oder gibt sie als Parameter hinein.
- Ein Literal **ändert nie** etwas ringsum, ohne Ausnahme: jede Änderung an einem eingefangenen Namen ist `R6` (Regel und Meldung: R6, Teil 2d). Es braucht darum kein `mut` am Literal, und für „Keine Aliase“ (R6) zählt es nicht.
- Die Parameter des Literals sind Kopien wie bei Funktionen (R5, R6); `mut` steht nur, wo der Funktionstyp es verlangt. Ein `mut`-Parameter des Literals ändert den Ort, den der Funktionsrumpf mit `f(mut x)` übergibt, nicht einen Namen ringsum.
- **Wirkung** (R13): ein Literal hat eine Wirkung, wenn sein Rumpf eine hat (`print`, Aufruf mit Wirkung, Methode auf einem Griff); ein Aufruf hat sie, wenn die Funktion oder eines seiner Literale sie hat. So darf `xs.any(int x { print(x) … })` als Anweisung stehen, `xs.filter(int x: x > 1)` nicht.
- **Lebendigkeit** (R6): was das Literal liest, gilt am Aufruf als gelesen (die Kopie entsteht dort).
- Aliasregel: entfällt für Literale (R6, Teil 2d).

**Funktionswerte speichern.** Ein Literal ist ein Wert aus Funktion und eingefangenen Kopien (in C ein Paar aus Code-Zeiger und gezählter Umgebung; eine benannte Funktion hat eine Umgebung ohne Werte). Eine Kopie des Werts zählt den Zähler der Umgebung hoch, die Freigabe zählt herunter und gibt die eingefangenen Werte beim letzten Besitzer frei.

- **Gleichheit** (R28): zwei Funktionswerte sind gleich, wenn sie von derselben Quelltextstelle stammen (Datei, Zeile und Spalte des Literals; bei einer benannten Funktion dieselbe Funktion) und alle eingefangenen Werte gleich sind. Ein Literal ist nie gleich einer benannten Funktion.
- **Textform** (R28): ein Literal `fn@main.dif:12:5` (Pfad wie in Meldungen, Zeile und Spalte seiner Stelle, also genau die Stelle, die auch die Gleichheit meint); eine benannte Funktion oder ein Varianten-Konstruktor ihr Name (`add`, `Shape.Box`).
- **Keine Zyklen:** ein Literal fängt Werte ein, die beim Auswerten schon existieren, und kann sich nie selbst enthalten; ein Wert verweist nie auf einen späteren. Darum kommen Funktionswerte ohne GC aus.

**Teil 3 ergänzt** (Funktionswerte speichern). Hebt die Einschränkungen von M2 auf: Funktionstypen und Literale stehen überall, wo ein Wert stehen darf; `R26.function_not_value` gilt nur noch für Methoden .

```ebnf
base_type = prim_type | list_type | map_type | named_type | func_type ;   (* ergänzt R2 *)
func_type = type "(" [ ftype_param { "," ftype_param } [ "," ] ] ")" ;
elem_type = [ "?" ] base_type | "(" type ")" ;   (* Klammern auch, wenn der Elementtyp ein `func_type` ist: [](int(int)) *)
```

- **Wo.** Ein Funktionswert darf in einer Variable, einem Feld, einem Element einer Liste oder einer Map (auch als Schlüssel), als Wert von `?T` und `T|E`, als Rückgabewert und als Argument stehen. `int(int)` ohne Klammern in einem Elementtyp wäre die Funktion mit dem Rückgabetyp `[]int`; darum steht eine Liste von Funktionen als `[](int(int))` und eine Map als `map[str](int(int))` (dieselbe Klammerregel wie bei `|E`, R2). Ein `?` vor `R(…)` gehört zum Rückgabetyp; ein optionaler Funktionswert steht darum als `?(void())`, und `?void()` ist die Funktion mit dem Rückgabetyp `?void` (`R12`). Ein Funktionstyp ist `R(T1, mut T2)` wie in Teil 2d, ohne Namen und ohne Defaults (R25).
- **Wert.** Ein Literal wird ausgewertet, wo es steht, und ist dann ein Wert aus Funktion und den eingefangenen Kopien (Teil 2d, „Umgebung“). Wer es ablegt, legt diese Kopien ab; später geänderte Variablen ringsum ändern den gespeicherten Wert nie. Eine Kopie eines Griffs ist derselbe Griff (R5): eine Wirkung auf einen Griff sieht, wer den Griff hält. Der Wert eines Funktionstyps wird kopiert wie jeder Wert (Zähler, Copy-on-Write); es gibt keinen Wert „keine Funktion“ ohne `?` (`?(void()) cb = none`).
- **Aufruf.** `f(x)` ruft den Wert, den `f` benennt; ebenso `h.on_press(x)` (Feld) und `ops[0](3)` (Element). Ein Feld und eine Methode eines Typs heißen nie gleich (R4). `mut` am Argument genau dort, wo der Funktionstyp es verlangt. Zuweisen, Vergleichen und Ausgeben folgen R28, Teil 2d.
- **Methoden** sind keine Werte: `Point.moved` oder `p.moved` ohne Aufruf ist `R26` am Ausdruck, Meldung `` `Point.moved` is a function and can only be called or passed as an argument `` (bei `p.moved` nur mit dem Namen der Methode), ohne Hinweis (Vorschlag, offen: wer eine Methode ablegen will, schreibt ein Literal `Point(int dx) { … }`).
- **Rekursion.** Ein Name gilt erst hinter seiner Deklaration (R4); ein Literal, das seine eigene Variable aufruft, sieht sie nicht: `R4`, Meldung `` unknown name `fact` ``, Hinweis `a function literal cannot call itself; use a named function`. Rekursion geht über eine benannte Funktion (auch gespeichert) oder über einen Funktionsparameter, der den Wert hält.
- **R13.** Der Aufruf eines gespeicherten Funktionswerts als Anweisung hat eine Wirkung, wie der eines Funktionsparameters, und gibt der aufrufenden Funktion ebenfalls eine, weil Feld, Liste und Variable nicht sagen, was der Wert tut. Ein Ergebnis, das nicht `void` ist, wird verwendet oder mit `_ =` verworfen. (Vorschlag, offen: Funktionstypen tragen keine Wirkung; sonst bräuchte jeder Funktionstyp eine Markierung `pure`/`effect`.)
- **R6.** Das Speichern ändert nichts an „ein Literal ändert nie etwas ringsum“; ein `mut`-Parameter im Typ bleibt Pflicht für jede Änderung eines Arguments. Ein Aufruf über ein Feld mit `mut` im Typ braucht einen Ort für das Argument wie bei einer Funktion.
- **Keine Zyklen** gilt unverändert: ein Wert verweist nur auf frühere. Auch eine Liste von Funktionen, die sich gegenseitig aufrufen, geht nur über benannte Funktionen.

```dif
struct Button {
	str label
	void() on_press
}

int double(int n): n * 2
int triple(int n): n * 3

void main() {
	int n = 3
	Button b = Button{label: "ok", on_press: (): print(n)}
	n = 4
	b.on_press() // gibt 3 aus: die Kopie von n entstand bei der Auswertung
	print(n)     // 4
	[](int(int)) ops = [double, triple]
	print(ops[1](5))        // 15
	print(ops[0] == double) // true
}
```

Ausgabe: `3`, `4`, `15`, `true`.

```dif error R4
void main() {
	int(int) fact = int n {
		if n <= 1 {
			return 1
		}
		return n * fact(n - 1)
	}
	print(fact(5))
}
```

```
main.dif:6:14: error[R4]: unknown name `fact`
  hint: a function literal cannot call itself; use a named function
```

```dif
void times(int n, void() body) {
	for int i in range(n): body()
}

int sum_with([]int xs, int(int) f) {
	int total = 0
	for int x in xs: total += f(x)
	return total
}

void main() {
	times(3, (): print("hi"))
	int factor = 10
	print(sum_with([1, 2, 3], int x: x * factor))
	factor = 100
	print(sum_with([1, 2, 3], int x: x * factor))
}
```

Ausgabe: `hi`, `hi`, `hi`, `60`, `600`.

```dif
enum ParseErr {
	Negative(int n)
}

int|ParseErr check(int n) {
	if n < 0: return err Negative(n)
	return n
}

void main() {
	[]int xs = [1, -2, 3]
	[](int|ParseErr) rs = xs.map(int x {
		int v = try check(x)
		return v * 2
	})
	print(rs)
	if xs.any(int x {
		if x < 0: return true
		return false
	}) {
		print("has negative")
	}
}
```

Ausgabe: `[ok(2), err(ParseErr.Negative(-2)), ok(6)]`, `has negative`.

Ein Literal liest die Kopie von vor dem Aufruf: während `sort_by` die Liste umordnet, sieht das Literal `xs` noch wie zuvor (`xs[0]` ist immer `3`):

```dif snippet
[]int xs = [3, 1, 2]
xs.sort_by(int a, int b: a < b && xs[0] == 3)
print(xs)
```

Ausgabe: `[1, 2, 3]`.

Ein Literal steht auch ohne Aufruf, etwa in einer Variable:

```dif
void main() {
	bool(int) big = int x: x > 1
	print(big(2))
}
```

Ausgabe: `true`.

```dif
enum Shape {
	Dot
	Box(int size)
}

bool is_even(int n): n % 2 == 0

void main() {
	[]int xs = [1, 2, 3, 4]
	print(xs.filter(is_even))
	print(xs.map(Shape.Box))
}
```

Ausgabe: `[2, 4]`, `[Shape.Box(1), Shape.Box(2), Shape.Box(3), Shape.Box(4)]`.

Der Name einer Funktion ist ein Wert; eine Methode nicht:

```dif
bool is_even(int n): n % 2 == 0

void main() {
	bool(int) f = is_even
	print(f(4))
}
```

Ausgabe: `true`.

```dif error R26
struct Point {
	int x
}

int Point.get() {
	return self.x
}

void main() {
	_ = Point.get
}
```

```
main.dif:10:6: error[R26]: `Point.get` is a function and can only be called or passed as an argument
```

`Name() { … }` mit einem Typ ist ein Literal (hier mit dem Typ `Shape`), ein Literal ohne Parameter steht auch als Argument einer Funktion (`one`):

```dif
enum Shape {
	Dot
	Box(int size)
}

int one(void() body) {
	body()
	return 1
}

int plus(int n): n + 1

void main() {
	print([1, 2].map(int n: Shape.Box(n)))
	print(plus(one((): print("hi"))))
}
```

Ausgabe: `[Shape.Box(1), Shape.Box(2)]`, `hi`, `2`.

Ein Funktionstyp mit `mut`: das Literal trägt es ebenfalls, der Aufruf `f(mut x)` ändert `x`:

```dif
void apply_to(mut int x, void(mut int) f): f(mut x)

void main() {
	int n = 1
	apply_to(mut n, mut int v: v += 10)
	print(n)
}
```

Ausgabe: `11`.

```dif error R8
bool ready(bool() check) {
	return check()
}

void main() {
	if ready() {
		print("go")
	}
}
```

```
main.dif:6:5: error[R8]: `ready` takes 1 argument, found 0
```

```dif error R8
void main() {
	[]int xs = [1, 2, 3]
	print(xs.filter(int(int x) { return x }))
}
```

```
main.dif:3:18: error[R8]: expected bool(int), found int(int)
```

```dif error R26
void times(int n, void() body) {
	for int i in range(n) {
		body()
	}
}

void main() {
	times(3) {
		print("hi")
	}
}
```

```
main.dif:8:11: error[R26]: the block after the call of `times` is not an argument
  hint: pass a function literal: times(3, () { … })
```

Fix: `dif fix` macht daraus `times(3, () { … })`.

```dif error R26
struct Item {
	int n
}

void main() {
	[]Item items = [Item{n: 1}, Item{n: 3}]
	print(items.filter(bool(Item a) { return a.n > 2 }))
}
```

```
main.dif:7:21: error[R26]: this function literal names its return type `bool`, but a literal never does
  hint: write Item a: a.n > 2
```

Fix: `dif fix` macht daraus `items.filter(Item a { return a.n > 2 })`, `dif fmt` danach `items.filter(Item a: a.n > 2)`. `print(items.map(f64(Item a) { return 1 }))` hat keinen Fix: ohne `f64` wäre es eine Liste von `int`. Von Hand wird daraus `[]f64 ones = items.map(Item a: 1)`.

```dif error R26
void main() {
	[]int xs = [1, 2, 3]
	print(xs.filter() {
		return true
	})
}
```

```
main.dif:3:20: error[R26]: the block after the call of `xs.filter` is not an argument
  hint: pass a function literal: T x { … }
```

```dif error R6
void main() {
	[]int xs = [3, 1, 2]
	xs.sort_by(int a, int b {
		xs.push(a)
		return a < b
	})
	print(xs)
}
```

```
main.dif:4:3: error[R6]: the change to `xs` is lost: `xs` is a copy
  hint: a function literal sees a copy; return the value or use a for loop
```

```dif error R6
void main() {
	[]int xs = [3, 1, 2]
	int last = 0
	[]int big = xs.filter(int x {
		last = x
		return x > 1
	})
	print(big)
	print(last)
}
```

```
main.dif:5:3: error[R6]: the change to `last` is lost: `last` is a copy
  hint: a function literal sees a copy; return the value or use a for loop
```

```dif error R4
void main() {
	[]int xs = [1, 2, 3]
	int x = 2
	print(xs.filter(int x: x > 1))
}
```

```
main.dif:4:22: error[R4]: `x` is already declared at main.dif:3:6
  hint: names are not redeclared inside their block; choose another name
```

```dif error R11
void main() {
	[]int xs = [1, 2, 3]
	for int n in range(2) {
		if xs.any(int x {
			if x > n {
				break
			}
			return false
		}) {
			print(n)
		}
	}
}
```

```
main.dif:6:5: error[R11]: `break` outside a loop
```

### R27 — Generics

**Regel.** Typparameter stehen in eckigen Klammern hinter dem Namen; die Argumente legen sie fest, und was sie offenlassen, kommt aus der Stelle wie bei `none`, `[]` und `{}`. Typargumente stehen nur in Typen (`Pair[int, str]`), nie an einem Aufruf, einer Variante oder einem Funktionswert. Jede Instanz wird eigener Code. Die einzige Einschränkung ist `ordered`; sie steht vor dem Typparameter wie ein Typ vor dem Namen: `[ordered T]`.

**Teil 3 ergänzt:**

```ebnf
func_decl   = type IDENT [ tparams ] "(" [ params ] ")" func_body ;   (* ersetzt `func_decl` aus R2 *)
struct_decl = "struct" IDENT [ tparams ] "{" … "}" ;              (* Rest wie R5 *)
enum_decl   = "enum" IDENT [ tparams ] "{" … "}" ;                (* Rest wie R10 *)
method_decl = type recv "." IDENT "(" … ")" func_body ;           (* ersetzt `method_decl` aus R7 *)
recv        = IDENT [ "[" IDENT { "," IDENT } "]" ] ;             (* Pair[A, B]: bindet A und B für die Methode *)
tparams     = "[" tparam { "," tparam } [ "," ] "]" ;
tparam      = [ "ordered" ] IDENT ;                               (* die Einschränkung vor dem Namen *)
targs       = "[" type { "," type } "]" ;
named_type  = IDENT [ "." IDENT ] [ targs ] ;                     (* ergänzt R2: Pair[int, str]; nur hier stehen targs *)
```

- **Wo.** Funktionen, `struct`, `enum`; Methoden bekommen die Typparameter ihres Typs über `recv` und keine eigenen. Ein Typparameter an einer Methode selbst (`A Pair[A, B].left[X]()`) ist `R27`, Meldung `` the method `…` has its own type parameter `…`, but only its type can have one ``, Hinweis `write a function with the type parameter instead`. Eine leere Liste (`int one[]()`, `struct P[]`, `enum E[]`, auch an einer Methode) ist `R27` am `[`, Meldung `` `one[]` names no type parameter; remove `[]` ``, ohne Hinweis; `dif fix` entfernt die Klammern, außer zwischen ihnen steht ein Kommentar. Ein Typparameter ist ein Typname (R4) und gilt in der Deklaration; er darf keinen Namen verdecken (`R4`, `already declared`). Ein Typparameter, der nirgends vorkommt, ist `R27`, Meldung `` type parameter `T` is never used ``, Hinweis `remove it`. Der Name an `recv` darf von dem an der `struct` abweichen, die Zahl nicht (`R27`, Meldung `` `Pair` takes 2 type arguments, found 1 ``); Einschränkungen übernimmt die Methode von der `struct` und fügt keine hinzu.
- **Einschränkung.** `ordered` ist die einzige: sie erlaubt `<`, `<=`, `>`, `>=` und `sort`; `min` und `max` bleiben Methoden der Zahlen. Alles andere hat jeder Typ nach R28: `==`, `!=`, Ausgabe und `"{x}"`, `contains`, `index_of`, `count` und der Schlüssel einer Map gehen an jedem Typparameter ohne Einschränkung. `equal`, `hashable` oder `text` vor einem Namen (`[equal T]`) sind `R27` am Wort, Meldung `` `equal` is not a constraint: every type has it ``, Hinweis `remove it: T same[T](T a, T b)` (per `dif fix`); jedes andere Wort vor dem Namen ist `R27` mit Meldung `` `eq` is not a constraint ``, Hinweis `the only constraint is ordered`. Mehrere Einschränkungen an einem Parameter gibt es nicht.
- **Der Rumpf sieht nur, was `T` hat.** Ein Rumpf wird einmal gegen die Deklaration geprüft, nie gegen eine Instanz. Ein Wert vom Typ `T` darf, was jeder Typ darf (kopieren, `==`, Text, Schlüssel); `<` und was es braucht nur mit `ordered`; er hat nie Felder oder Methoden (`R8`, `has no field`). Sonst `R28` an der Operation, Meldung `` `>` needs `T` to be ordered ``, Hinweis `declare it: T biggest[ordered T](T a, T b)` (per `dif fix`).
- **Typ aus der Stelle.** Ein generischer Aufruf (`max(3, 5)`, `empty()`), eine Variante eines generischen `enum` (`Tree.Leaf(3)`, `Tree.Empty`) und eine generische Funktion als Wert (`max`, R26) bekommen ihre Typparameter so: zuerst aus den Typen der Argumente bzw. Werte (von einem Funktionsliteral zählen die Parameter; die Reihenfolge ist gleichgültig), dann, was diese offenlassen, aus der **Stelle**: dem Typ, den der Wert dort haben muss, und zuletzt aus dem Wert, den ein Funktionsliteral zurückgibt (R26). Stellen sind die Deklaration und die Zuweisung (`[]int xs = empty()`), `return`, das Argument eines Parameters (auch eines generischen, sobald dessen Typ feststeht), das Feld im Struct-Literal, der Wert einer Variante, das Element einer Liste oder Map mit bekanntem Typ und der andere Operand von `==` und `!=` (`t == Tree.Empty`), gleich auf welcher Seite er steht (`Tree.Empty == Tree.Leaf(3)`; sind beide generisch, ist der die Stelle, der den Typ des anderen festlegt; ein Literal ist keine); an einer Stelle `?T` oder `T|E` zählt `T` (R31). Hinter `try` und links von `??` zählt die Stelle des ganzen Ausdrucks, auch durch Klammern und verschachtelt (`try (try f())`, `try f() ?? g()`): `U x = try f(a)` leitet ab wie `U|E x = f(a)`. Sie legt nur Typparameter im Wert `T` von `?T` und `T|E` fest; einer, der nur im Fehlertyp steht (`T|E fail[T, E](T x)`), bleibt offen (`R27`), auch ohne `try` (`int|str r = fail(3)`). Keine Stelle haben `try f()` als Anweisung, `(try f()).len()`, `for … in try f()`, `print(try f())` und `try f()` als Operand, auch von `==` und `!=`; ein `if` oder `switch` in Klammern hinter `try` gibt sie nicht weiter. Für einen Funktionswert ist die Stelle ein Funktionstyp: `int(int, int) f = max`, `Tree[int](int) leaf = Tree.Leaf`. Ein Argument, das nur aus Literalen besteht, legt nichts fest, was die Stelle anders sagt: `f64 m = max(3, 5)` ist `max` mit `T` gleich `f64`; das gilt auch für einen generischen Aufruf mit solchen Argumenten als Argument (`f64 v = id(max(3, 5))`). Ein Argument mit eigenem Typ gewinnt; passt der Wert dann nicht an die Stelle, ist das `R8` wie bei jedem Wert. Abgeleitet wird nur innerhalb des Ausdrucks und seiner Stelle, nie über mehrere Anweisungen. `none` (R12), `[]` (R5, Teil 2c) und `{}` (R30) folgen derselben Regel.
- **Meldungen der Ableitung.** Typargumente an einem Aufruf, einer Variante oder einem Funktionswert (`empty[int]()`, `max[int](3, 5)`, `max[int]`) sind `R27` am `[`, Meldung `` `[int]` does not belong here: the compiler finds the type itself ``, Hinweis der Ausdruck ohne sie (`max(3, 5)`), per `dif fix` entfernt. Den Fix gibt es nur, wenn in der ganzen Anweisung jeder Ausdruck genau denselben Typ behält, sobald alle Typargumente an Werten zugleich entfallen, und die Anweisung keinen anderen Fehler hat. Bei `if`, `while`, `for` und `switch` ist das der Kopf (bei `else if` jede Bedingung für sich); der Rumpf eines Blocks zählt nicht dazu. Sonst bedeutete das Programm danach etwas anderes (`print(max[f64](3, 5) / 2)` druckt `2.5`, `print(max(3, 5) / 2)` `2`), und der Hinweis nennt eine Stelle: `declare a variable with the type first: f64 x = max(3, 5)`. Stehen nur Typargumente für die Typparameter da, die kein Parameter nennt (`conv[f64](3)` bei `Pair[[]R, U] conv[R, U](U x)`), zählen sie wie eine vollständige Liste; bei jeder anderen Zahl gibt es keinen Fix. Passt der Wert mit den Typargumenten nicht an seine Stelle, bleibt es bei dieser einen Meldung. Legt weder ein Argument noch die Stelle einen Typparameter fest, ist das `R27` am Namen, Meldung `` cannot infer `T` for `empty`: no place names the type ``, Hinweis `declare a variable with the type first, for example []int xs = empty()`: eine Zeile, die so übersetzt, mit `int` für jeden offenen Typ (was schon feststeht, steht dort wie abgeleitet). Hinter `try` nennt sie den ganzen Ausdruck (`[]int xs = try decode(s)`). Ist der Typparameter nur im Fehlertyp offen, hilft keine Zeile; der Hinweis ist ``only an argument can tell `E`: a place tells no error type``. Hat ein Argument, das den Typparameter festlegen würde, keinen eigenen Typ (`[]`, `{}`, `none`), nennt der Hinweis dieses Argument: `declare a variable with the type first, for example []int xs = []`. Dasselbe gilt für ein Argument, das selbst seine Stelle braucht (`print(count(empty()))`): es gibt eine Meldung, für den äußeren Aufruf, mit dem Hinweis des inneren. Passt ein Argument mit eigenem Typ nicht zu seinem Parameter oder hat es selbst einen Fehler, bleibt `declare a variable with the type first`; ein unbekannter Name im Argument (`print(id(foo))`) ist stattdessen `R4`. Zwei Argumente, die `T` verschieden festlegen, sind `R27` am zweiten, Meldung `` `T` is int from `a`, found str ``; ein Literal, das nicht an die Stelle passt, ist `R27` am Literal, Meldung `` `T` is str from the place, found int `` (`str s = max(3, 5)`); beide ohne Hinweis. Passt der Funktionstyp der Stelle nicht zur Signatur, ist das `R8`, Meldung `` expected str(int), found T(T, T) ``.
- **Fähigkeit fehlt am Aufruf.** Ein Typargument ohne die verlangte Fähigkeit ist `R28` am Namen der Funktion, Meldung `` `max` needs `T` to be ordered, found Point ``, Hinweis wie bei `sort` (`only numbers, rune and str are ordered`). Der Aufruf prüft nur die Einschränkungen, nie den Rumpf.
- **`void|E` ist kein Typargument.** Es steht nur als Rückgabetyp (R2); das gilt auch für ein Typargument, das die Ableitung findet, und für jeden Typ, der eines enthält (`[](void|E)`): `id(v())`, `id([v()])`, `gen(v)` mit `T gen[T](T() f)` und `Box{x: v()}` mit `void|str v()` sind `R27` am Namen der Funktion, des `enum` oder am Literal, Meldung `` `T` of `id` cannot be void|str: `void|str` is only a return type ``, Hinweis `handle the void|str first, with try or switch`. Für `void` gilt dasselbe: `gen(hi)` mit `void hi()` ist `` `T` of `gen` cannot be void: `void` is only a return type ``, Hinweis `` `T` stands for a type with values, and void has none ``; ein Aufruf ohne Wert als Argument (`id(hi())`) ist `R8` (R13). Ein Funktionstyp mit diesem Rückgabetyp ist ein Typargument wie jeder andere: `id(v)` gibt ein `void|str()`.
- **Instanzen.** Jede verschiedene Folge von Typargumenten ist ein eigener Typ und eigener Code (Monomorphisierung, ein C-Exemplar pro Instanz): `Pair[int, str]` und `Pair[str, int]` sind verschiedene Typen, zwei Schreibweisen derselben Argumente derselbe. Meldungen nennen immer die Deklaration und den Typ mit seinen Argumenten (`Pair[int, str]`), nie ein Exemplar oder einen Namen aus dem erzeugten C; weil der Rumpf gegen die Deklaration geprüft ist, gibt es keine Meldung „in der Instanz“. Auch die Typargumente der generischen Aufrufe und Varianten im Rumpf wählt die Prüfung der Deklaration; jede Instanz setzt nur ihre Typen ein und leitet nicht neu ab: mit `?U opt[U](?U y)` ist `U` bei `opt(x)` für ein `T x` immer `T`, auch in der Instanz mit `T` gleich `?int` (Ergebnis `??int`). Instanzen, die Instanzen erzeugen, ohne zu enden (`f[T]` ruft `f[[]T]`), sind `R27`, Meldung `` the instances of `f` nest deeper than 16 levels ``. Das entscheiden die Deklarationen allein, auch wenn niemand `f` aufruft: verlangt eine Deklaration, auch über andere, sich selbst mit einem Typargument, in dem ihr eigener Typparameter in einem größeren Typ steht, endet es nie. Getauschte oder durch feste Typen ersetzte Argumente (`f[B, int]` in `f[A, B]`) und eine beliebig lange Kette verschiedener Deklarationen enden und sind gültig. Verlangt wird eine Instanz von Rümpfen, Feldern, Varianten und Signaturen; ein Typ hat immer alle seine Methoden, auch die, die niemand aufruft. `W[W[T]] W[T].deep()` ist deshalb immer `R27`; steht der wachsende Typ in Signatur oder Rumpf einer Methode, ist der Hinweis `` every type has all its methods; write `deep` as a function, made only where it is called ``: als `W[W[T]] deep[T](W[T] w)` entsteht nur, was der Aufruf braucht. Sonst steht kein Hinweis. Deklarationen, die sich gegenseitig verlangen, geben zusammen eine Meldung, an der ersten Stelle, die den Typ vergrößert. Instanzen, die enden, haben zwei Grenzen, jede mit einer Meldung für das ganze Programm: mehr als 4000 Instanzen sind `` `f` needs more than 4000 instances ``; muss der Compiler in den Typen aller Instanzen mehr als 30 000 000 Zeichen lesen, einmal je Ebene von Instanzen, die Instanzen verlangen, ist es `` reading the types of all instances takes more than 30000000 characters ``, an der Stelle mit den längsten Typargumenten, Hinweis `` `f` has the longest type arguments, from here ``. Das trifft Ketten, die den Typ bei jedem Schritt verdoppeln (`d1[T]` ruft `d2[map[T]T]` und so weiter, etwa ab 17 Schritten), und sehr lange Ketten, die ihn bei jedem Schritt um eine Liste vergrößern (etwa ab 74 Deklarationen).
- **Fähigkeiten generischer Typen** (R28). Eine Instanz von `struct` und `enum` hat die Fähigkeiten, die alle Feld- und Variantentypen nach dem Einsetzen haben; `ordered` nie. Ein Typparameter ist `equal`, `text` und `hashable` wie jeder Typ, `ordered` nur mit der Einschränkung; also hat `Pair[A, B]` im Rumpf die ersten drei immer. `[]T` und `map[K]V` folgen Teil 2c. Ein Funktionswert (R26) ist ein Typargument wie jeder andere Typ.
- **Struct-Literal.** Der Typ kommt immer aus der Stelle: `Pair[int, str] p = Pair{first: 1, second: "a"}`; die Werte legen nichts fest. Ohne Stelle `R27` am Literal, Meldung `` nothing here says which `Pair[…]` this is ``, Hinweis `store it in a variable first: Pair[int, str] p = Pair{…}`. Hat ein Wert selbst einen Fehler und lässt er deshalb einen Typparameter offen (`Pair{first: foo, second: 1}`), steht stattdessen dieser Fehler da.
- **Generische `enum`.** Varianten gehören zum Typ: `Tree.Leaf(3)` leitet `T` aus den Werten ab wie ein Aufruf; eine Variante ohne Werte oder ohne `T` in ihren Werten nimmt ihn aus der Stelle: `Tree[int] t = Tree.Empty`. `Tree[int].Leaf(3)` und `Tree[int].Empty` sind `R27` am `[` mit derselben Meldung und demselben Fix wie am Aufruf (ID `R27.type_arg_inferred_variant`, Hinweis `Tree.Leaf(3)`). In `case` stehen sie nie (der Typ ist der des `switch`, R10).
- **Schreibweise.** Typargumente stehen nur in einem Typ (`Pair[int, str]`, `Tree[int]`). Hinter dem Namen einer generischen Funktion, eines generischen `struct` oder `enum`, auch dem eines Moduls (`util.max[int]`), liest der Parser `[` dennoch als Typargumente, damit die alte Form ihre Meldung mit Fix bekommt; hinter jedem anderen Namen öffnet `[` einen Index, und kein Name verdeckt einen anderen (R4). Zu viele oder zu wenige Typargumente in einem Typ sind `R27`, Meldung `` `Pair` takes 2 type arguments, found 1 ``.
- **Wirkung und Lebendigkeit.** R6 und R13 gelten im Rumpf einer generischen Funktion wie in jedem anderen; der Rumpf ist einmal geprüft, ein Aufruf hat die Wirkung dieses Rumpfs.

```dif
T max[ordered T](T a, T b) {
	if a > b: return a
	return b
}

struct Pair[A, B] {
	A first
	B second
}

A Pair[A, B].left(): self.first

Pair[B, A] Pair[A, B].swapped(): Pair{first: self.second, second: self.first}

[]B convert[A, B]([]A xs, B(A) f) {
	[]B out = []
	for A x in xs: out.push(f(x))
	return out
}

void main() {
	int m = max(3, 5)
	Pair[int, str] p = Pair{first: 1, second: "a"}
	Pair[str, int] q = p.swapped()
	[]str names = convert([1, 2, 3], int n: "n{n}")
	print("{m} {p.left()} {q} {names}")
}
```

Ausgabe: `5 1 Pair{first: "a", second: 1} ["n1", "n2", "n3"]`.

Ein generischer `enum` und eine Methode mit dem Typparameter des Typs; `Tree.Leaf(3)` leitet `T` aus den Werten ab, eine Variante ohne Werte nimmt ihn aus der Stelle:

```dif
enum Tree[T] {
	Empty
	Leaf(T value)
	Node(Tree[T] left, Tree[T] right)
}

int Tree[T].count(): switch self {
case Empty: 0
case Leaf(x): 1
case Node(l, r): l.count() + r.count()
}

void main() {
	Tree[int] a = Leaf(3)
	Tree[int] e = Empty
	Tree[int] n = Node(a, e)
	print(n.count())
	print(n)
}
```

Ausgabe: `1`, `Tree.Node(Tree.Leaf(3), Tree.Empty)`.

Typ aus der Stelle bei einer Variante, einem Aufruf und einer Funktion als Wert:

```dif
enum Tree[T] {
	Empty
	Leaf(T value)
}

[]T empty[T](): []

T max[ordered T](T a, T b) {
	if a > b: return a
	return b
}

void main() {
	Tree[int] t = Empty
	[]int xs = empty()
	int(int, int) f = max
	print(t == Empty)
	print(xs.len())
	print(f(3, 5))
}
```

Ausgabe: `true`, `0`, `5`.

Die Stelle reicht durch `try` und `??`:

```dif
struct User {
	str name = "new"
}

[]T|str decode[T](str text): if text == "": err "empty" else: []

T|str keep[T](T x): x

[]User|str load(str text): try decode(text)

void|str main() {
	[]User users = try decode("x")
	[]int codes = decode("") ?? [404]
	f64 half = try keep(1)
	print("{users} {codes} {half / 2}")
	print(load(""))
}
```

Ausgabe: `[] [404] 0.5`, `err("empty")`.

Fehlversuche, jeweils mit der Meldung des Compilers. Typargumente stehen nicht am Aufruf:

```dif error R27
T max[ordered T](T a, T b) {
	if a > b {
		return a
	}
	return b
}

void main() {
	int m = max[int](3, 5)
	print(m)
}
```

```
main.dif:9:13: error[R27]: `[int]` does not belong here: the compiler finds the type itself
  hint: max(3, 5)
```

Ohne Stelle legt nichts den Typparameter fest:

```dif error R27
[]T empty[T]() {
	return []
}

void main() {
	print(empty().len())
}
```

```
main.dif:6:8: error[R27]: cannot infer `T` for `empty`: no place names the type
  hint: declare a variable with the type first, for example []int xs = empty()
```

`<` braucht die Einschränkung am Typparameter:

```dif error R28
T biggest[T](T a, T b) {
	if a > b {
		return a
	}
	return b
}

void main() {
	print(biggest(1, 2))
}
```

```
main.dif:2:7: error[R28]: `>` needs `T` to be ordered
  hint: declare it: T biggest[ordered T](T a, T b)
```

Ein Typargument ohne die verlangte Fähigkeit:

```dif error R28
struct Point {
	int x
}

T max[ordered T](T a, T b) {
	if a > b {
		return a
	}
	return b
}

void main() {
	Point p = max(Point{x: 1}, Point{x: 2})
	print(p.x)
}
```

```
main.dif:13:12: error[R28]: `max` needs `T` to be ordered, found Point
  hint: only numbers, rune and str are ordered
```

Das Struct-Literal bekommt seine Typargumente vom Ort links:

```dif error R27
struct Pair[A, B] {
	A first
	B second
}

void main() {
	print(Pair{first: 1, second: "a"})
}
```

```
main.dif:7:8: error[R27]: nothing here says which `Pair[…]` this is
  hint: store it in a variable first: Pair[int, str] p = Pair{first: 1, second: "a"}
```

### R28 — Fähigkeiten

**Regel.** Jeder Typ ist `equal` (`==`) und `text` (Ausgabe, `"{x}"`) (Funktionswerte: Teil 2d); `ordered` (`<`) sind Zahlen, `rune` und `str`; `hashable` ist alles, was `equal` ist. Griffe vergleichen ihre Identität, Maps sind gleich, wenn ihre Einträge gleich sind.

Teil 1 legt die Textform fest: `int` dezimal mit `-` für negative Zahlen, `bool` als `true`/`false`, `str` unverändert. `str` vergleicht `<` bytweise (UTF-8).

Teil 2a ergänzt:

- Ein `struct` ist `equal`, wenn alle Felder es sind; `==` vergleicht Feld für Feld. Ein `enum` vergleicht Variante und Werte. `<` gibt es für beide nicht (`R8`).
- Die Textform sieht aus wie das Literal: `Point{x: 1, y: 2}` (Felder in Deklarationsreihenfolge), `Seat.Taken`, `BookErr.NoSuchSeat(3, 5)`. Ein `str` darin steht in Anführungszeichen mit Escapes (`Person{name: "Ada"}`); allein ausgegeben bleibt ein `str` unverändert. Die Textform eines `secret.Text` ist `***` (§4.6i).

Teil 2b ergänzt `?T` und `T|E`:

- Sie sind `equal` und `text`, wenn `T` (und `E`) es sind. `==` vergleicht: zwei `none` sind gleich, zwei Werte, wenn ihre Werte gleich sind; bei `T|E` sind zwei Fehler gleich, wenn ihre Fehler gleich sind, ein Wert und ein Fehler nie. `==` und `!=` verlangen gleiche Typen (R8) oder ein `T` neben einem `?T` oder `T|E`, in jeder Reihenfolge: `x == 3` mit `x` vom Typ `?int` ist wahr, wenn `x` einen Wert hat und er 3 ist, sonst falsch; `x != 3` ist das Gegenteil, mit `none` also wahr. `r == 3` mit `r` vom Typ `int|E` heißt „ok mit 3“, auch bei `str|str` (ein Fehler ist nie gleich einem einfachen Wert; ihn vergleicht `r == err(e)`). Das gilt auch verschachtelt: ein `??int` neben einem `?int` oder `int`. Ein Zahlenliteral nimmt dabei den Typ unter dem `?` oder `|E` an (`?f64 h` mit `h == 3`), ein Listen- oder Map-Literal den des anderen Operanden (`xs == [1, none]` mit `xs` vom Typ `[]?int`). Ausgewertet wird links vor rechts, jeder Operand einmal (R5). `x == "4"` ist `R8`, Meldung `` cannot apply `==` to ?int and str ``. `ok 3` als Operand ist `R12` (`ok(x)`). `none` und `err(e)` nehmen den Typ des anderen Operanden an. `<` gibt es nicht (`R8`).
- Die Textform nennt die Form wie ein Muster (R10): `some(4)`, `none`, `ok(30)`, `err(AgeErr.Negative)`; bei `void|E` `ok` ohne Klammern. Ein `str` darin steht in Anführungszeichen (`some("a")`).

Teil 2c ergänzt Zahlen, `rune`, Listen und Maps:

- **Fähigkeiten.** Alle Zahlentypen und `rune` sind `equal`, `text`, `ordered` und `hashable` (auch `rune` ist `ordered`); `bool` und `str` bleiben, wie sie waren. `[]T` und `map[K]V` sind `equal`, `text` und `hashable`, wenn ihre Elemente es sind, aber nie `ordered`.
- **Gleichheit.** `==` an `f64` ist IEEE (`NaN != NaN`, `0.0 == -0.0`). Listen sind gleich bei gleicher Länge und gleichen Elementen in Reihenfolge, Maps bei gleichen Schlüsseln mit gleichen Werten, gleich in welcher Reihenfolge. Weil `NaN != NaN`, ist eine Liste mit `NaN` nie gleich zu sich selbst.
- **Text.** Ein Typ steht ohne sein Modul da (`Point{…}`, R16). `int` und die anderen Ganzzahltypen dezimal. `f64`: R29. `rune` allein ausgegeben (`print(r)`, `"{r}"`) ist das Zeichen unverändert, in einer Textform (Liste, Struct, `some(…)`) steht es in `'`: `['a', 'b']`. Listen `[1, 2, 3]` (leer `[]`), Maps `{"a": 1, "b": 2}` in der Reihenfolge der Einfügung (leer `{}`), die Elemente jeweils in ihrer Textform. Ein `str` in einer Textform steht in `"`; maskiert werden `"`, `\`, Zeilenumbruch, Tabulator, Wagenrücklauf (`\"`, `\\`, `\n`, `\t`, `\r`), NUL (`\0`) und die übrigen Steuerzeichen unter 0x20 als `\u{…}`; Klammern bleiben unmaskiert. Ein `rune` in einer Textform maskiert dasselbe, statt `"` aber `'`.
- **Schlüssel.** Zwei Schlüssel einer Map sind gleich, wenn `==` sie gleich nennt; `NaN` ist kein Schlüssel (R14).
- **Sortieren.** `sort` braucht `ordered`; andere Typen sind `R28`, Meldung `` `sort` needs an ordered element type, found P ``, Hinweis `only numbers, rune and str can be sorted`. `contains`, `index_of` und `count` verlangen `equal`; das ist in Teil 2c jeder Typ; Funktionswerte (R26) sind es nach Teil 2d. Beispiel in §4.4.

Teil 2d ergänzt Funktionswerte (R26), seit sie gespeichert werden dürfen (Teil 3):

- **Fähigkeiten.** Ein Funktionswert ist `equal`, `text` und `hashable` (wenn alle eingefangenen Werte es sind), nie `ordered`.
- **Gleichheit.** Gleiche Quelltextstelle des Literals (Datei, Zeile, Spalte; bei einer benannten Funktion dieselbe Funktion) und gleiche eingefangene Werte (nach diesem Abschnitt); ein Literal ist nie gleich einer benannten Funktion.
- **Text.** Ein Literal `fn@main.dif:12:5`: das Wort `fn`, `@`, der Pfad so, wie ihn Meldungen nennen, Zeile und Spalte des Literals. Eine benannte Funktion oder ein Varianten-Konstruktor ist sein Name (`add`, `Shape.Box`). Die eingefangenen Werte erscheinen nicht.

### R29 — Zahlen

**Regel.** Zahlen: Ganzzahl-`/` rundet Richtung 0, `%` hat das Vorzeichen des Dividenden; Floats folgen IEEE 754 (`inf`, `NaN`, `NaN == NaN` ist false); Ganzzahl-Division durch 0, `INT_MIN / -1` und Shifts ab der Bitbreite brechen ab. Ausdrücke und Argumente werden von links nach rechts ausgewertet.

**Grammatik:** `INT` aus §1.4 und die Operatoren aus §2.

Teil 1 legt den Ganzzahl-Teil fest:

- `int` ist immer 64 Bit mit Zweierkomplement, Bereich `-9223372036854775808 … 9223372036854775807`.
- `a / b` rundet Richtung 0, `a % b` hat das Vorzeichen von `a`, es gilt `(a / b) * b + a % b == a`. `INT_MIN % -1` ist `0`.
- `<<` und `>>` verschieben um `0 … 63` Stellen; `>>` ist arithmetisch (füllt mit dem Vorzeichen). `<<` rechnet auf den 64 Bits: was über Bit 63 hinausgeschoben wird, geht verloren, ohne Abbruch, beim Kompilieren wie zur Laufzeit. Andere Weiten brechen ab (R14).
- `wrap_add`, `wrap_sub`, `wrap_mul` rechnen modulo 2⁶⁴ (§4.3).
- Auswertungsreihenfolge: Operanden von links nach rechts, Argumente von links nach rechts, bei einer Zuweisung erst der Ort, dann der Wert. Bei `xs[f()] = g()` heißt das: zuerst die Teilausdrücke des Ortes von links nach rechts (`f()`, auch verschachtelte Indizes und Felder), dann der Wert (`g()`), erst danach die Indexprüfung (R14) und das Schreiben; ändert `g()` die Liste, gilt die Prüfung für die Liste nach `g()`. Dasselbe gilt für `+=` und die anderen Zuweisungsoperatoren (der alte Wert wird erst nach `g()` gelesen) und für `m[k] = v` (erst `k`, dann `v`).
- **Lesen eines Elements.** Für `xs[i]`, `s[i]` und `m[k]` gilt dasselbe wie beim Schreiben: erst die Indizes von links nach rechts, dann der Zugriff auf die Liste, den Text oder die Map, die danach in der Variablen steht; erst dabei wird der Index geprüft (R14). Beginnt der Ausdruck nicht mit einer Variablen (`f()[g()]`), kommt dieser Wert zuerst. Jeder andere Operand ist fertig gelesen, bevor der nächste an der Reihe ist: `xs.len() + f(mut xs)`, `g(xs[0], f(mut xs))` und `xs.slice(f(mut xs), 2)` nehmen links den Wert vor `f`. Von einem Ort, den ein Aufruf ändert (`mut xs[i]`, `xs[i].push(v)`), werden die Indizes der Reihe nach mit den anderen Argumenten ausgewertet; gelesen und geändert wird er erst danach.

```dif
int renew(mut []int xs) {
	xs = [7, 8]
	return 1
}

void main() {
	[]int xs = [1, 2]
	print(xs[renew(mut xs)])
	xs = [1, 2, 3]
	print(xs.len() + renew(mut xs))
	print(xs)
}
```

Ausgabe: `8`, `4`, `[7, 8]`.

```dif snippet
print(-7 / 2)
print(-7 % 3)
print(1 << 62)
```

Ausgabe: `-3`, `-1`, `4611686018427387904`.

```dif panic "shift by 64 out of range 0..63"
int w = 64
print(1 << w)
```

```
panic: shift by 64 out of range 0..63 (main.dif:3:13)
```

### R29, Teil 2c — Breiten und `f64`

**Regel.** R29 gilt für alle Zahlentypen (R8, Teil 2c).

**Grammatik:** `FLOAT` (§1.4), die Operatoren aus §2.

Teil 2c legt fest:

- **`i8 … u64`** rechnen wie `int` auf ihrer Breite: `+ - *` und Vorzeichen `-` brechen ab, wenn das Ergebnis nicht in den Typ passt (`integer overflow in +: 200 + 100`); `/` rundet Richtung 0, `%` hat das Vorzeichen des Dividenden, Division und `%` durch 0 brechen ab, ebenso `MIN / -1` (`-128 / -1` bei `i8`; `MIN % -1` ist `0`). `wrap_add`, `wrap_sub`, `wrap_mul` rechnen modulo 2^Bits des Typs. `~` kehrt die Bits des Typs um. `<<` und `>>` verschieben um `0 … Bits-1` Stellen, andere Weiten brechen ab (`shift by 8 out of range 0..7` bei `u8`); `<<` verliert Bits über der Breite ohne Abbruch, `>>` füllt bei Typen mit Vorzeichen mit dem Vorzeichen, bei `u8 … u64` mit 0. Die Weite hat den Typ des Operanden (R8).
- **`f64`** ist IEEE 754 binary64 mit Rundung zum nächsten Wert, bei Gleichstand zum geraden. `+ - * /`, `%` (wie C `fmod`, Vorzeichen des Dividenden) und das Vorzeichen `-` brechen nie ab: ein Überlauf ist `inf` (ein Literal, das `inf` oder fälschlich 0 würde, ist dagegen `R8`, siehe dort), `1.0 / 0.0` ist `inf`, auch beim Kompilieren, `0.0 / 0.0` und `x % 0.0` sind `NaN`. Jede Operation rundet für sich auf `f64`: der Compiler fasst `a * b + c` nicht zusammen (kein FMA) und rechnet nie mit größerer Breite. Vergleiche mit `NaN` sind `false`, außer `!=`.
- **Textform von `f64`:** die kürzeste Dezimalfolge, die beim Zurücklesen (Literal, `parse_f64`) denselben Wert ergibt. Hat der Wert die wissenschaftliche Schreibweise `d.ddd × 10^e`, steht er ohne Exponenten, wenn `-6 ≤ e ≤ 20` (`5`, `22.5`, `0.000001`, `100000000000000000000`), sonst als `d.ddde<e>` ohne `+` und führende Nullen (`1e21`, `1.5e-7`). Ein ganzer Wert hat keinen Dezimalpunkt. `0`, `-0`, `inf`, `-inf` und `NaN` stehen so da.
- **`fixed`** (§4.3) schreibt einen `f64` mit `N` Nachkommastellen genau wie C `printf("%.Nf")`: der exakte Wert wird gerundet, bei genauer Mitte zur geraden Ziffer (`(2.5).fixed(0)` ist `2`); `inf`, `-inf` und `NaN` wie die Textform. Eine kürzeste Form mit `N` gültigen Ziffern (früher `{x:g}`) gibt es nicht; `{x}` schreibt die kürzeste genaue Form.

```dif snippet
u8 b = 200
print(b.wrap_add(100))
f64 x = 22.5
print(x)
print(0.1 + 0.2)
print(7.0 / 2)
print(1.0 / 0.0)
f64 pct = 9.0 / 40.0 * 100
print("{pct.fixed(1)} %")
print(int(x.round()))
print(1e21)
print(0.0000001)
print(100.0)
```

Ausgabe: `44`, `22.5`, `0.30000000000000004`, `3.5`, `inf`, `22.5 %`, `23`, `1e21`, `1e-7`, `100`.

```dif panic "integer overflow in +"
u8 a = 200
u8 b = 100
print(a + b)
```

```
panic: integer overflow in +: 200 + 100 (main.dif:4:13)
```

```dif error S1
void main() {
	f64 x = 3.14159
	print("{x:.2f}")
}
```

```
main.dif:3:11: error[S1]: `{x:.2f}` has a format after the `:`, which does not exist
  hint: {x.fixed(2)}
```

### R30 — Maps

**Regel.** `map[K]V` schreibt man `{k: v, …}`; `m[k]` liefert `?V`, `m[k] = v` setzt, die Reihenfolge ist die der Einfügung.

```ebnf
map_lit = "{" { NL } [ entry { "," { NL } entry } [ "," ] { NL } ] "}" ;
entry   = expr ":" expr ;
```

**Grammatik:** `map_type` (R2), `map_lit` und `entry` hier, `m[k]` als `postfix` (§2) und `place` (R3). In einer Kopfzeile steht ein Map-Literal in Klammern (R3).

Teil 2c legt fest:

- **Typ und Literal.** `map[K]V` verbindet Schlüssel `K` mit Werten `V`; `K` ist `hashable` (R28), `V` ein beliebiger Typ. `{"a": 1, "b": 2}` hat die Typen der Stelle (R8); ohne Stelle die des ersten Eintrags, bei Schlüsseln und Werten je für sich nach der Regel der Liste (R5, Teil 2c: erstes Element, das kein Literal ist); ein späterer Schlüssel oder Wert anderen Typs ist `R8`, Meldung `` expected str, found int `` am Ausdruck. Das leere `{}` braucht eine Stelle (`map[str]int m = {}`, Regel wie R27, „Typ aus der Stelle“), sonst `R8`, Meldung `` `{}` has no type here: nothing says what the map holds ``, Hinweis `give it a variable with a type first, for example map[str]int m = {}`. Steht ein Schlüssel zweimal im Literal, ist das `R30` am zweiten, wenn beide Literale oder `const` sind (Meldung `` duplicate key "a" ``, Hinweis `first used at main.dif:2:22`); sonst setzt der spätere Eintrag den Wert des früheren, wie `m[k] = v`. Mehrzeilig und mit abschließendem Komma wie `struct_lit` (R5, kanonisch §0).
- **Lesen.** `m[k]` hat den Typ `?V`: `some(v)`, wenn `k` vorkommt, sonst `none`; nie ein Abbruch. `k` hat den Typ `K` (R8). Man benutzt es mit `??`, `switch` oder `try` (R12): `counts[w] ?? 0`.
- **Schreiben.** `m[k] = v` ersetzt den Wert von `k` oder fügt den Eintrag hinten an. Für R6 gilt `m[k] = v` als Änderung von `m`, auch wenn `m[k]` kein Ort ist. Ersetzen ändert die Stelle des Eintrags nicht; wer `k` mit `remove` entfernt und wieder setzt, steht hinten. `m[k] += 1` und die anderen Zuweisungsoperatoren sind `R8` am Operator, Meldung `` cannot apply `+=` to ?int and int ``, Hinweis bei `+=` mit Zahlenwerten `counts.add("a", 1)` (§4.5), bei den anderen Operatoren `counts["a"] = (counts["a"] ?? 0) - 1` (mit `m[k]` aus dem Quelltext).
- **Kein Ort.** Ein Eintrag wird nur durch `m[k] = v` ersetzt. `m[k].f = v`, `m[k].push(x)` (eine Methode, die `self` ändert) und `mut m[k]` sind `R30` am Anfang des Orts, Meldung `` `…` changes an entry inside its map, which is not possible ``, Hinweis `read it, change the copy, and store it: m["a"] = …` (mit der Map und dem Schlüssel des Programms).
- **Reihenfolge.** Einträge liegen in der Reihenfolge der Einfügung; `for K k, V v in m`, `m.keys()`, `m.values()` und die Textform halten sie ein. Die Ausgabe eines Programms ist darum bei gleicher Eingabe immer gleich.
- **Schlüssel.** `K` ist jeder Typ, der `equal` ist; zwei Schlüssel sind dieselben, wenn `==` sie gleich nennt (`0.0` und `-0.0` sind derselbe Schlüssel). Ein Schlüssel, der irgendwo ein `NaN` enthält (`f64`, Liste, Struct), bricht ab (R14, `NaN cannot be a map key`), und zwar bei jeder Operation, die einen Schlüssel nimmt: `m[k] = v`, `m[k]`, `m.has(k)` und `m.remove(k)`; die Position ist die des `[` bzw. des Methodennamens. Es gibt nur diese eine Regel, auch wenn die Map leer ist. Gleichheit, Textform: R28; Methoden: §4.5; Kopie und Schnappschuss: R5, Teil 2c.

```dif
void main() {
	map[str]int counts = {}
	for str w in "to be or not to be".split(" "): counts[w] = (counts[w] ?? 0) + 1
	for str k, int v in counts: print("{k}: {v}")
	print(counts)
	print(counts["be"])
	print(counts["xx"])
	print(counts.has("or"))
	print(counts.remove("or"))
	print(counts.keys())
	print(counts.len())
}
```

Ausgabe: `to: 2`, `be: 2`, `or: 1`, `not: 1`, `{"to": 2, "be": 2, "or": 1, "not": 1}`, `some(2)`, `none`, `true`, `true`, `["to", "be", "not"]`, `3`.

```dif error R8
void main() {
	map[str]int counts = {}
	counts["a"] += 1
	print(counts)
}
```

```
main.dif:3:14: error[R8]: cannot apply `+=` to ?int and int
  hint: counts.add("a", 1)
```

```dif error R30
struct P {
	int x
}

void main() {
	map[str]P m = {"a": P{x: 1}}
	m["a"].x = 2
	print(m)
}
```

```
main.dif:7:2: error[R30]: `m["a"].x` changes an entry inside its map, which is not possible
  hint: read it, change the copy, and store it: m["a"] = …
```

```dif error R30
void main() {
	map[str]int m = {"a": 1, "b": 2, "a": 3}
	print(m)
}
```

```
main.dif:2:35: error[R30]: duplicate key "a"
  hint: first used at main.dif:2:19
```

```dif error R11
void main() {
	map[str]int counts = {}
	for str k in counts {
		print(k)
	}
}
```

```
main.dif:3:15: error[R11]: `counts` is a map, but this loop has only one variable for key and value
  hint: for str k, int v in counts
```

### R31 — Erlaubte Umwandlungen

**Regel.** Ein Wert vom Typ `T` passt dort, wo `?T` oder `T|E` erwartet wird; `ok` und `some` gibt es nur in Mustern (R12). Ein `str` passt dort, wo C `c.str` erwartet, eine benannte Funktion an einen C-Funktionszeiger. Sonst wird nie umgewandelt (R8).

**Grammatik:** keine eigene. `T(x)` ist ein gewöhnlicher Aufruf (`postfix`, §2), dessen Name ein Typ ist: `int`, `i8 … u64`, `f64`, `rune`, `str`; dazu `c.int`, `c.long` und `c.size` (R17), Ganzzahltypen wie die anderen.

Teil 2c legt fest:

- **Von selbst** passt nur, was die Regel nennt: ein `T` an der Stelle eines `?T` oder `T|E` (R12), später `str` an `c.str` und eine benannte Funktion an einen C-Funktionszeiger (R17). Alles andere, auch `u8` → `int`, `int` → `f64`, `rune` → `int`, ist `R8` an der Stelle, mit dem Hinweis auf `T(x)`, soweit es erlaubt ist.
- **`T(x)`** wandelt ausdrücklich um, in genau diesen Fällen, und immer **exakt oder mit Abbruch**:

  | Ziel | Argument | Ergebnis |
  |---|---|---|
  | Ganzzahltyp | Ganzzahltyp | derselbe Wert; passt er nicht, `300 does not fit in u8` |
  | Ganzzahltyp | `f64` | der Wert, wenn er ganz ist und passt; sonst `2.5 is not an exact int` (auch bei `NaN`, `inf`) bzw. `1e30 does not fit in int` |
  | Ganzzahltyp | `rune` | der Codepoint; passt er nicht, `128512 does not fit in u8` |
  | `f64` | Ganzzahltyp | der Wert, wenn er als `f64` genau darstellbar ist (alle bis 2^53); sonst `9007199254740993 is not an exact f64` |
  | `f64` | `f64` | derselbe Wert |
  | `rune` | Ganzzahltyp | das Zeichen mit diesem Codepoint; außerhalb `0 … 10FFFF` oder ein Surrogat: `55296 is not a valid rune` |
  | `str` | `rune` | ein Text aus diesem einen Zeichen |

  Bei `T(x)` mit dem Typ von `x` selbst ist das Ergebnis `x`. Gerundet wird nie von selbst: wer von `f64` zu einem Ganzzahltyp will, sagt `x.round()`, `x.trunc()`, `x.floor()` oder `x.ceil()` zuerst (`int(x.round())`).
- **Nicht erlaubt** ist jede andere Umwandlung, `R31` am Namen des Typs, Meldung `` cannot convert str to int ``, mit Hinweis: von `str` nach Zahl `use "12".parse_int()` bzw. `parse_f64()` (mit dem Argument aus dem Quelltext), von einem anderen Typ nach `str` `build text with interpolation: "{x}"` (kann `x` nicht zwischen `{}` stehen, etwa mit `"` im Text: `store it in a variable first, then "{name}"`; bei `[]rune`: `x.map(rune r: str(r)).join("")` mit einem freien Namen für `r`; steht `str(x)` in `{…}`, wo `""` nicht stehen kann: `store it in a variable first: str text = x.map(rune r: str(r)).join(""), then "{text}"`), von einem `?T` oder `T|E` der Hinweis zum fehlenden Wert (R8), von `bool` oder nach `bool` `compare explicitly: n != 0` bzw. `use if b { 1 } else { 0 }`, sonst keiner. Auch `Point(x)` mit einem Typ, der keine Umwandlung ist, ist `R31`.
- **Zur Übersetzungszeit.** Ein Argument, das nur aus Literalen und `const` besteht, wird beim Kompilieren umgewandelt; scheitert das, ist es `error[R14]` mit der Meldung des Abbruchs und dem Hinweis `round explicitly first with round(), trunc(), floor() or ceil()` (bei `f64` → Ganzzahltyp, sonst keiner). Das Literal hat dabei keine Stelle (`int(2.5)`: `f64`; `u8(300)`: `int`).
- **Meldung des Abbruchs.** Sie nennt den Zieltyp von `T(x)` und den Wert in seiner Textform (R29): `<wert> does not fit in <T>`, wenn der Wert ganz ist, aber nicht in `T` passt (`300 does not fit in u8`, `-1 does not fit in u64`, `1e30 does not fit in int`), `<wert> is not an exact <T>`, wenn er nicht ganz ist (`2.5 is not an exact int`, `NaN is not an exact i8`) oder bei `f64(n)` nicht genau darstellbar (`9007199254740993 is not an exact f64`), `<n> is not a valid rune` bei `rune(n)`. Für `int` steht `int`, nicht `i64`.
- **Prüfen statt abbrechen.** Jeder Ganzzahltyp hat `to_i8() … to_u64()` und `to_int()`, die ein `?T` liefern: `none`, wo `T(x)` abbräche (§4.3).
- **Position.** Der Abbruch und `R31` stehen am Namen des Typs vor der `(`.

```dif snippet
int n = 300
print(n.to_u8())
print(n.to_u16())
print(f64(n) / 8)
print(i8(-128))
rune r = 'A'
print(rune(int(r) + 1))
print(str(r))
print(int('é'))
```

Ausgabe: `none`, `some(300)`, `37.5`, `-128`, `B`, `A`, `233`.

```dif panic "2.5 is not an exact int"
f64 x = 2.5
print(int(x))
```

```
panic: 2.5 is not an exact int (main.dif:3:11)
```

```dif panic "300 does not fit in u8"
int n = 300
print(u8(n))
```

```
panic: 300 does not fit in u8 (main.dif:3:11)
```

```dif panic "2.5 is not an exact u8"
f64 x = 2.5
print(u8(x))
```

```
panic: 2.5 is not an exact u8 (main.dif:3:11)
```

```dif error R14
void main() {
	print(int(2.5))
}
```

```
main.dif:2:8: error[R14]: 2.5 is not an exact int
  hint: round explicitly first with round(), trunc(), floor() or ceil()
```

```dif error R31
void main() {
	int n = int("12")
	print(n)
}
```

```
main.dif:2:10: error[R31]: cannot convert str to int
  hint: use "12".parse_int()
```

```dif error R8
void main() {
	int n = 3
	f64 x = n
	print(x)
}
```

```
main.dif:3:10: error[R8]: expected f64, found int
  hint: f64(n)
```

---

## 4. Eingebaute Funktionen und Methoden (Teil 1, 2c und 2d)

Signaturen stehen wie Deklarationen (R7): `R T.name(params)`; `T` ist der Elementtyp einer Liste oder die Typen einer Map. „ändert“ in der letzten Spalte heißt: die Methode ändert `self`, braucht also einen Ort vor dem Punkt (R7) und hat eine Wirkung (R13). Alle anderen Methoden lesen nur. Eigene Methoden an diesen Typen gibt es nicht (R7). Abbrüche (R14) nennen ihre Meldung in der Tabelle von R14, Teil 2c.

### 4.1 Funktionen

| Funktion | Bedeutung |
|---|---|
| `void print(text T x)` | schreibt `"{x}"` und einen Zeilenumbruch auf stdout |
| `[]int range(int n)`, `[]int range(int a, int b)` | die Liste der Ganzzahlen `0 … n-1` bzw. `a … b-1`, leer, wenn das Ende nicht größer als der Anfang ist; ein gewöhnlicher Wert (`[]int xs = range(3)`); eine `for`-Schleife direkt darüber baut keine Liste (R11) |
| `void assert_panic(str text, void() f)` | ruft `f` in einem eigenen Prozess auf und besteht, wenn `f` mit einem Panic abbricht, dessen Meldung `text` enthält; nur in einem `test`-Block (R18) |
| `void assert(bool cond)` | bricht ab, wenn `cond` falsch ist: `assertion failed: <Bedingung>` mit den Werten (R14); in einem `test`-Block scheitert damit der Test (R18) |
| `[]T repeat(T x, int n)` | eine Liste aus `n` Kopien von `x`; `n` darf 0 sein, negativ bricht ab; `T` ist der Elementtyp der Stelle (R8), sonst der von `x` |
| `T(x)` | Umwandlung in `T`, exakt oder Abbruch (R31) |

`print` ist ein Aufruf mit Ein-/Ausgabe und erfüllt damit R13, ebenso `assert`. `assert_panic` gilt nur in `test`-Blöcken und ist dort eine Wirkung. stdout wird beim Programmende, vor jedem Lesen von stdin (§4.6), vor `time.sleep`, vor dem Start eines Programms (§4.6e), vor jedem `io.eprint` und vor der Meldung eines Abbruchs geschrieben, damit Eingabeaufforderungen und die Reihenfolge der Ausgabe stimmen.

**Ausgabe, die sich nicht schreiben lässt.** Ist der Datenträger voll oder stdout geschlossen, geht kein Text still verloren: das Programm schreibt eine Zeile auf stderr, `error: cannot write to stdout: ` und den Grund des Systems (`No space left on device`), und endet mit Exit-Code 1. Das gilt für `print` und `io.write`, und zwar dort, wo der gesammelte Text geschrieben wird: wenn der Puffer voll ist und an den Stellen des vorigen Absatzes, auch bei `os.exit`, gleich mit welchem Code. `defer` läuft dabei nicht (R23). Ein Fehler aus `main` (R12) kommt danach trotzdem auf stderr, ein Abbruch (R14) behält seine Meldung und den Exit-Code 2. Liest am anderen Ende einer Pipe niemand mehr (`| head`), endet das Programm wie üblich durch `SIGPIPE`, ohne Meldung. Was sich auf stderr nicht schreiben lässt, ändert nichts.

### 4.2 `str` und `rune`

Ein `str` ist unveränderlich (R5, Teil 2c). Längen, Positionen und `slice` zählen Bytes (UTF-8); `s[i]` ist das Zeichen, das am Byte `i` beginnt (R5). `lower` und `upper` bilden Zeichen für Zeichen nach der einfachen Fallzuordnung von Unicode (`UnicodeData`) ab, ohne Mehrzeichen-Abbildungen: `"Äpfel".lower()` ist `"äpfel"`, `"straße".upper()` ist `"STRAßE"`. `is_letter` gilt für Zeichen der Unicode-Kategorien `L*`, `is_digit` für `Nd`, `is_space` und `trim` für die Unicode-Eigenschaft `White_Space` (Leerzeichen, Tabulator, Zeilenumbrüche, U+00A0 …). Länge, Position und `slice` zählen weiter Bytes.

| Signatur | Verhalten | Wirkung |
|---|---|---|
| `int str.len()` | Länge in Bytes | |
| `bool str.is_empty()` | `len() == 0` | |
| `rune s[int i]` | das Zeichen, das am Byte `i` beginnt; außerhalb oder mitten in einem Zeichen bricht ab | |
| `[]rune str.runes()` | die Codepoints in Reihenfolge | |
| `[]str str.split(str sep)` | teilt an jedem `sep`, von links, ohne Überlappung; aufeinanderfolgende `sep` geben leere Texte; `"".split(",")` ist `[""]`; leeres `sep` bricht ab | |
| `?[]str str.split_once(str sep)` | die beiden Texte vor und hinter dem ersten `sep`, also eine Liste mit genau zwei Elementen; `none`, wenn `sep` nicht vorkommt; leeres `sep` bricht ab | |
| `[]str str.lines()` | teilt an `\n`; ein `\r` direkt vor dem Zeilenende entfällt in jeder Zeile, auch in der letzten ohne `\n`; ein letzter Zeilenumbruch erzeugt keine leere Zeile; `""` gibt `[]` | |
| `str str.trim()`, `trim_start()`, `trim_end()` | entfernt Leerraum an beiden Enden, am Anfang, am Ende | |
| `str str.lower()`, `upper()` | jedes Zeichen einzeln in Klein- bzw. Großbuchstaben (einfache Fallzuordnung); der Rest bleibt | |
| `bool str.contains(str s)`, `starts_with(str s)`, `ends_with(str s)` | Teiltext, Anfang, Ende; der leere Text ist immer enthalten | |
| `?int str.find(str s)` | Byte-Position des ersten Vorkommens, sonst `none`; `find("")` ist `some(0)` | |
| `str str.replace(str from, str to)` | ersetzt jedes Vorkommen von `from` von links ohne Überlappung; leeres `from` bricht ab | |
| `str str.repeat(int n)` | `n` Kopien hintereinander; `n < 0` bricht ab | |
| `str str.pad_left(int w)`, `pad_right(int w)` | links bzw. rechts mit Leerzeichen auf `w` Codepoints aufgefüllt (rechts- bzw. linksbündig); ist der Text schon so lang oder länger (auch bei `w ≤ 0`), bleibt er unverändert: `"ab".pad_left(4)` ist `  ab` | |
| `str str.slice(int a, int b)` | die Bytes `a … b-1`; `0 ≤ a ≤ b ≤ len()`, und `a` und `b` liegen auf Zeichengrenzen, sonst Abbruch | |
| `str str.slice(int a)` | der Rest ab dem Byte `a`, wie `slice(a, len())`; bei `a == len()` der leere Text | |
| `?int str.parse_int()` | genau `[+-]?[0-9]+`: optionales Vorzeichen, mindestens eine ASCII-Ziffer, führende Nullen erlaubt (`"007"` ist `some(7)`, Daten haben sie oft), kein Leerraum, kein `_`; passt der Wert nicht in `int`, `none`; alles andere `none` | |
| `?f64 str.parse_f64()` | genau `[+-]?[0-9]+(\.[0-9]+)?([eE][+-]?[0-9]+)?` (wie das Literal, aber mit Vorzeichen, mit führenden Nullen, ohne `_`; `".5"` und `"5."` sind `none`) oder `[+-]?inf` oder `NaN` (die Wörter der Textform, R29); der Wert wird auf den nächsten `f64` gerundet; wäre er `inf` oder würde eine Ziffernfolge ungleich 0 zu 0, `none` (wie beim Literal, R8); alles andere `none` | |
| `bool rune.is_digit()` | Unicode-Kategorie `Nd` (`'٣'` ja, `'½'` nein) | |
| `bool rune.is_letter()` | Unicode-Kategorien `L*` (`'ä'` ja) | |
| `bool rune.is_space()` | `White_Space` (Unicode) | |
| `?int rune.to_digit()` | `'0' … '9'` (nur ASCII-Ziffern) geben `some(0 … 9)`, jedes andere Zeichen `none` (`'٣'`: `none`) | |
| `str(r)` | der Text aus dem einen Zeichen `r` (R31) | |

```dif snippet
str s = "  Hallo, Welt  "
print(s.trim().upper())
print(s.len())
print("äö".len())
print("äö".runes().len())
print("a,b,,c".split(","))
print("a\nb\n".lines())
print("Hallo".slice(1, 3))
print("Hallo".slice(3))
print("Hallo".find("ll"))
print("x".find("y"))
print("42".parse_int() ?? 0)
print("4x".parse_int())
print("+007".parse_int())
print("-1.5e2".parse_f64())
print("ab".repeat(3))
print("a-b-c".replace("-", "+"))
print("Äpfel".lower())
print("straße".upper())
print('7'.is_digit())
print('x'.is_letter())
print(' '.is_space())
print('7'.to_digit())
print('x'.to_digit())
```

Ausgabe: `HALLO, WELT`, `15`, `4`, `2`, `["a", "b", "", "c"]`, `["a", "b"]`, `al`, `lo`, `some(2)`, `none`, `42`, `none`, `some(7)`, `some(-150)`, `ababab`, `a+b+c`, `äpfel`, `STRAßE`, `true`, `true`, `true`, `some(7)`, `none`.

Das erste Wort und der Rest einer Zeile; ohne Trenner ist die ganze Zeile das erste Wort:

```dif snippet
str line = "say good morning"
[]str words = line.split_once(" ") ?? [line, ""]
print("{words[0]}: {words[1]}")
```

```dif panic "slice 1..2 is not on character boundaries"
str s = "äö"
print(s.slice(1, 2))
```

```
panic: slice 1..2 is not on character boundaries (main.dif:3:13)
```

### 4.3 Zahlen

Für jeden Ganzzahltyp `I` (`int`, `i8 … u64`):

| Signatur | Verhalten | Wirkung |
|---|---|---|
| `I I.abs()` | Betrag; nur für `int`, `i8`, `i16`, `i32`; der kleinste Wert bricht ab | |
| `I I.min(I b)`, `I I.max(I b)` | der kleinere bzw. größere von `self` und `b` | |
| `str I.pad(int w, rune fill)` | der Dezimaltext, links mit `fill` auf `w` Codepoints aufgefüllt; ist er schon so lang oder länger (auch bei `w ≤ 0`), bleibt er unverändert. Ist `fill` die Ziffer `'0'`, steht ein Minus vor den Nullen und zählt mit, sonst vor dem Text: `(7).pad(2, '0')` ist `07`, `(-5).pad(4, '0')` ist `-005`, `(-5).pad(4, ' ')` ist `  -5` | |
| `I I.wrap_add(I b)`, `I I.wrap_sub(I b)`, `I I.wrap_mul(I b)` | `self + b`, `self - b`, `self * b` modulo 2^Bits von `I`; kein Abbruch. Ein Literal nimmt den Typ der anderen Seite, zwei Literale den Typ der Stelle, sonst `int` (R8); was nur aus Literalen und `const` besteht, rechnet der Compiler beim Übersetzen | |
| `?T I.to_T()` | `T` ist `int`, `i8`, `i16`, `i32`, `u8`, `u16`, `u32` oder `u64` (`to_int()`, `to_u8()`, …): `some(T(self))`, wenn der Wert hineinpasst, sonst `none` | |

Für `f64`:

| Signatur | Verhalten | Wirkung |
|---|---|---|
| `f64 f64.round()` | auf die nächste ganze Zahl, bei genauer Mitte von 0 weg (`2.5` → `3`, `-2.5` → `-3`) | |
| `f64 f64.trunc()`, `floor()`, `ceil()` | zu 0 hin, nach unten, nach oben gerundet | |
| `f64 f64.sqrt()` | Quadratwurzel; negativ gibt `NaN` | |
| `f64 f64.sin()`, `cos()`, `tan()` | Winkelfunktionen, der Winkel im Bogenmaß; `inf` gibt `NaN` | |
| `f64 f64.asin()`, `acos()`, `atan()` | ihre Umkehrungen, das Ergebnis im Bogenmaß; bei `asin` und `acos` gibt ein Wert außerhalb `-1 … 1` `NaN` | |
| `f64 f64.atan2(f64 x)` | `y.atan2(x)` ist der Winkel des Punkts `(x, y)` in `-π … π` | |
| `f64 f64.exp()` | e hoch `self`; zu groß gibt `inf`, zu klein 0 | |
| `f64 f64.ln()`, `log2()`, `log10()` | Logarithmus zur Basis e, 2, 10; `0` gibt `-inf`, negativ gibt `NaN`. Ein `log` gibt es nicht, weil es je nach Sprache einen anderen meint | |
| `f64 f64.pow(f64 b)` | `self` hoch `b`; eine negative Basis mit gebrochenem `b` gibt `NaN`, `x.pow(0)` ist immer 1, `(1.0).pow(b)` auch | |
| `f64 f64.abs()` | Betrag (löscht das Vorzeichenbit, bricht nie ab) | |
| `f64 f64.min(f64 b)`, `f64 f64.max(f64 b)` | der kleinere bzw. größere von `self` und `b`; ist ein Operand `NaN`, ist das Ergebnis der andere (wie C `fmin`, `fmax`) | |
| `str f64.fixed(int n)` | genau `n` Nachkommastellen wie C `%.nf`: der exakte Wert wird gerundet, bei genauer Mitte zur geraden Ziffer (`(2.5).fixed(0)` ist `2`, `(1.005).fixed(2)` ist `1.00`); `inf`, `-inf` und `NaN` wie die Textform. `n` liegt in `0 … 20`, sonst Abbruch; ein konstantes `n` außerhalb ist `R14` am Argument, Meldung `fixed: 21 digits, at most 20` (bzw. `fixed: -1 digits, at least 0`) | |

Die Ergebnisse von `round` & Co. sind wieder `f64`; wer eine Ganzzahl will, schreibt `int(x.round())` (R31). `NaN` und `inf` bleiben bei `round` & Co. unverändert. `NaN` als `self` oder `b` gibt bei den Methoden `sin` bis `pow` `NaN` (Ausnahmen bei `pow` oben).

`sqrt`, `round`, `trunc`, `floor`, `ceil` und `abs` sind auf jedem System gleich. Die Methoden `sin` bis `pow` rechnet die C-Bibliothek: ihre letzte Ziffer ist nicht festgelegt und kann sich zwischen Systemen, C-Compilern und zwischen `dif run` und `dif build` unterscheiden (der C-Compiler rechnet feste Werte selbst aus). Wer solche Ergebnisse vergleicht, vergleicht mit Abstand oder mit `fixed`. π steht in `std.math` (§4.6d).

Umwandlungen und Textform: R31, R29, R28. Eine Methode auf einem Zahl-Literal steht in Klammern: `(5).abs()`.

### 4.4 Listen

Für eine Liste `[]T`, in der `T` den Elementtyp meint. `filter`, `map`, `sort_by`, `any` und `all` stehen mit den Funktionsliteralen in §4.7.

| Signatur | Verhalten | Wirkung |
|---|---|---|
| `int [].len()` | Anzahl der Elemente | |
| `bool [].is_empty()` | `len() == 0` | |
| `void []T.push(T x)` | hängt `x` an; amortisiert O(1) | ändert |
| `?T []T.pop()` | entfernt das letzte Element und liefert es; `none` bei einer leeren Liste | ändert |
| `void []T.insert(int i, T x)` | fügt `x` vor Position `i` ein; `0 ≤ i ≤ len()`, sonst Abbruch | ändert |
| `T []T.remove(int i)` | entfernt das Element an `i` und liefert es; `i` außerhalb `0 … len()-1` bricht ab | ändert |
| `?T [].first()`, `last()` | erstes bzw. letztes Element, `none` bei leerem | |
| `bool [].contains(T x)` | `x` kommt vor (`==`) | |
| `?int [].index_of(T x)` | Position des ersten Elements, das `x` gleicht, sonst `none` | |
| `int [].count(T x)` | Anzahl der Elemente, die `x` gleichen | |
| `void [].sort()` | sortiert aufsteigend; stabil; `T` ist `ordered` (R28); `NaN` steht hinter allen Zahlen | ändert |
| `void [].reverse()` | kehrt die Reihenfolge um | ändert |
| `void [].swap(int i, int j)` | vertauscht die Elemente an `i` und `j`; beide Indizes werden geprüft, einer außerhalb `0 … len()-1` bricht ab (R14, Meldung `index <i> out of bounds for length <n>`, Position am Namen `swap`; ist `i` falsch, nennt sie `i`); bei `i == j` bleibt die Liste unverändert | ändert |
| `[]T [].slice(int a, int b)` | eine neue Liste aus den Elementen `a … b-1`; `0 ≤ a ≤ b ≤ len()` | |
| `[]T [].slice(int a)` | der Rest ab dem Element `a`, wie `slice(a, len())`; bei `a == len()` die leere Liste | |
| `str []str.join(str sep)` | die Elemente mit `sep` dazwischen; nur für `[]str` | |

`repeat(x, n)` (§4.1) baut Listen. `==` vergleicht Länge und Elemente (R28). Die leere Liste hat kein erstes Element: `pop`, `first` und `last` geben `none`. Ein `slice` ist eine Kopie, keine Sicht (R5). Für `xs.slice(a, xs.len())` schlägt `dif check --hints` die Form `xs.slice(a)` vor (`H2.slice_to_end`, mit `fix`), auch bei `str`, wenn `xs` beide Male dieselbe Variable oder dasselbe Feld ohne Index ist und `a` nichts ändert. `swap` ändert die Liste wie jede andere ändernde Methode (R6, R7), auch bei `i == j`; sie ersetzt `swap(mut xs[i], mut xs[j])` (R6). `pop` und `remove` ändern die Liste wie jede andere Methode (R6): wird die Liste danach nie gelesen, ist das eine verlorene Änderung mit dem Hinweis `use xs.last() if the list is not needed afterwards` bzw. `use xs[i] if the list is not needed afterwards`.

```dif snippet
[]int xs = [5, 3, 8]
xs.push(1)
xs.insert(0, 9)
print(xs)
xs.sort()
print(xs)
print(xs.pop())
print(xs.first())
print(xs.index_of(8))
print(xs.contains(7))
print(xs.slice(1, 3))
xs.reverse()
print(xs)
int removed = xs.remove(0)
print("{removed} {xs.len()}")
print(xs.count(3))
[]int empty = []
print(empty.pop())
print(empty)
print(["b", "a"].join("-"))
print(repeat(0, 3))
[]str names = ["a", "b", "c"]
names.swap(0, 2)
names.swap(1, 1)
print(names)
```

Ausgabe: `[9, 5, 3, 8, 1]`, `[1, 3, 5, 8, 9]`, `some(9)`, `some(1)`, `some(3)`, `false`, `[3, 5]`, `[8, 5, 3, 1]`, `8 3`, `1`, `none`, `[]`, `b-a`, `[0, 0, 0]`, `["c", "b", "a"]`.

```dif panic "index 3 out of bounds for length 3"
[]int xs = [1, 2, 3]
xs.swap(0, 3)
print(xs)
```

```
panic: index 3 out of bounds for length 3 (main.dif:3:8)
```

```dif error R28
struct P {
	int x
}

void main() {
	[]P ps = [P{x: 2}, P{x: 1}]
	ps.sort()
	print(ps)
}
```

```
main.dif:7:5: error[R28]: `sort` needs an ordered element type, found P
  hint: only numbers, rune and str can be sorted
```

```dif error R7
[]int make() {
	return [1, 2]
}

void main() {
	make().push(3)
}
```

```
main.dif:6:2: error[R7]: `[]int.push` changes self and needs a variable
  hint: store the value in a variable first
```

### 4.5 `map`

Für `map[K]V`; Literal, `m[k]` und `m[k] = v` stehen in R30.

| Signatur | Verhalten | Wirkung |
|---|---|---|
| `int map.len()` | Anzahl der Einträge | |
| `bool map.has(K k)` | `k` kommt vor | |
| `bool map[K]V.remove(K k)` | entfernt den Eintrag; `true`, wenn er da war | ändert |
| `void map[K]V.add(K k, V x)` | nur für Zahlen-`V` (alle Ganzzahlbreiten und `f64`): addiert `x` zum Wert von `k`; fehlt `k`, beginnt die Summe bei 0 und der Eintrag wird hinten angefügt; ein Überlauf bricht ab wie `+` (R29, `integer overflow in +: 200 + 100`, Position am Namen `add`); ein anderes `V` ist `R8` | ändert |
| `[]K map.keys()` | die Schlüssel in Einfügereihenfolge | |
| `[]V map.values()` | die Werte in derselben Reihenfolge | |

`keys` und `values` sind Kopien (R5). Eine leere Map hat Länge 0 und Textform `{}`. `add` ersetzt `m[k] += x`, das `R8` bleibt (R30): Hinweis `m.add(k, x)`. Bei einem `V`, das keine Zahl ist, ist `add` `R8` am Namen, Meldung `` `add` needs number values, found str ``, Hinweis `use m["a"] = "b"` (mit den Ausdrücken aus dem Quelltext).

```dif snippet
map[str]int counts = {}
counts.add("a", 2)
counts.add("b", -1)
counts.add("a", 3)
print(counts)
map[str]f64 total = {}
total.add("x", 0.5)
total.add("x", 0.25)
print(total)
```

Ausgabe: `{"a": 5, "b": -1}`, `{"x": 0.75}`.

```dif panic "integer overflow in +"
map[str]u8 m = {}
m.add("a", 200)
m.add("a", 100)
print(m)
```

```
panic: integer overflow in +: 200 + 100 (main.dif:4:7)
```

```dif error R8
void main() {
	map[str]str m = {}
	m.add("a", "b")
	print(m)
}
```

```
main.dif:3:2: error[R8]: `add` needs number values, found str
  hint: use m["a"] = "b"
```

### 4.6 `io` und `os`

Beide Module sind Teil der Standardbibliothek und werden mit `use std.io` bzw. `use std.os` geladen (R16). Ein `str` ist immer gültiges UTF-8: enthält gelesener Text ungültige Bytes, ist das ein Fehler (`Err.InvalidUtf8`), nie ein stiller Ersatz.

`std.io` hat einen Fehlertyp, den jede Funktion beider Module mit `|` liefert:

```text
enum Err {
    NotFound(str path)
    NoPermission(str path)
    InvalidUtf8(str path)
    Other(str path, str reason)
}
```

`reason` ist der Text des Betriebssystems; er ist nicht festgelegt. `path` ist bei stdin `"<stdin>"`. Von außen heißt der Typ `io.Err`. Auch `os.cache_dir` und die Funktionen von `fs` (§4.6a) liefern ihn; `use std.io` braucht eine Datei dafür nur, wenn sie seinen Namen schreibt (sonst `R16`).

**Alter Name.** Bis 0.3 hieß der Typ `io.IoErr`. Jede Stelle mit diesem Namen hinter dem Namen von `std.io` ist `R16.io_err` an `IoErr`, Meldung `` the error type of `std.io` is called `io.Err`, not `io.IoErr` ``, Hinweis `io.Err`, mit `fix`; nach `use std.io as files` steht dort `files.Err`. Ein eigener Typ `IoErr` ist nicht gemeint.

`str io.Err.text()` gibt den Fehler als Satz; am Ende von `main` steht er hinter `error: ` (R12). Die Methode gehört zum Typ: ein Wert aus `fs` oder `os` hat sie auch in einer Datei ohne `use std.io`.

| Fehler | Satz |
|---|---|
| `NotFound("a.txt")` | `a.txt was not found: no such file or folder` |
| `NoPermission("a.txt")` | `no permission to use a.txt` |
| `InvalidUtf8("a.txt")` | `a.txt holds text that is not UTF-8` |
| `Other("a.txt", "File exists")` | `cannot use a.txt: File exists` |

`path` und `reason` stehen ohne Anführungszeichen; sind sie leer oder enthalten sie ein Zeichen, das die Textform mit `\` schreibt (`"`, `\`, ein Steuerzeichen), stehen sie in der Textform, damit es eine Zeile bleibt. `print`, `"{err}"`, `assert` und ein Test, der mit dem Fehler endet, zeigen die Textform (`Err.NotFound("a.txt")`).

```dif fails "no-such.txt was not found: no such file or folder"
use std.io

void|io.Err main(): print(try io.read_file("no-such.txt"))
```

| Signatur | Verhalten | Wirkung |
|---|---|---|
| `io.lines()` | Quelle einer `for`-Schleife (R11) mit Elementen vom Typ `str\|io.Err`: die Zeilen von stdin ohne `\n` (ein `\r` direkt vor dem Zeilenende entfällt in jeder Zeile, auch in der letzten ohne `\n`), bis zum Ende der Eingabe; eine letzte Zeile ohne Zeilenumbruch zählt; leere Eingabe gibt keine Durchläufe; eine Zeile mit ungültigem UTF-8 ist `err(Err.InvalidUtf8("<stdin>"))` und das letzte Element, danach endet die Schleife. Die Schleifenform steht in R11 („Folgen von Ergebnissen“): `for str line in try io.lines()` entpackt jedes Element, die Funktion muss `U\|io.Err` liefern (auch `void\|io.Err main()`); ohne `try` ist die Variable ein `str\|io.Err` | |
| `?str\|io.Err io.read_line()` | die nächste Zeile von stdin wie bei `lines()`; `ok(none)` am Ende der Eingabe, `err(Err.InvalidUtf8("<stdin>"))` bei ungültigem UTF-8 | ändert die Eingabe |
| `str\|io.Err io.read_file(str path)` | der ganze Inhalt der Datei | |
| `void\|io.Err io.write_file(str path, str text, ?int mode = none)` | legt die Datei an oder ersetzt ihren Inhalt ganz durch die Bytes von `text`, oder gar nicht (siehe „Schreiben“ unten); `mode` setzt ihre Rechte (siehe „Rechte“ unten) | ändert die Datei |
| `void\|io.Err io.copy_file(str from, str to, bool replace = false)` | legt `to` mit den Bytes von `from` an, oder gar nicht; was es dort schon gibt, bleibt, außer mit `replace: true` (siehe „Schreiben“ und „Kopieren“ unten); der Inhalt muss kein UTF-8 sein | ändert die Datei `to` |
| `[]str\|io.Err io.read_lines(str path)` | die Zeilen der Datei nach der Regel von `lines()`: ohne `\n`, ein `\r` direkt vor dem Zeilenende entfällt (auch in der letzten Zeile), eine letzte Zeile ohne `\n` zählt, eine leere Datei gibt `[]`; Fehler wie `read_file` (ungültiges UTF-8 ist `Err.InvalidUtf8(path)`) | |
| `void\|io.Err io.write_lines(str path, []str lines, ?int mode = none)` | schreibt jede Zeile gefolgt von `\n` (auch die letzte; eine leere Liste gibt eine leere Datei); sonst wie `write_file`; ein `\n` im Text einer Zeile bleibt, die Datei hat dann mehr Zeilen | ändert die Datei |
| `void io.eprint(text T x)` | schreibt `"{x}"` und einen Zeilenumbruch auf stderr | ändert stderr |
| `void io.write(text T x)` | schreibt `"{x}"` auf stdout, ohne Zeilenumbruch (siehe „Eingabeaufforderung“ unten) | ändert stdout |
| `[]str os.args()` | die Argumente des Programms ohne den Programmnamen; bei `dif run` alles hinter dem Dateinamen (§0.4) | |
| `void os.exit(int code)` | schreibt stdout und stderr, beendet das Programm mit Exit-Code `code` (0 … 255, sonst Abbruch; 1, wenn sich stdout nicht schreiben lässt, §4.1); `defer` läuft nicht (R23) | beendet |
| `?str os.env(str name)` | der Wert der Umgebungsvariablen; `none`, wenn sie nicht gesetzt ist, `some("")`, wenn sie leer ist | |
| `str\|io.Err os.cache_dir(str app)` | der Ordner für Zwischenergebnisse des Programms `app`; er besteht danach (siehe „Cache-Ordner“ unten) | legt fehlende Ordner an |

**Eingabe ist ein Strom.** stdin gehört dem Programm genau einmal; `io.lines()` und `io.read_line()` teilen eine Leseposition und lesen Zeile für Zeile erst, wenn sie gebraucht werden (nicht vorab). Die Schleife über `io.lines()` liest bei jedem Durchlauf eine Zeile (sie ist vom Schnappschuss in R11 ausgenommen); nach einem `break` liest `io.read_line()` oder eine zweite `io.lines()`-Schleife die nächste ungelesene Zeile. Eine Zeile mit ungültigem UTF-8 wird dabei verbraucht. stdout wird vor jedem Lesen geschrieben (§4.1).

**Eingabeaufforderung.** `io.write` nimmt dieselben Werte in derselben Textform wie `print` und beendet die Zeile nicht. Ist stdout ein Terminal, steht der Text sofort da. Sonst wird er wie bei `print` gesammelt und spätestens an den Stellen aus §4.1 geschrieben, damit viele Aufrufe in eine Pipe oder Datei nicht langsamer sind als `print`.

```dif
use std.io

void|io.Err main() {
	io.write("name> ")
	str name = (try io.read_line()) ?? "nobody"
	print("hello {name}")
}
```

**Argumente und Umgebung.** Ein Argument oder ein Wert von `os.env`, der kein gültiges UTF-8 ist, bricht ab: `invalid UTF-8 in argument <i>` (Index ab 0 in `os.args()`) bzw. `invalid UTF-8 in environment variable <name>`. Der Abbruch geschieht im Aufruf von `os.args()` bzw. `os.env(name)` (Position und Meldung in der Tabelle von R14), nicht erst beim Benutzen des Wertes.

`io.read_line`, `io.write_file`, `io.copy_file`, `io.write_lines`, `io.eprint`, `io.write`, `os.cache_dir` und `os.exit` haben eine Wirkung (R13); `io.read_file`, `io.read_lines`, `os.args` und `os.env` nicht: ihr Ergebnis wird verwendet. Der Fehler `io.Err.NotFound(path)` entsteht, wenn die Datei fehlt, `NoPermission(path)`, wenn das Betriebssystem den Zugriff verweigert, `InvalidUtf8(path)`, wenn der Inhalt kein gültiges UTF-8 ist, sonst `Other(path, reason)`.

**Schreiben.** `write_file` und `write_lines` ersetzen eine vorhandene Datei ohne Option: dieselbe Datei neu zu schreiben (Einstellungen, ein Zwischenstand, ein Bericht) ist ihr gewöhnlicher Gebrauch, und das Programm kennt den Inhalt. `copy_file` ersetzt nur mit `replace: true`. Scheitern `io.write_file`, `io.copy_file` oder `io.write_lines` an einer Datei, steht ihr alter Inhalt unverändert da, und es entsteht keine neue Datei; `reason` ist der Grund des ersten Fehlschlags.

- **Ganz oder gar nicht.** Ist das Ziel eine reguläre Datei oder fehlt es, wird eine neue Datei `.dif-tmp.…` im selben Ordner geschrieben (eine vorhandene wird nie angefasst), auf die Platte gewartet (`fsync`) und dann über das Ziel umbenannt. Scheitert ein Schritt, wird die neue Datei gelöscht; nur ein von außen beendetes Programm kann sie hinterlassen. Lässt sich eine vorhandene Datei so nicht ersetzen (Ordner ohne Schreibrecht, fremde Datei in einem Ordner wie `/tmp`, einzeln eingehängte Datei), ist das ein Fehler; es wird nicht ersatzweise direkt geschrieben.
- **Direkt geschrieben** wird alles andere: Geräte, Pipes, Ordner, ein leerer Pfad, ein Pfad mit `/` am Ende, Dateien von procfs, sysfs und cgroupfs und was über einen Link in `/proc` führt (`/dev/stdout`, auch in eine Datei umgeleitet). Ein Fehlschlag kann dort einen Teil geschrieben haben.
- **Symbolischen Links** wird gefolgt: ersetzt wird die Datei am Ende, der Link bleibt, auch wenn sein Ziel noch fehlt.
- **Harte Links:** die anderen Namen der Datei behalten den alten Inhalt. Der Grund ist das „ganz oder gar nicht“: Der neue Inhalt entsteht als eigene Datei, die erst fertig an die Stelle der alten tritt; die alte mit ihren Links, ACL und erweiterten Attributen wird nie beschrieben.
- **Rechte.** Eine vorhandene Datei, die nicht zum Schreiben geöffnet werden kann, wird nicht ersetzt (`NoPermission`). Sie behält ihre Rechte (`rwx` für Besitzer, Gruppe und andere) und, soweit das System es zulässt, Besitzer und Gruppe; ACL und erweiterte Attribute gehen verloren. Eine neue Datei bekommt `0666`, bei `copy_file` die `rwx`-Rechte der Quelle, jeweils ohne die Bits der `umask`.
- **Rechte mit `mode`.** `io.write_file("key", key, mode: 0o600)` und `write_lines` geben der Datei genau diese zwölf Bits (`0o7777`), gleich welche `umask` gilt und ob es die Datei schon gab; kann das System ein Bit nicht setzen, ist das ein Fehler, und die alte Datei bleibt. Zu keinem Zeitpunkt kann jemand den Inhalt lesen, der es danach nicht darf: die neue Datei entsteht mit `0600`, bekommt den Inhalt, dann ihre Rechte und erst dann ihren Namen. Was direkt geschrieben wird (Gerät, Pipe, `/dev/stdout`), behält seine Rechte. Ohne `mode` (`none`, die Vorgabe) gilt der Punkt „Rechte“; eine Zahl als Vorgabe könnte „wie bisher“ nicht ausdrücken. Ein Wert außerhalb von 0 bis `0o7777` ist ein Abbruch: `write_file: the mode 4096 is not between 0 and 0o7777`.
- **Dezimale Rechte (`R29.mode_decimal`).** `mode: 644` ist die Zahl 644 und damit `0o1204`. Steht direkt als `mode` ein dezimales Literal aus drei oder vier Ziffern von 0 bis 7, auch in Klammern, ist das ein Fehler mit `fix`: `` `644` is a decimal number here, which is the mode 0o1204 ``, Hinweis `write 0o644`. `0`, `384`, `0x1a4`, Konstanten, Variablen und Ausdrücke werden nicht geprüft.

```dif error R29
use std.io

void|io.Err main() {
	try io.write_file("key.txt", "secret", mode: 600)
}
```

```
main.dif:4:47: error[R29]: `600` is a decimal number here, which is the mode 0o1130
  hint: write 0o600
```

- **Grenze der Dateigröße** (`ulimit -f`): sie ergibt `Other(path, "File too large")`, das Programm wird dabei nicht vom Signal `SIGXFSZ` beendet.

**Kopieren.** `io.copy_file(from, to)` liest und schreibt in Stücken, die Datei steht nie ganz im Speicher. Einem Link `from` wird gefolgt.

- **Nichts wird überschrieben.** Gibt es `to`, bleibt es, wie es ist, und der Fehler ist `Other(to, "File exists; replace: true overwrites it")`: bei einer Datei mit demselben Inhalt, einem Ordner, einem Gerät und einem Link, auch wenn dessen Ziel fehlt. Die Kopie entsteht als `.dif-tmp.…` im selben Ordner und bekommt ihren Namen wie bei `fs.rename` (§4.6a) in einem Schritt, der scheitert, wenn es ihn gibt; zwischen Prüfen und Anlegen liegt keine Lücke, und von zwei gleichzeitigen Kopien gelingt genau eine. Kann das Dateisystem beides nicht, wird `to` selbst neu angelegt (`O_EXCL`) und gelöscht, wenn das Schreiben scheitert; nur dort sieht ein anderes Programm die halbe Datei.
- **`replace: true`** ersetzt den Inhalt nach den Regeln von „Schreiben“; einem Link `to` wird dann gefolgt.
- **Alte Aufrufe.** Bis 0.3.0 überschrieb `io.copy_file(from, to)`. Der Aufruf ist heute so gültig wie damals und nichts am Programm zeigt, für welche Fassung er geschrieben wurde: darum gibt es keine Meldung und keinen Fix beim Übersetzen, sondern den Fehler zur Laufzeit, der die Option nennt.

Der Fehler nennt den Pfad, an dem es scheiterte: `from`, wenn sich die Quelle nicht öffnen oder lesen lässt (ein Ordner ist `Other`), sonst `to`; die Quelle wird zuerst geöffnet. Sind beide dieselbe Datei, auch über symbolische oder harte Links, bleibt sie unverändert, und der Fehler ist `Other(to, "is the same file as the source <from>")`.

**Cache-Ordner.** `os.cache_dir(app)` liefert `$XDG_CACHE_HOME/<app>`, wenn die Variable ein absoluter Pfad ist, sonst `$HOME/.cache/<app>`. Fehlende Ordner auf dem Weg dorthin legt der Aufruf an, nur für den Nutzer zugänglich (`0700`); vorhandene behalten Rechte und Inhalt. Fehler:

- `app` ist ein einzelner Ordnername. Leer, `.`, `..` oder mit `/` oder einem NUL-Zeichen ist er `Other(app, reason)`; `reason` nennt den Grund (`the app name contains a slash`), und es entsteht kein Ordner.
- Wird `HOME` gebraucht und ist nicht gesetzt oder kein absoluter Pfad, ist das `Other("$HOME", "is not set")` bzw. `Other("$HOME", "is not an absolute path")`. Ist die benutzte Variable kein gültiges UTF-8, ist es `InvalidUtf8("$HOME")` bzw. `InvalidUtf8("$XDG_CACHE_HOME")`.
- Lässt sich ein Ordner nicht anlegen, nennt der Fehler diesen Ordner; steht dort eine Datei, ist er `Other(path, "Not a directory")`.

```dif
use std.io
use std.os

str describe(io.Err e): switch e {
case NotFound(path): "missing: {path}"
case NoPermission(path): "no permission: {path}"
case InvalidUtf8(path): "not UTF-8: {path}"
case Other(path, reason): "{path}: {reason}"
}

void main() {
	switch io.read_file("does-not-exist.txt") {
	case ok text: print(text.len())
	case err e: print(describe(e))
	}
	print(os.args().len())
	print(os.env("NO_SUCH_VARIABLE_XYZ") ?? "unset")
	if os.args().len() > 5: os.exit(3)
	print("done")
}
```

Ausgabe: `missing: does-not-exist.txt`, `0`, `unset`, `done`.

`write_lines` und `read_lines` sind das Paar zu `lines()`: das Beispiel schreibt eine Datei, liest sie zurück und liest eine fehlende Datei.

```dif
use std.io

void|io.Err main() {
	try io.write_lines("lines.txt", ["one", "", "three"])
	print(try io.read_lines("lines.txt"))
	switch io.read_lines("no-such-dir/lines.txt") {
	case ok ls: print(ls.len())
	case err e: print(e)
	}
}
```

Ausgabe: `["one", "", "three"]`, `Err.NotFound("no-such-dir/lines.txt")`.

Eine Datei kopieren; die Kopie ist nicht älter als die Quelle:

```dif
use std.fs
use std.io
use std.os

void|io.Err main() {
	try io.write_file("a.txt", "one\n")
	try io.copy_file("a.txt", "b.txt")
	print(try io.read_file("b.txt") == "one\n")
	print((try fs.info("b.txt")).mtime >= (try fs.info("a.txt")).mtime)
	print(io.copy_file("a.txt", "a.txt"))
	print(os.cache_dir("my/app"))
}
```

Ausgabe: `true`, `true`, `err(Err.Other("a.txt", "is the same file as the source a.txt"))`, `err(Err.Other("my/app", "the app name contains a slash"))`.

Eine Zeile mit `read_line` lesen (ohne Eingabe ist das Ergebnis `ok(none)` und `try` gibt `none`, `??` setzt den Vorgabewert ein):

```dif
use std.io

void|io.Err main() {
	str name = try io.read_line() ?? "world"
	print("hello {name}")
}
```

Ausgabe: `hello world`.

Ein Programm, das alle Zahlen seiner Eingabe addiert (hier mit leerer Eingabe):

```dif
use std.io

void|io.Err main() {
	int total = 0
	for str line in try io.lines(): total += line.trim().parse_int() ?? 0
	print(total)
}
```

Ausgabe: `0`.

```dif error R16
void main() {
	for str line in io.lines() {
		print(line)
	}
}
```

```
main.dif:2:18: error[R16]: `io` is not imported
  hint: add use std.io at the top of the file
```

### 4.6a `fs`

`use std.fs` lädt das Modul für Ordner und Dateien (R16). Jeder Fehler ist ein `io.Err` (§4.6) mit dem Pfad, an dem es scheiterte.

```text
enum Kind {
    File
    Folder
    Link
    Other
}

struct Info {
    Kind kind
    int size
    int mtime
    int mode
}
```

| Signatur | Verhalten | Wirkung |
|---|---|---|
| `[]str\|io.Err fs.list(str dir)` | die Namen im Ordner `dir`, nach Bytes sortiert, ohne `.` und `..`; nur die Namen, nicht die Pfade (dafür `join`). Ist ein Name kein gültiges UTF-8, ist das ganze Ergebnis `InvalidUtf8(dir)` | |
| `fs.Info\|io.Err fs.info(str path)` | was unter `path` steht. Einem Link wird nicht gefolgt: er ist ein `Link` mit eigener Größe und Zeit; wer durch Ordner läuft, gerät so nie in einen Kreis. `Other` ist alles andere (Gerät, Pipe, Socket). `size` sind Bytes. `mtime` ist, wann der Inhalt zuletzt geändert wurde, in Nanosekunden seit dem 1. Januar 1970 UTC, davor negativ, so genau, wie das Dateisystem es speichert; passt die Zeit nicht in ein `int` (ab dem Jahr 2262), ist das `Other`. `mode` sind die Rechte, die unteren zwölf Bits (`0o7777`): auch setuid, setgid und sticky, damit man sie sieht und `io.write_file(…, mode: info.mode)` sie ganz übernimmt; die Art steht in `kind` | |
| `str\|io.Err fs.real_path(str path)` | der absolute Pfad von `path` ohne Links, `.` und `..`, so wie ihn das System auflöst: `link/..` ist der Ordner über dem Ziel des Links. Zwei Pfade mit demselben Ergebnis meinen dieselbe Stelle; harte Links haben verschiedene. Alles auf dem Weg muss es geben (`NotFound`); führen Links im Kreis, ist es `Other`, ist das Ergebnis kein gültiges UTF-8, `InvalidUtf8`; jeder Fehler nennt `path`, wie es gegeben war. Eine Funktion, die einen Pfad nur als Text aufräumt, gibt es nicht: ohne nachzusehen wäre `link/..` falsch | |
| `str\|io.Err fs.read_link(str path)` | wohin der Link `path` zeigt, genau wie es in ihm steht und in voller Länge: nichts wird aufgelöst, und das Ziel muss es nicht geben. Ein Ziel ohne `/` am Anfang gilt ab dem Ordner des Links, nicht ab dem aktuellen: `fs.join("bin", target)` für den Link `bin/tool`. Ist `path` da, aber kein Link, ist es `Other` mit `not a link`; fehlt `path`, `NotFound`; ist das Ziel kein gültiges UTF-8, `InvalidUtf8`; jeder Fehler nennt `path` | |
| `void\|io.Err fs.make_dir(str path)` | legt den Ordner an und die fehlenden darüber, mit den Rechten `0777` ohne die Bits der `umask`. Gibt es ihn schon, auch über einen Link, ist es kein Fehler. Steht etwas anderes im Weg, nennt der Fehler dieses: `Other("a/file", "Not a directory")`; die Ordner davor sind dann angelegt | legt Ordner an |
| `void\|io.Err fs.remove(str path)` | löscht eine Datei, einen Link (nie sein Ziel) oder einen leeren Ordner; ein Ordner mit Inhalt ist `Other` | löscht |
| `void\|io.Err fs.rename(str from, str to)` | gibt der Datei, dem Link oder dem Ordner `from` den Pfad `to` (siehe „Umbenennen“ unten) | benennt um |
| `str fs.join(str dir, str name)` | `dir` und `name` mit genau einem `/` dazwischen, gleich wie viele an dieser Stelle stehen: `join("a/", "/b")` ist `a/b`, `join("/", "b")` ist `/b`; ist einer der beiden leer, ist es der andere | |

Ein leerer Pfad ist `NotFound("")`. Ein Pfad mit einem NUL-Zeichen ist `Other(path, reason)`; er wird nie abgeschnitten.

**Umbenennen.** `fs.rename` überschreibt nichts. Gibt es `to`, ist das `Other(to, "File exists")`, auch wenn `to` eine Datei mit demselben Inhalt, ein leerer Ordner oder `from` selbst ist. Prüfen und Umbenennen sind ein Schritt des Betriebssystems: auch was ein anderes Programm im selben Augenblick anlegt, bleibt stehen. Kann das Dateisystem das nicht, bekommt eine Datei zuerst den zweiten Namen `to` (was ebenfalls scheitert, wenn es `to` gibt) und verliert dann den ersten; geht auch das nicht oder ist `from` dort ein Ordner, ist es ein Fehler `Other`. Der Fehler nennt `from`, wenn es `from` nicht gibt, sonst `to`; in ein anderes Dateisystem lässt sich nicht umbenennen (`Other`).

**`os.mtime` gibt es nicht mehr.** Der Aufruf ist `R4`, der Hinweis nennt `fs.info`. Einen Fix gibt es nicht: `os.mtime` folgte Links, `fs.info` tut es nicht.

```dif
use std.fs
use std.io

void|io.Err main() {
	try fs.make_dir("shop/old")
	try io.write_file("shop/b.txt", "pears")
	try io.write_file("shop/a.txt", "apples")
	for str name in try fs.list("shop") {
		fs.Info info = try fs.info(fs.join("shop", name))
		switch info.kind {
		case File: print("{name} {info.size}")
		case Folder: print("{name}/")
		case Link, Other: print("{name}?")
		}
	}
	print(fs.rename("shop/a.txt", "shop/b.txt"))
	try fs.rename("shop/a.txt", "shop/old/a.txt")
	print(fs.remove("shop/old"))
	try fs.remove("shop/old/a.txt")
	print(try fs.list("shop/old"))
	print(fs.info("shop/a.txt"))
}
```

```
a.txt 6
b.txt 5
old/
err(Err.Other("shop/b.txt", "File exists"))
err(Err.Other("shop/old", "Directory not empty"))
[]
err(Err.NotFound("shop/a.txt"))
```

```dif error R4
use std.os

void main() {
	print(os.mtime("a.txt") ?? 0)
}
```

```
main.dif:4:8: error[R4]: `os` has no function `mtime`: `fs.info` says when a file was changed
  hint: with `use std.fs`, fs.info("a.txt") gives an fs.Info with the field mtime; it follows no link
```

### 4.6b `time`

`use std.time` lädt das Modul für Uhr, Warten und Datum (R16). Jede Zeit ist ein `int` in Nanosekunden, wie `fs.Info.mtime`; eine Spanne schreibt man mit ihrer Einheit, `20ms` oder `2min` (§1.4).

```text
struct Date {
    int year
    int month
    int day
    int hour = 0
    int minute = 0
    int second = 0
}
```

| Signatur | Verhalten | Wirkung |
|---|---|---|
| `int time.now()` | die Uhrzeit: Nanosekunden seit dem 1. Januar 1970 UTC. Sie springt, wenn die Uhr des Systems gestellt wird. Ab dem Jahr 2262 bricht der Aufruf mit einem Überlauf ab (R29) | |
| `int time.ticks()` | eine Uhr, die nie zurückgeht. Ihr Anfang ist nicht festgelegt, nur der Abstand zweier Aufrufe im selben Programm sagt etwas | |
| `void time.sleep(int nanoseconds)` | wartet mindestens so lange, auch wenn ein Signal eintrifft; vorher zeigt es, was mit `print` geschrieben wurde. Negativ bricht ab: `sleep: -1 nanoseconds is less than 0` | wartet |
| `time.Date time.utc(int nanoseconds)` | Datum und Uhrzeit in UTC; der Rest unter einer Sekunde fällt weg, auch vor 1970 zur früheren Sekunde hin (`utc(-1)` ist `1969-12-31T23:59:59Z`) | |
| `?int Date.nanoseconds()` | zurück: Nanosekunden seit 1970. `none`, wenn es das Datum nicht gibt (29. Februar 2023, Monat 13, Stunde 24, Sekunde 60) oder es nicht in ein `int` passt; möglich sind `1677-09-21T00:12:44Z` bis `2262-04-11T23:47:16Z` | |
| `str Date.text()` | `2026-12-31T18:05:09Z` (ISO 8601), das Jahr mit mindestens vier Ziffern; die Felder werden nicht geprüft | |

**Entfallene Konstanten.** `time.MILLISECOND`, `time.SECOND`, `time.MINUTE`, `time.HOUR` und `time.DAY` gibt es nicht mehr. Sie sind `R4.time_constant`, Meldung `` `5 * time.SECOND` does not exist: a span of time is a number with a unit ``, Hinweis `write 5s`, mit Fix. Ein Produkt mit einer dezimalen Zahl direkt daneben wird ganz ersetzt, in beiden Reihenfolgen (`-5 * time.SECOND` → `-5s`); sonst steht `1s` an der Stelle der Konstante: `n * time.SECOND` → `n * 1s`. Der Wert bleibt immer derselbe.

```dif error R4
use std.time

void main() {
	time.sleep(5 * time.SECOND)
}
```

**Zahl ohne Einheit (R29).** `time.sleep(5)` wartet 5 Nanosekunden, also so gut wie nicht. Steht direkt als Argument von `time.sleep` ein ganzzahliges Literal von 1 bis 999 999, also weniger als eine Millisekunde, ist das der Fehler `R29.sleep_unit`, auch in Klammern und in jeder Schreibweise (`0x5`, `5_0`): `` `5` is 5 nanoseconds here, so `time.sleep` returns at once ``, Hinweis `write 5s for seconds or 5ms for milliseconds`. Ein `fix` gibt es nicht, denn die gemeinte Einheit steht nicht fest. Erlaubt bleiben 0, Zahlen ab 1 000 000, Zahlen mit Einheit (`5ns`) sowie Konstanten, Variablen und Ausdrücke. Ein gespeicherter Funktionswert (`void(int) pause = time.sleep`) wird nicht geprüft.

Der Kalender ist der gregorianische, auch vor seiner Einführung; Schaltsekunden kennt er nicht. Zeitzonen und Sommerzeit gibt es nicht: ein `Date` ist immer UTC.

```dif
use std.time

void main() {
	int start = time.ticks()
	time.sleep(20ms)
	print(time.ticks() - start >= 20ms)
	time.Date date = time.utc(1_798_740_309s)
	print("{date.text()} {date.year}")
	print(time.Date{year: 2024, month: 2, day: 29}.nanoseconds())
	print(time.Date{year: 2023, month: 2, day: 29}.nanoseconds())
}
```

```
true
2026-12-31T18:05:09Z 2026
some(1709164800000000000)
none
```

### 4.6c `random`

`use std.random` lädt das Modul für Zufallszahlen (R16). Eine Quelle `random.Source` ist ein gewöhnlicher Wert: eine Kopie gibt dieselben Zahlen noch einmal, und nirgends gibt es eine versteckte gemeinsame Quelle. **Nicht für Passwörter, Schlüssel und anderes, das niemand erraten darf:** aus einer Ausgabe lassen sich alle folgenden berechnen.

| Signatur | Verhalten | Wirkung |
|---|---|---|
| `random.Source random.seeded(int seed)` | eine Quelle, die für denselben Startwert auf jedem System dieselbe Folge gibt | |
| `random.Source random.source()` | eine Quelle mit einem Startwert vom Betriebssystem, bei jedem Aufruf ein anderer | |
| `int Source.between(mut self, int lo, int hi)` | eine Zahl von `lo` bis `hi`, beide eingeschlossen, alle gleich häufig, auch über den ganzen Bereich von `int`. `lo > hi` bricht ab: `between: 6 is greater than 1` | ändert |
| `f64 Source.fraction(mut self)` | eine Zahl in `0 … 1`, ohne die 1: ein Vielfaches von 2^-53, alle gleich häufig | ändert |
| `?T random.pick[T](mut Source r, []T xs)` | ein Element der Liste, alle gleich häufig; `none` bei einer leeren Liste | ändert `r` |
| `void random.shuffle[T](mut Source r, mut []T xs)` | bringt die Liste in eine zufällige Reihenfolge | ändert `r` und `xs` |

`pick` und `shuffle` sind Funktionen, weil eine Methode nur die Typparameter ihres Empfängers hat (R27).

**Verfahren.** Die Folge ist Teil der Sprache. Die Quelle ist SplitMix64 (Steele, Lea, Flood 2014): ihr Zustand ist die Zahl `state`, anfangs die 64 Bits des Startwerts. Jeder Schritt addiert `0x9e3779b97f4a7c15` modulo 2^64 zum Zustand; das Ergebnis `x` ist `z ^ (z >> 31)` nach `z = state`, `z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9` und `z = (z ^ (z >> 27)) * 0x94d049bb133111eb`.

- `between` mit `n = hi - lo + 1` Möglichkeiten nimmt das erste `x` unter dem größten Vielfachen von `n`, das nicht über 2^64 liegt, und gibt `lo + x % n`; sind es alle 2^64, die 64 Bits von `x` als `int`.
- `fraction` ist `(x >> 11) / 2^53`.
- `pick` nimmt `xs[between(0, xs.len() - 1)]`, bei einer leeren Liste ohne einen Schritt.
- `shuffle` tauscht für `i` von 1 bis `xs.len() - 1` die Elemente `i` und `between(0, i)`.

```dif
use std.random

void main() {
	random.Source r = random.seeded(42)
	print([r.between(1, 6), r.between(1, 6), r.between(1, 6)])
	[]int cards = range(1, 6)
	random.shuffle(mut r, mut cards)
	bool all = cards.len() == 5 && cards.contains(1)
	print("{all} {r.fraction() < 1}")
	[]str names = []
	print(random.pick(mut r, names))
}
```

```
[2, 2, 1]
true true
none
```

### 4.6d `math`

`use std.math` lädt das Modul (R16); es hat die Konstante `f64 math.PI`, `3.141592653589793`. Die Rechnungen sind Methoden an `f64` (§4.3).

```dif
use std.math

void main() {
	f64 angle = 30 * math.PI / 180
	print("{angle.sin().fixed(3)} {(2.0).pow(10)} {(-1.0).ln()}")
}
```

```
0.500 1024 NaN
```

### 4.6e `process`

`use std.process` lädt das Modul, das andere Programme startet (R16). Ein Aufruf startet das Programm, wartet auf sein Ende und liefert seine Ausgabe als Text. Programme im Hintergrund und Ausgabe, während das Programm noch läuft, gibt es nicht.

```text
struct Output {
    str stdout
    str stderr
}

enum Err {
    NotFound(str program)
    NoPermission(str program)
    Failed(str program, int code, Output output)
    Killed(str program, int signal, Output output)
    TimedOut(str program, Output output)
    InvalidUtf8(str program)
    Other(str program, str reason)
}
```

| Signatur | Verhalten | Wirkung |
|---|---|---|
| `str\|process.Err process.run([]str args, str input = "", ?int limit = none)` | startet `args[0]` mit den übrigen Argumenten und liefert, was es auf stdout schrieb. Was ein erfolgreiches Programm auf stderr schrieb, steht danach auf dem eigenen stderr, mit einem Zeilenumbruch am Ende | startet ein Programm |
| `process.Output\|process.Err process.output([]str args, str input = "", ?int limit = none)` | dasselbe, liefert aber beide Ausgaben und schreibt selbst nichts | startet ein Programm |

**Das Programm.** `args[0]` ohne `/` wird in den Ordnern von `PATH` gesucht (ohne `PATH` in `/bin` und `/usr/bin`; ein leerer Eintrag ist der Arbeitsordner), sonst ist es ein Pfad. Die Argumente kommen an, wie sie sind: keine Shell liest sie, auch nicht ersatzweise für eine Datei ohne `#!`-Zeile. Umgebung und Arbeitsordner sind die eigenen. Argumente kann jeder auf dem Rechner lesen; ein Geheimnis gehört in `input`.

**Eingabe und Ausgabe.** `input` steht dem Programm auf stdin zur Verfügung. Ist es leer, ist stdin leer, nie die Eingabe des eigenen Programms. Schreiben und Lesen geschehen gleichzeitig: keine Menge an Ein- und Ausgabe lässt den Aufruf hängen. Liest das Programm seine Eingabe nicht zu Ende, ist das kein Fehler. Außer stdin, stdout und stderr erbt das Programm keine offene Datei. Was mit `print` geschrieben wurde, ist vor dem Start ausgegeben.

**Ende.** Der Aufruf endet mit dem gestarteten Programm. Hat dieses selbst Programme gestartet, die noch laufen und seine Ausgabe offen halten, wartet er nicht auf sie: er liefert, was bis dahin da ist. Jedes andere Ende als der Exit-Code 0 ist ein Fehler:

| Fehler | Ursache |
|---|---|
| `NotFound(program)` | es gibt das Programm nicht. Das meldet der Start selbst; ein Programm, das mit 127 endet, ist `Failed(program, 127, …)` |
| `NoPermission(program)` | das Betriebssystem erlaubt den Start nicht, oder es ist ein Ordner |
| `Failed(program, code, output)` | Exit-Code ungleich 0, mit beiden Ausgaben |
| `Killed(program, signal, output)` | ein Signal beendete das Programm |
| `TimedOut(program, output)` | die Frist lief ab; `output` ist, was bis dahin kam |
| `InvalidUtf8(program)` | eine der Ausgaben ist kein gültiges UTF-8, gleich wie das Programm endete. Ein letztes Zeichen, das durch `Killed` oder `TimedOut` nur zum Teil ankam, fehlt dagegen ohne Fehler |
| `Other(program, reason)` | alles andere: eine leere Liste (`program` ist dann leer), ein NUL-Zeichen in einem Argument (nie ein Abschneiden), ein fehlender Interpreter hinter `#!`, zu viele Prozesse oder offene Dateien |

`program` ist in jedem Fehler `args[0]`, wie es im Aufruf steht.

**Der Fehler als Satz.** `str process.Err.text()` gibt den Satz, der auch am Ende von `main` steht (R12):

| Fehler | Satz |
|---|---|
| `NotFound("gti")` | `gti was not found: no such program` |
| `NoPermission("gti")` | `no permission to run gti` |
| `Failed("git", 3, output)` | `git ended with exit code 3: no such branch`; hinter dem `:` steht die letzte nicht leere Zeile von `output.stderr` ohne Leerraum am Rand, ohne eine solche Zeile fehlt der Teil ab dem `:` |
| `Killed("git", 15, output)` | `git was ended by signal 15` |
| `TimedOut("git", output)` | `git was stopped at its time limit` |
| `InvalidUtf8("git")` | `the output of git is not UTF-8` |
| `Other("git", "Exec format error")` | `cannot run git: Exec format error` |

`program` und `reason` stehen ohne Anführungszeichen oder in der Textform, nach derselben Regel wie `path` in §4.6. Die Zeile von stderr bleibt auch mit `"` und `\` wie sie ist und steht nur mit einem Steuerzeichen in der Textform. `input` und die Argumente hinter dem Programm kommen in keinem Satz vor: dort kann ein Geheimnis stehen.

```dif fails "sh ended with exit code 3: broken"
use std.process

void|process.Err main(): print(try process.run(["sh", "-c", "echo broken >&2; exit 3"]))
```

**Frist.** `limit` ist eine Zeit in Nanosekunden (§4.6b) ab dem Start. Ohne die Option gibt es keine; 0 und weniger bricht ab: `run: a limit of 0 nanoseconds is not more than 0` (R14). Mit Frist läuft das Programm in einer eigenen Prozessgruppe. Läuft sie ab, beendet `SIGKILL` die ganze Gruppe, also auch, was das Programm gestartet hat; nur wer sich selbst eine andere Gruppe gegeben hat, bleibt. Endet das Programm vor der Frist, wird nichts beendet. Ohne Frist bleibt das Programm in der Gruppe des eigenen: Strg+C erreicht beide, und es kann am Terminal nach einem Passwort fragen. Mit Frist kann es das nicht.

Ein ganzzahliges Literal von 1 bis 999 999 direkt als `limit` ist `R29.limit_unit` (wie bei `time.sleep`, §4.6b): `` `5` is 5 nanoseconds here, so `limit` stops the program at once ``, Hinweis `write 5s for seconds or 5ms for milliseconds`. Konstanten, Variablen und Ausdrücke werden nicht geprüft.

**Entfallen: `process.Command`.** Das struct für Eingabe und Frist gibt es nicht mehr, es ist `R4.process_command`. An `process.Command{args: …, input: …, limit: …}.run()` ist der Hinweis der neue Aufruf, `process.output(…, input: …, limit: …)`, mit Fix, wenn er dasselbe tut. Ohne Fix bleibt es, wenn

- `args` nicht als erstes Feld steht und einer der Werte bis dort mehr ist als Literal, Name oder Feld: die Werte würden in anderer Reihenfolge berechnet;
- der Wert von `limit` beim Übersetzen nicht bekannt ist: 0 hieß ohne Frist und bricht jetzt ab. Ein bekanntes 0 entfällt;
- Kommentare oder Zeilen verloren gingen. Steht `args` vorn, bleiben sie erhalten.

An jeder anderen Stelle, etwa einer Variable dieses Typs, nennt der Hinweis nur die Form des Aufrufs.

```dif error R4
use std.process

void main() {
	print(process.Command{args: ["sort"], input: "b\na\n", limit: 10s}.run())
}
```

```
main.dif:4:8: error[R4]: `process.Command` does not exist: `process.output` takes `input` and `limit` in the call
  hint: process.output(["sort"], input: "b\na\n", limit: 10s)
```

**Stirbt das eigene Programm**, auch durch einen Abbruch oder `SIGKILL`, beendet Linux das gestartete mit `SIGKILL`. Das gilt nicht für Programme, die das gestartete selbst gestartet hat, und nicht für solche, die beim Start andere Rechte bekommen (`sudo` und andere mit setuid, setgid oder Capabilities). Auf anderen Systemen gilt es gar nicht.

**Signale.** Das Programm startet ohne gesperrte Signale, und `SIGPIPE` beendet es wie üblich. Was das eigene Programm sonst ignoriert, ignoriert auch das gestartete (`nohup`).

```dif
use std.process

void main() {
	print(process.output(["sort", "-r"], input: "b\na\nc\n", limit: 10s))
	print(process.run(["printf", "%s|", "a b", "$HOME"]))
	print(process.run(["no-such-program"]))
	switch process.run(["sh", "-c", "echo broken >&2; exit 3"]) {
	case ok text: print(text)
	case err Failed(_, code, output): print("{code}: {output.stderr.trim_end()}")
	case err e: print(e)
	}
}
```

```
ok(Output{stdout: "c\nb\na\n", stderr: ""})
ok("a b|$HOME|")
err(Err.NotFound("no-such-program"))
3: broken
```

```dif error R13
use std.process

void main() {
	process.run(["true"])
}
```

```
main.dif:4:2: error[R13]: result of `process.run(["true"])` is never used
  hint: use it with try, ?? or switch, or discard it explicitly with `_ = process.run(["true"])`
```

### 4.6f `json`

`use std.json` lädt das Modul, das JSON liest und schreibt (R16): Text wird ein Wert eines Typs aus dem Programm (`decode`, `encode`) oder ein Baum aus `json.Value` (`parse`, `write`), und umgekehrt.

```text
enum Value {
    Null
    Flag(bool on)
    Number(str text)
    Text(str text)
    List([]Value items)
    Object(map[str]Value fields)
}

struct Err {
    int line
    int column
    str reason
}
```

| Signatur | Verhalten | Wirkung |
|---|---|---|
| `T\|json.Err json.decode[T](str text, bool strict = false)` | liest genau einen Wert vom Typ der Stelle (R27): `User u = try json.decode(text)`, `[]User users = json.decode(text) ?? []`. Mit `strict: true` ist ein Schlüssel ohne Feld ein Fehler | |
| `str json.encode[T](T value)` | schreibt ihn ohne Leerraum | |
| `json.Value\|json.Err json.parse(str text)` | liest genau einen Wert | |
| `str json.write(json.Value value)` | schreibt ihn ohne Leerraum: `{"a":1,"b":[true,null]}` | |
| `?json.Value Value.at([]str path)` | der Wert am Ende des Wegs: ein Name für ein Feld, eine Zahl ab 0 für eine Stelle in einer Liste (`["choices", "0", "text"]`). `none`, wenn es ihn nicht gibt; der leere Weg ist der Wert selbst | |
| `bool Value.set(mut self, []str path, json.Value value)` | setzt den Wert am Ende des Wegs. Nur das letzte Feld darf neu sein, es kommt hinten an; eine Stelle in einer Liste muss es geben. Sonst `false`, und nichts ist geändert | ändert |
| `str Err.text()` | `line 3, column 5: expected a value, found "]"` | |

**Werte.** `Number` enthält die Zahl, wie sie im Text steht: `0.10`, `1E400` und 30 Ziffern bleiben erhalten, gerundet wird nichts. Rechnen kann man damit nach `text.parse_int()` oder `text.parse_f64()` (§4.2). `Text` und die Schlüssel enthalten die Zeichen selbst, nicht ihre Escapes. Die Felder behalten die Reihenfolge des Textes (R30). Als Stelle in einer Liste gilt nur die kürzeste Schreibweise: `"01"` und `"+1"` sind keine.

**Lesen ist streng** nach RFC 8259. Ein Fehler nennt die erste Stelle, an der der Text kein JSON mehr ist; Zeile und Spalte zählen ab 1, eine Zeile endet mit `\n`, und Spalten zählen Zeichen wie in den Meldungen des Compilers (§0.1). Fehler sind auch:

| Text | Stelle |
|---|---|
| ein Schlüssel, der im selben Objekt schon steht (nach dem Auflösen der Escapes verglichen) | der zweite Schlüssel |
| ein Komma vor `]` oder `}` | die Klammer |
| eine Zahl mit einer Null vorn (`01`), ohne Ziffer vor oder hinter dem Punkt, mit `+` davor; `NaN`, `Infinity` | die Null, die fehlende Ziffer, das Zeichen |
| ein Kommentar, ein Text oder Schlüssel ohne doppelte Anführungszeichen | sein Anfang |
| eine Hälfte eines Surrogatpaars (`\ud800` ohne `\udc00` … `\udfff` dahinter) | das `\` der ersten |
| ein Escape, das JSON nicht kennt | sein `\` |
| ein Zeichen unter U+0020 in einem Text, das nicht als Escape geschrieben ist | das Zeichen |
| etwas hinter dem Wert | sein Anfang |
| ein leerer Text oder einer nur aus Leerraum | das Ende |
| mehr als 256 Listen und Objekte ineinander | die 257. Klammer |
| eine BOM am Anfang, Grund `a byte order mark (BOM) in front: save the text as UTF-8 without BOM` | 1:1 |

**Schreiben.** In Texten und Schlüsseln werden `"` und `\` zu `\"` und `\\`, U+0008, U+0009, U+000A, U+000C und U+000D zu `\b`, `\t`, `\n`, `\f` und `\r`, die übrigen Zeichen unter U+0020 zu `\u` mit vier Ziffern (`\u001f`). Alle anderen stehen da, wie sie sind, auch `/` und Zeichen außerhalb von ASCII. Was `parse` lieferte, liest `parse` nach `write` wieder als denselben Wert. Leerraum, Einrückung und die Schreibweise der Escapes des gelesenen Textes gehen verloren.

Ein Programm kann Werte bauen, die `parse` nie liefert:

- Eine `Number`, deren Text keine JSON-Zahl ist (`Number("NaN")`, `Number("")`, `Number("+1")`), bricht ab: `write: "NaN" is not a JSON number` (R14). Ungültiges JSON entsteht nie. Ein `f64` prüft man also vorher auf `NaN` und `inf`.
- Ein Wert mit mehr als 256 Ebenen wird geschrieben, gleich wie tief er ist. `parse` liest ihn nicht wieder.

```dif
use std.json

const str ANSWER = `
	{"choices": [
		{"message": {"role": "assistant", "content": "Hi \u00e4"}}
	], "usage": {"total": 12345678901234567890}}
	`

void|json.Err main() {
	json.Value answer = try json.parse(ANSWER)
	switch answer.at(["choices", "0", "message", "content"]) {
	case some Text(content): print(content)
	default: print("no content")
	}
	print(answer.at(["usage", "total"]))
	print(answer.set(["usage", "total"], Number("7")))
	print(answer.set(["usage", "by", "day"], Null))
	print(json.write(answer))
	print(json.parse("[1, 2,]"))
	print(json.parse("\{\"a\": 1,\n \"a\": 2\}"))
}
```

```
Hi ä
some(Value.Number("12345678901234567890"))
true
false
{"choices":[{"message":{"role":"assistant","content":"Hi ä"}}],"usage":{"total":7}}
err(Err{line: 1, column: 7, reason: "a comma in front of `]`"})
err(Err{line: 2, column: 2, reason: "the key \"a\" is there twice"})
```

#### Typisiert lesen und schreiben

| Typ | JSON |
|---|---|
| `bool` | `true`, `false` |
| `int`, `i8` … `u64` | eine Zahl ohne Punkt und Exponent, im Bereich des Typs |
| `f64` | eine Zahl; geschrieben in der Textform (R29), die genau denselben Wert ergibt |
| `str` | ein Text |
| `rune` | ein Text aus genau einem Zeichen |
| `?T` | `null` für `none`, sonst `T` |
| `[]T` | eine Liste |
| `map[str]T` | ein Objekt, in der Reihenfolge der Map |
| `struct` | ein Objekt; die Schlüssel sind die Feldnamen, wie sie im Programm stehen, geschrieben in ihrer Reihenfolge |
| `enum` | eine Variante ohne Werte ist ihr Name als Text, `"Red"`; eine mit Werten ein Objekt mit dem Namen als einzigem Schlüssel, `{"Circle": {"radius": 2}}` |
| `json.Value` | jedes JSON; so bleibt ein Teil ohne feste Form lesbar |

Ein generischer Typ zählt mit seinen Argumenten, und ob ein Typ `pub` ist, spielt keine Rolle. `decode` nach `encode` ergibt denselben Wert, solange er höchstens 256 Ebenen hat.

**Lesen.** Es gelten alle Regeln von `parse`, dazu:

- **Ein Feld fehlt:** `?T` ohne Standardwert ist `none`, ein Feld mit Standardwert bekommt ihn. Sonst ist es ein Fehler am Anfang des Objekts, `` the field `age` is missing ``. Werte einer Variante haben keinen Standardwert.
- **Ein Schlüssel ohne Feld** wird übersprungen, auch sein Wert muss aber gültiges JSON sein. Ein Dienst darf so Felder ergänzen, ohne dass das Programm bricht. Der Preis: beim Zurückschreiben fehlen sie, und ein Tippfehler in einer Datei fällt nicht auf. Mit `strict: true` ist ein solcher Schlüssel ein Fehler an seiner Stelle, mit dem ähnlichsten Feld, falls eines ähnlich genug ist: `` `User` has no field "agee"; did you mean `age`? ``. Das gilt auf jeder Ebene und für die Werte einer Variante (`` `Circle` has no value "colour" ``); `map[str]T` und `json.Value` nehmen weiter jeden Schlüssel. Der unbekannte Schlüssel wird vor einem fehlenden Feld gemeldet, denn meist ist er der Grund dafür. Groß- und Kleinschreibung zählt.
- **`null`** passt nur zu `?T` und `json.Value`, auch wenn das Feld einen Standardwert hat. Ganz außen zählt an einer Stelle `?T` nur `T` (R27): `?int n = try json.decode("null")` ist ein Fehler.
- **Nichts wird umgedeutet:** `"12"`, `1.0` und `1e3` sind keine ganzen Zahlen; eine Zahl, die nicht in den Typ passt, ist ein Fehler.
- **Der Grund nennt den Weg** zur Stelle, wenn sie nicht ganz außen liegt: `users[2].age: expected a whole number, found "x"`. Ein Schlüssel, der kein Name sein könnte, steht so da: `limits["max-files"]`.

Schlüssel, die keine Feldnamen sein können (`max-tokens`, `type`), liest man als `map[str]json.Value` oder mit `parse` und `at`. Eine Umbenennung am Feld gibt es nicht.

**Schreiben.** Ein `f64`, der `NaN` oder unendlich ist, bricht ab: `encode: NaN is not a JSON number` (R14), wie bei `write`. `none` wird als `null` geschrieben, auch in einem Feld. Ein `enum` oder `struct`, das sich selbst enthält, schreibt `encode` rekursiv; sehr tiefe Werte beendet `stack overflow` (R14).

**Ohne Form.** Funktionen, `T|E`, Maps mit anderen Schlüsseln als `str`, `??T` und `?json.Value` (in beiden hieße `null` zweierlei), die Zahlen von C (R17), `io.Err` und `secret.Text` (§4.6i) sind kein JSON. Kommt so ein Typ irgendwo in `T` vor, ist das `R28.no_json_form` am Aufruf. Die Meldung nennt den Typ und sein Feld. Steht der Aufruf in einer generischen Funktion, steht sie dort, wo das Programm diese mit dem Typ aufruft.

Die Umwandlung schreibt der Compiler für jeden Typ, den ein Programm liest oder schreibt, in difficulty. Zur Laufzeit gibt es keine Beschreibung der Typen.

```dif
use std.json

enum Access {
	Everyone
	Group(str name, int level)
}

struct Editor {
	int tab = 4
	?str font
}

struct Settings {
	str name
	Editor editor
	[]Access access = []
}

const str FILE = `
	{
		"name": "work",
		"editor": {"font": "Mono"},
		"access": ["Everyone", {"Group": {"name": "staff", "level": 2}}],
		"version": 3
	}
	`

void|json.Err main() {
	Settings settings = try json.decode(FILE)
	print(settings.editor.tab)
	print(json.encode(settings))
	Settings|json.Err wrong = json.decode(FILE.replace("2", "\"two\""))
	print(wrong)
}
```

```
4
{"name":"work","editor":{"tab":4,"font":"Mono"},"access":["Everyone",{"Group":{"name":"staff","level":2}}]}
err(Err{line: 4, column: 57, reason: "access[1].Group.level: expected a whole number, found \"two\""})
```

```dif error R28
use std.json

struct Button {
	str label
	void() on_click
}

str saved(Button button) {
	return json.encode(button)
}
```

```
main.dif:9:9: error[R28]: `Button` has no JSON form: its field `on_click` is `void()`, and a function is no data
  hint: give the data a struct of its own, with only what JSON can hold
```

### 4.6g `cli`

`use std.cli` lädt das Modul, das ein `struct` aus der Kommandozeile füllt und die Hilfe schreibt (R16). Für Programme mit Befehlen ist es ein `enum`.

```text
enum Err {
    Help(str text)
    Wrong(str message)
}
```

| Signatur | Verhalten | Wirkung |
|---|---|---|
| `T cli.options[T]()` | liest `os.args()` in ein `T`. `--help` und `-h` schreiben die Hilfe auf stdout und beenden das Programm mit 0; ein falscher Aufruf schreibt eine Zeile auf stderr, `name: meldung`, und beendet es mit 2 (`os.exit`) | liest, beendet |
| `T\|cli.Err cli.parse[T]([]str args)` | dasselbe mit einer Liste, ohne Ausgabe und ohne Ende: für Tests | |
| `str cli.Err.text()` | der Text der Hilfe oder die Meldung | |

`T` kommt von der Stelle (R27): `Options options = cli.options()`.

**Argument oder Option.** Darüber entscheidet allein die Vorgabe des Feldes:

| Feld | Kommandozeile |
|---|---|
| `str from` | ein Argument nach seinem Platz, es muss da sein |
| `?str folder` | ein Argument, das fehlen darf (`none`) |
| `[]str files` | alle übrigen Argumente, auch keines |
| `int limit = 10` | die Option `--limit 5` oder `--limit=5` |
| `?int seed = none` | dasselbe; ohne sie bleibt es bei der Vorgabe |
| `[]str without = []` | eine Option, die mehrmals stehen darf; kommt sie vor, ersetzt das die Vorgabe |
| `bool json = false` | `--json` |
| `bool color = true` | `--no-color` |
| `?bool pager = none` | `--pager` und `--no-pager` |

- **Namen.** Aus `_` wird `-` (`max_size`: `--max-size`); ein `_` am Anfang oder Ende entfällt, so gibt es auch `--type` (`type_`).
- **Typen.** `str`, `bool`, alle ganzen Zahlen, `f64` und `enum` ohne Werte, dazu `?T` und `[]T` davon. Eine Variante heißt in der Kommandozeile klein und mit `-`: `DarkBlue` ist `dark-blue`. Ganze Zahlen liest `parse_int()` (§4.2), im Bereich des Typs; `f64` liest `parse_f64()`, `NaN` und `inf` sind keine Zahl.
- **Optionen und Argumente** dürfen gemischt stehen. Was mit `-` beginnt, ist eine Option, außer `-` allein und `-` vor einer Ziffer oder einem Punkt (`-5`). Nach dem ersten `--` ist alles ein Argument, auch ein zweites `--`.
- **Der Wert einer Option** ist das nächste Argument, auch ein leeres. Sieht es selbst wie eine Option aus oder fehlt es, ist das ein Fehler; `--text=--x` geht immer. `--text=` ist ein leerer Text. Ein `bool` nimmt keinen Wert.
- **Streng.** Eine Option zweimal (außer bei `[]T`), eine unbekannte Option, ein Argument zu viel oder zu wenig sind Fehler. Es gibt keine Abkürzungen (`--lim`) und außer `-h` keine Kurzformen: eine neue Option soll keinen alten Aufruf ändern.
- **Hilfe zuerst.** `--help` oder `-h` irgendwo vor `--` zeigt die Hilfe, auch wenn sonst etwas falsch ist.

**Die Hilfe** nennt den Aufruf, den Kommentar über dem `struct`, die Argumente und die Optionen mit ihrem Kommentar, ihren Wörtern (`enum`) und ihrer Vorgabe. Ein Kommentar sind die `//`-Zeilen direkt über der Zeile des Feldes; er ändert nur diesen Text, nie das Verhalten. Seine Zeilen werden auf 80 Spalten neu umgebrochen; eine eingerückte Zeile bleibt, wie sie ist, eine leere trennt Absätze. Die Vorgabe ist der Wert, den das Feld beim Lesen hat, auch wenn im Programm ein Ausdruck steht; leerer Text, `none` und leere Listen stehen nicht da.

**Der Name des Programms** ist der, mit dem es gestartet wurde, ohne Ordner; bei `dif run` und `dif test` der Name der Datei ohne `.dif`. Nennt das System keinen oder ist er kein UTF-8, heißt es `program`.

**Meldungen** nennen den Ausweg, bei einem Tippfehler den gemeinten Namen. Text aus der Kommandozeile steht höchstens 60 Zeichen lang darin; Steuerzeichen und Zeichen, die die Schreibrichtung ändern, stehen als `\u{…}`, und der Text ist dann in Anführungszeichen. Ungültiges UTF-8 bricht ab wie bei `os.args()`.

**Am Feld** meldet `dif check` als `R28.no_cli_form`, was keine Kommandozeile füllen kann: einen anderen Typ, ein `secret.Text` (§4.6i), ein `bool` ohne Vorgabe, ein Argument hinter einer Liste, ein nötiges Argument hinter einem, das fehlen darf, zwei Felder mit demselben Namen und ein Feld `help`. Gehört der Typ der Standardbibliothek oder ist `T` weder `struct` noch `enum`, steht die Meldung am Aufruf.

Die Zuordnung schreibt der Compiler für jeden Typ in difficulty, wie bei `json` (§4.6f).

```dif
use std.cli

enum Format {
	Text
	Json
}

// Shows the longest lines of a file.
struct Options {
	// the file to read
	str file
	// how many lines to show
	int limit = 10
	// how to write them
	Format format = Text
}

void main() {
	Options|cli.Err read = cli.parse(["notes.txt", "--format", "json"])
	print(read)
	read = cli.parse(["notes.txt", "--limt=3"])
	print(read)
	read = cli.parse(["--help"])
	switch read {
	case err Help(text): print(text)
	default:
	}
}
```

```
ok(Options{file: "notes.txt", limit: 10, format: Format.Json})
err(Err.Wrong("there is no option `--limt`; did you mean `--limit`?"))
Usage: main [options] <file>

Shows the longest lines of a file.

Arguments:
  <file>             the file to read

Options:
  --limit <number>   how many lines to show (default 10)
  --format <word>    how to write them (text or json; default text)
  -h, --help         show this help

```

```dif error R28
use std.cli

struct Options {
	?str folder
	bool json
}

void main() {
	Options options = cli.options()
	print(options)
}
```

```
main.dif:5:7: error[R28]: `json` has no default, so it would be an argument, but a bool is an option: `--json`
  hint: bool json = false
```

#### Befehle

Ist `T` ein `enum`, ist jede Variante ein Befehl, der vor allen anderen Argumenten steht: `tasks add …`. Eine Variante hält nichts oder ein `struct`, für das alle Regeln oben gelten; Befehle in Befehlen gibt es nicht. Der Name entsteht wie bei Feldern aus einem `enum` (`PutIn`: `put-in`). Ein fehlender oder unbekannter Befehl ist ein Fehler, auch wenn eine Option oder `--` vor ihm steht.

`tasks --help` nennt die Befehle mit dem Kommentar über der Variante, sonst mit dem ersten Absatz des Kommentars über ihrem `struct`. `tasks add --help` zeigt die Hilfe dieses Befehls; dort steht der Kommentar des `struct`, sonst der der Variante.

Eine Variante mit anderen Werten und zwei Varianten, deren Namen sich nur in Bindestrichen unterscheiden, sind `R28.no_cli_form` an der Variante.

```dif
use std.cli

enum Command {
	// add a task
	Add(New task)
	// show all tasks
	List
}

struct New {
	str text
	bool urgent = false
}

void main() {
	Command|cli.Err command = cli.parse(["add", "buy milk", "--urgent"])
	print(command)
	command = cli.parse(["lits"])
	print(command)
	command = cli.parse(["--help"])
	switch command {
	case err Help(text): print(text)
	default:
	}
}
```

```
ok(Command.Add(New{text: "buy milk", urgent: true}))
err(Err.Wrong("there is no command `lits`; the commands are add, list"))
Usage: main <command>

Commands:
  add         add a task
  list        show all tasks

Options:
  -h, --help  show this help

`main <command> --help` shows what a command takes.

```

### 4.6h `csv`

`use std.csv` lädt das Modul, das Tabellen als Text liest und schreibt (R16): jede Zeile wird ein `struct` aus dem Programm (`decode`, `encode`) oder eine Liste von Texten (`parse`, `write`), und umgekehrt.

```text
struct Err {
    int line
    int column
    ?str name
    str reason
}
```

| Signatur | Verhalten | Wirkung |
|---|---|---|
| `[]T\|csv.Err csv.decode[T](str text, rune separator = ',', bool strict = false)` | liest eine Tabelle, deren erste Zeile die Spalten nennt; `T` ist ein `struct` und kommt von der Stelle (R27): `[]Sale sales = try csv.decode(text)`. Mit `strict: true` ist eine Spalte ohne Feld ein Fehler | |
| `str csv.encode[T]([]T rows, rune separator = ',')` | schreibt die Feldnamen und darunter jeden Wert | |
| `[][]str\|csv.Err csv.parse(str text, rune separator = ',')` | liest die Zellen, wie sie sind; die Namen der Spalten sind Zeile 0 | |
| `str csv.write([][]str rows, rune separator = ',')` | schreibt Zeilen aus Zellen. Hat eine keine Zelle oder nicht so viele wie die erste, bricht es ab: `write: rows[2] has 1 cell, rows[0] has 2` (R14) | |
| `str Err.text()` | `line 3, column 2 "price": expected a number, found "x"` | |

**Trennzeichen.** Ohne die Option `separator` ist es das Komma; ein deutsches Excel schreibt `;`: `csv.decode(text, separator: ';')`. Es wird nie geraten. Buchstaben und Ziffern aus ASCII, `"`, `+`, `-`, `.`, `_`, Zeilenenden und U+FEFF brechen ab: `csv: '7' cannot be the separator` (R14). So kann es nie in einer Zahl oder einem Feldnamen stehen.

**Lesen** nach RFC 4180:

- Eine Zelle steht zwischen Trennzeichen und behält alles, auch Leerraum am Rand. In `"…"` darf sie Trennzeichen und Zeilenenden enthalten, ein `"` steht darin doppelt.
- Eine Zeile endet mit `\n` oder `\r\n`, die letzte auch ohne. Ein U+FEFF (BOM) ganz vorn und leere Zeilen am Ende zählen nicht. Eine leere Zeile dazwischen ist eine Zeile aus einer leeren Zelle.
- Alle Zeilen haben so viele Zellen wie die erste.

Fehler nennen die Zeile des Textes, in der die Zelle beginnt (eine Zelle kann mehrere haben), und die Spalte der Tabelle, beide ab 1, dazu den Namen der Spalte, wenn die erste Zeile Namen hat. Den Inhalt anderer Zellen nennt ein Fehler nie.

| Text | Stelle |
|---|---|
| ein `"` in einer Zelle, die nicht damit beginnt; Text hinter dem schließenden `"`; ein `\r` ohne `\n` außerhalb von Anführungszeichen | das Zeichen |
| ein `"`, das nie geschlossen wird | wo die Zelle beginnt |
| eine Zeile mit zu wenigen oder zu vielen Zellen | der Anfang der Zeile; die erste Spalte, die fehlt oder zu viel ist |

#### Zeilen als `struct`

| Feld | Zelle |
|---|---|
| `str` | der Text, auch der leere; nichts wird abgeschnitten, `00123` behält seine Nullen |
| `rune` | genau ein Zeichen |
| `bool` | `true`, `false` |
| `int`, `i8` … `u64` | was `parse_int` liest (§4.2), im Bereich des Typs |
| `f64` | was `parse_f64` liest, auch `inf` und `NaN`; geschrieben in der Textform (R29) |
| `enum` ohne Werte | der Name der Variante, `Red` |
| `?T` | eine leere Zelle ist `none`, sonst `T` |

Leerraum gehört zur Zelle, auch bei Zahlen: `" 7"` ist ein Fehler. Ebenso `1,5`, mit einem Grund, der den Dezimalpunkt nennt.

- **Spalte und Feld** gehören zusammen, wenn sie gleich sind, nachdem alles klein geschrieben ist, jede Folge von Zeichen außer `a`–`z` und `0`–`9` zu einem `_` wurde und `_` am Rand entfällt: `First Name` ist `first_name`, `Price (EUR)` ist `price_eur`, `Größe` ist `gr_e`. Zwei Spalten für ein Feld sind ein Fehler an der zweiten.
- **Eine Spalte fehlt:** ein Feld mit Standardwert bekommt ihn, `?T` ohne einen ist `none`. Sonst ist es ein Fehler in Zeile 1 mit `column: 0`. Dasselbe gilt, wenn keine einzige Spalte zu einem Feld gehört, und für einen leeren Text. Enthält die erste Zeile ein anderes übliches Trennzeichen (`;`, Tab, `,`, `|`), nennt der Grund es mit dem Aufruf, der es nimmt.
- **Eine Spalte ohne Feld** wird übersprungen. Mit `strict: true` ist die erste davon ein Fehler, auch wenn sie keinen Namen hat: `` line 1, column 2 "Unit Pryce": `Sale` has no field for this column; did you mean `unit_price`? ``. Er kommt vor dem einer fehlenden Spalte.
- **Eine leere Zelle** ist bei allen Feldern außer `str` und `?T` ein Fehler, auch wenn das Feld einen Standardwert hat.

**Schreiben.** Zeilen enden mit `\n`, auch die letzte. In Anführungszeichen stehen nur Zellen, die sonst anders zurückkämen: mit Trennzeichen, `"`, `\n` oder `\r` darin, die leere als einzige ihrer Zeile und ein U+FEFF am Anfang des Textes. `parse` nach `write` ergibt dieselben Zeilen, `decode` nach `encode` dieselben Werte; ausgenommen sind `some("")` in einem `?str`, das als `none` zurückkommt, und `NaN`, das sich selbst nicht gleich ist. Am Inhalt ändert `csv` nichts: eine Zelle, die mit `=`, `+`, `-` oder `@` beginnt, kann ein Tabellenprogramm als Formel ausführen.

**Ohne Form.** Ist `T` ein `secret.Text` (§4.6i) oder kein `struct`, hat es keine Felder, hat ein Feld einen anderen Typ oder gehören zwei Felder zur selben Spalte, ist das `R28.no_csv_form` am Aufruf.

```dif
use std.csv

enum State {
	Open
	Paid
}

struct Bill {
	int number
	str customer
	f64 amount
	State state = Open
	?str note
}

const str FILE = "Number;Customer;Amount\n17;\"Miller; Sons\";12.5\n18;Ada;3\n"

void|csv.Err main() {
	[]Bill bills = try csv.decode(FILE, separator: ';')
	print(bills[0])
	bills[1].state = Paid
	print(csv.encode(bills))
	print(try csv.parse(FILE, separator: ';'))
	[]Bill|csv.Err wrong = csv.decode(FILE.replace("12.5", "12,5"), separator: ';')
	switch wrong {
	case ok more: print(more)
	case err e: print(e.text())
	}
}
```

```
Bill{number: 17, customer: "Miller; Sons", amount: 12.5, state: State.Open, note: none}
number,customer,amount,state,note
17,Miller; Sons,12.5,Open,
18,Ada,3,Paid,

[["Number", "Customer", "Amount"], ["17", "Miller; Sons", "12.5"], ["18", "Ada", "3"]]
line 2, column 3 "Amount": expected a number, found "12,5": a number has no comma, its decimal point is `.`
```

```dif error R28
use std.csv

struct Song {
	str title
	[]str singers
}

str saved([]Song songs) {
	return csv.encode(songs)
}
```

```
main.dif:9:9: error[R28]: `Song` cannot be a row: its field `singers` is `[]str`, and a cell holds one value
  hint: use str, rune, bool, a whole number, f64, an enum without values, or `?T` of one of them
```

### 4.6i `secret`

`std.secret` (R16) hat einen Typ für Passwörter, Schlüssel und Token, den kein Weg der Ausgabe zeigt.

| Name | Bedeutung |
|---|---|
| `struct Text { str plain }` | ein Geheimnis; `plain` ist der Klartext |
| `?secret.Text secret.env(str name)` | der Wert der Umgebungsvariablen wie bei `os.env`; `none`, wenn sie nicht gesetzt ist, ein leeres Geheimnis, wenn sie leer ist |

Aus jeder anderen Quelle entsteht ein Geheimnis mit `secret.Text{plain: text}`.

**Textform.** Sie ist immer `***`, auch bei leerem Text und ohne Länge: in `print`, `io.eprint`, `io.write`, `"{key}"`, in Listen, Maps, Structs, Enums, `?T` und `T|E`, im Fehler, mit dem `main` endet, im gescheiterten `try` eines Tests und in jeder Ausgabe von `dif test`. Das gilt für den Typ der Standardbibliothek, gleich unter welchem Alias; ein eigenes `struct Text` und ein eigenes Modul `secret` sind gewöhnlich.

**Vergleich.** `==` vergleicht die Texte wie bei jedem Struct, `<` gibt es nicht (`R8`). Was `assert` von einem Vergleich mit `plain` zeigt, steht in R18.

```dif
use std.secret

void main() {
	secret.Text key = secret.Text{plain: "s3cret"}
	print("key: {key}")
	print([key])
	print(key.plain.len())
}
```

```
key: ***
[***]
6
```

Scheitert ein `assert(key.plain == other)`, steht darunter:

```
panic: assertion failed: key.plain == other (main.dif:7:2)
    key.plain = ***
    other = ***
```

**Ohne Form in json, csv und cli.** Ein `***` in einer Anfrage oder Datei wäre ein stiller Fehler, der Klartext ein Versehen. Darum ist der Typ dort in beide Richtungen und in jeder Tiefe ein Fehler: `R28.no_json_form`, `R28.no_csv_form`, `R28.no_cli_form`. Hinweis bei json und csv `` use a str: `.plain` gives it, and `secret.Text{plain: …}` makes a secret of it ``, am Feld einer Kommandozeile `` take it out and read it with `secret.env("NAME")` ``.

```dif error R28
use std.json
use std.secret

struct Login {
	str user
	secret.Text token
}

void main() {
	Login login = Login{user: "ada", token: secret.Text{plain: "s3cret"}}
	print(json.encode(login))
}
```

**Was der Typ nicht leistet.** Er schützt vor dem Versehen, nicht vor dem Programm selbst:

- Eine Kopie von `plain` ist ein gewöhnlicher `str`. `str text = key.plain` und `print(text)` zeigen den Klartext, ebenso `assert(text == other)` und ein Abbruch, der einen solchen Text nennt.
- Der Speicher wird nicht gelöscht; der Klartext kann in einem Speicherabbild stehen.
- `==` dauert je nach Text verschieden lange.
- Die Argumente eines Programms sind für andere Benutzer des Rechners sichtbar, auch die von `process.run`. Ein Geheimnis gehört in die Umgebung, in eine Datei oder in `input: key.plain`.

### 4.6j `http`

`std.http` (R16) holt Daten aus dem Netz und sendet sie, mit HTTP/1.1. Es braucht auf dem Rechner kein Programm und keine Bibliothek, auch nicht für `https://`.

| Name | Bedeutung |
|---|---|
| `T\|http.Err http.get[T](str url, …)` | holt, was unter der Adresse steht |
| `T\|http.Err http.post[T, V](str url, V value, …)` | sendet den Wert und liefert die Antwort |
| `T\|http.Err http.send[T](str method, str url, str body = "", …)` | dasselbe mit jeder anderen Methode; der Inhalt ist ein Text |
| `struct Response { int status  map[str]str headers  str body }` | die ganze Antwort |
| `str http.Err.text()` | der Fehler als Satz |

**Die Stelle entscheidet.** `T` ist der Typ der Stelle: `str` ist der Text der Antwort, `http.Response` die ganze Antwort, jeder andere Typ wird wie von `json.decode` gelesen (§4.6f). Nennt keine Stelle einen Typ, ist das `R27.type_arg_missing`, Meldung `` no place says what `http.get` gives: a text, JSON or the whole answer ``, Hinweis mit der fertigen Zeile (``write `str x = try http.get(url)` for the text, or take a struct for JSON or a `http.Response` ``). Ein `str` als `value` von `post` geht als `text/plain; charset=utf-8`, jeder andere Wert wie von `json.encode` als `application/json`. Was kein JSON ist, ist `R28.no_json_form` am Aufruf.

**Optionen** (R25) aller drei Funktionen:

| Option | Vorgabe | Bedeutung |
|---|---|---|
| `map[str]str headers` | `{}` | eigene Kopfzeilen; `content-type` und `user-agent` ersetzen die des Moduls |
| `?secret.Text token` | `none` | wird `authorization: Bearer …` (§4.6i) |
| `int limit` | `30s` | die längste Zeit für alles zusammen |
| `int max_size` | `50_000_000` | die meisten Bytes der Antwort |

0 oder weniger bei `limit` und `max_size` bricht ab. Ein Literal von 1 bis 999 999 als `limit` ist `R29.limit_unit` wie in §4.6e, hier mit dem Ende `` so `limit` ends the request at once ``.

```dif
use std.http

struct Weather {
	f64 temperature
}

f64|http.Err temperature(str server) {
	Weather now = try http.get("{server}/weather", limit: 5s)
	return now.temperature
}

void main() {
	print(temperature("example.com"))
	str|http.Err page = http.get("ftp://example.com/")
	switch page {
	case ok text: print(text)
	case err e: print(e.text())
	}
}
```

```
err(Err.BadRequest("the address lacks http:// or https://"))
cannot send the request: the address lacks http:// or https://
```

**Fehler.** `host` ist immer der Rechner, mit dem Port, wenn die Adresse einen nennt.

| Variante von `http.Err` | Bedeutung |
|---|---|
| `BadRequest(str reason)` | nichts wurde gesendet: Adresse, Kopfzeile, Token oder Methode ist falsch |
| `UnknownHost(str host)` | der Name existiert nicht |
| `NoConnection(str host)` | dort antwortet niemand, oder der Name ließ sich nicht nachschlagen |
| `TimedOut(str host)` | keine ganze Antwort innerhalb von `limit` |
| `Insecure(str host, str reason)` | keine sichere Verbindung; nichts wurde gesendet |
| `Status(str host, http.Response response)` | ein Status ab 400 |
| `Redirected(str host, str target)` | eine Umleitung, der das Modul nicht folgt; `target` ist leer, wenn die Antwort kein Ziel nennt |
| `TooLarge(str host, int max_size)` | die Antwort hat mehr Bytes |
| `InvalidUtf8(str host)` | Kopfzeilen oder Inhalt sind kein UTF-8 |
| `BadJson(str host, json.Err error)` | der Inhalt ist nicht das JSON der Stelle |
| `Other(str host, str reason)` | die Verbindung brach ab, oder die Antwort ist kein richtiges HTTP |

`text()` nennt nie Kopfzeilen, Inhalt, Token, Passwort oder von einer Adresse mehr als den Rechner. Die Textform des Fehlers (`print(e)`) zeigt dagegen alle seine Werte, auch `response.body` und `target`.

**Frist.** `limit` läuft vom Aufruf bis zum letzten Byte, über Nachschlagen, Verbinden, Senden, Lesen und alle Umleitungen; auch eine Antwort, die Byte für Byte tropft, endet dann. Antwortet der Server schon, während der Inhalt noch gesendet wird, liest das Modul mit. Eine Ausnahme: Das Nachschlagen des Namens macht das System, und kein Programm kann es abbrechen. Antwortet der Namensserver nicht, dauert der Aufruf bis zum Aufgeben des Systems (meist 10 bis 30 Sekunden), auch bei kürzerem `limit`; danach ist das Ergebnis sofort `TimedOut`. Hat ein Name mehrere Adressen, beginnt der Versuch mit der nächsten, sobald einer scheitert, sonst nach 250 ms neben den laufenden; die erste Verbindung, die steht, gilt.

**Sichere Verbindung** (`https://`). TLS 1.2 und 1.3; das Zertifikat des Servers wird immer geprüft: der Aussteller, die Zeit und der Name oder die IP-Adresse aus der Adresse. Keine Option und keine Variable schaltet das ab, und nie weicht das Modul auf `http` aus. Vor dem Ende der Prüfung geht nichts von der Anfrage hinaus. Scheitert sie oder der Handshake, ist das `Insecure` mit allen Gründen: `its certificate has expired`, `… is not valid yet (or the clock of this computer is wrong)`, `… is for another name`, `… comes from an issuer that this computer does not know` (auch, wenn der Server ein Zertifikat dazwischen nicht mitschickt), `… is signed by itself`, `the server speaks neither TLS 1.2 nor TLS 1.3`, `what the server answers is not TLS`, `the server accepts nothing that this program offers: TLS 1.2 and 1.3 with modern encryption, and no certificate of its own` (so lehnt zum Beispiel ein Server ab, der nur alte Verfahren kennt; den Grund selbst nennt er nicht), `the server wants stronger encryption than this program offers`, `the server does not know this name`, `the server does not speak HTTP/1.1`, `the server reports an error of its own`, für andere Absagen `the server refuses the handshake (TLS alert 47)` mit ihrer Nummer, `this computer gives no random numbers`. Die bekannten Aussteller sind die des Betriebssystems, gelesen einmal je Programm bei der ersten sicheren Verbindung: die erste Datei mit einem Zertifikat aus `/etc/ssl/certs/ca-certificates.crt`, `/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem`, `/etc/pki/tls/certs/ca-bundle.crt`, `/etc/ssl/ca-bundle.pem`, `/etc/ssl/cert.pem`, sonst der Ordner `/etc/ssl/certs`. Ist die Variable `SSL_CERT_FILE` gesetzt, gilt nur die Datei, die sie nennt. Ein unlesbares Zertifikat in der Datei wird übersprungen. Gibt es gar keines, ist das `Insecure` mit den Orten, an denen gesucht wurde. **Widerrufene Zertifikate erkennt das Modul nicht:** Es fragt weder Sperrlisten noch den Aussteller (OCSP), ein widerrufenes Zertifikat gilt also, bis es abläuft. Der Name des Servers steht wie bei jedem Programm offen auf der Leitung, Pfad, Kopfzeilen und Inhalt nicht.

**Umleitungen** (301, 302, 303, 307, 308). Gefolgt wird nur bei `GET` ohne eigene Kopfzeilen, ohne Token, ohne Inhalt und ohne Passwort in der Adresse, höchstens zehnmal und nie von `https` nach `http`. So erreicht kein Geheimnis einen anderen Rechner. Jede andere Umleitung ist `Redirected`.

**Adresse.** `http[s]://[user[:password]@]host[:port][/path][?query][#part]`. Benutzer und Passwort werden zu `authorization: Basic …`, ihre `%XX` sind vorher gelesen; `#part` wird nicht gesendet. Eine IPv6-Adresse steht in `[ ]`. Ein `\` ist ein Fehler: Browser lesen es als `/`, andere Programme nicht, und beide fragten dann verschiedene Rechner. Zeichen außerhalb von ASCII in Pfad und Frageteil gehen als `%XX` ihrer UTF-8-Bytes hinaus, denn etwas anderes können sie nicht bedeuten; im Namen des Rechners sind sie ein Fehler. Ein Leerzeichen ist ein Fehler mit dem Hinweis auf `%20`: meist fehlt dann auch das Escape für `&` oder `#`, oder es ist der Rest einer Zeile. Steuerzeichen sind immer ein Fehler, in Adresse, Kopfzeile, Token und Methode. Token, Passwort in der Adresse und eine eigene Kopfzeile `authorization` schließen einander aus. `connection`, `content-length`, `expect`, `host`, `te`, `trailer`, `transfer-encoding` und `upgrade` schreibt nur das Modul.

**Antwort.** Die Namen der Kopfzeilen stehen in Kleinbuchstaben; Werte eines doppelten Namens stehen mit `, ` hintereinander, die von `set-cookie` mit `\n`. Das Ende des Inhalts sagt `content-length`, `transfer-encoding: chunked` oder, ohne beide, das Ende der Verbindung; nur im letzten Fall und nur bei `http://` kann das Modul einen Abbruch nicht erkennen. Mit `https://` sagt der Server ausdrücklich, dass nichts mehr kommt; fehlt das, ist es `Other`. Bei `HEAD`, 204 und 304 gibt es keinen Inhalt, Antworten mit 1xx werden überlesen. `Other` sind: beide Längenangaben zugleich, verschiedene oder falsche Längen, ein falscher Teil, ein zu frühes Ende, ein gepackter Inhalt (das Modul verlangt keinen), eine falsche Kopfzeile, mehr als 1000 Kopfzeilen oder 200 000 Bytes davon. Ein kürzerer Text wird nie als ganzer geliefert.

Jede Anfrage öffnet eine eigene Verbindung und schließt sie. Proxys aus der Umgebung gelten nicht.

### 4.7 Listen mit Funktionsargument (Teil 2d)

Für eine Liste `[]T`. Der Funktionstyp des Arguments steht in der Signatur (R26); an der Stelle steht ein Literal: `xs.filter(int x: x > 1)`. Außer `sort_by` ändert keine dieser Methoden `self`; die Wirkung eines Aufrufs kommt vom Literal (R13, R26). Ein Literal liest Kopien der Namen ringsum und ändert nie etwas dort (R26, R6 Teil 2d); wer ringsum etwas ändern will, schreibt eine `for`-Schleife. `filter` und `map` liefern eine neue Liste. `map` nimmt wie die anderen jeden Wert eines Funktionstyps (`fs[0]`, `o ?? f`); was keine Funktion ist, ist `R8` am Argument, etwa `` `map` needs a function that takes int, found none ``.

| Signatur | Verhalten | Wirkung |
|---|---|---|
| `[]T [].filter(bool(T) f)` | eine neue Liste aus den Elementen, für die `f` `true` liefert, in der alten Reihenfolge; `f` läuft einmal je Element, von vorn nach hinten | |
| `[]R []T.map(R(T) f)` | eine neue Liste gleicher Länge aus den Ergebnissen von `f`; `f` läuft einmal je Element, von vorn nach hinten | |
| `void []T.sort_by(bool(T, T) less)` | sortiert nach `less(a, b)` („`a` steht echt vor `b`“); stabil: Elemente, bei denen weder `less(a, b)` noch `less(b, a)` gilt, behalten ihre Reihenfolge; Verfahren und Reihenfolge der Aufrufe sind festgelegt (unten) | ändert |
| `bool [].any(bool(T) f)` | `true`, wenn `f` für ein Element `true` liefert; hört beim ersten Treffer auf; leere Liste: `false` | |
| `bool [].all(bool(T) f)` | `true`, wenn `f` für jedes Element `true` liefert; hört beim ersten `false` auf; leere Liste: `true` | |

- **`map` ohne eigene Generics.** `R` ist der Rückgabetyp des Literals; er ist jeder Typ außer `void`, auch `?U` und `U|E` (Ergebnis: `[](int|E)`, R12). Das Ergebnis hat den Typ `[]R`; eine Liste an der Stelle legt `R` fest (`[]f64 a = xs.map(int x: 1)`, R26). Verlangt die Stelle keine Liste, ist es `R8` am Namen `map`, Meldung `` expected int, found []str ``. Ist `R` `void`, ist es `R8` am Literal, Meldung `` `map` needs a literal that returns a value, found void(int) ``, Hinweis `use a for loop to do something for each element`. Der Ergebnistyp aus dem Literal ist eine Eigenschaft dieser eingebauten Methode (wie bei `repeat`, §4.1); für eigene Funktionen gibt es ihn erst mit Generics (R27, M3).
- **Elemente.** Die Elemente gehen als Kopien in `f` (R5). Ein Literal, das die Liste liest, über die der Aufruf läuft, liest ihre Kopie von vor dem Aufruf (R26).
- **`sort_by`.** Sinnvoll ist eine strenge Ordnung (`<`, nie `<=`). Das Verfahren ist festgelegt, damit auch ein Literal mit Wirkung (R13) ein reproduzierbares Programm ergibt: Mergesort von oben nach unten. Eine Liste mit höchstens einem Element ruft `less` nie auf. Sonst wird sie bei `mid = len / 2` (abgerundet) geteilt, erst die linke Hälfte `[0, mid)`, dann die rechte `[mid, len)` sortiert und zusammengeführt: solange beide Hälften Elemente haben, ruft das Mischen `less(r, l)` mit den vordersten Elementen `r` der rechten und `l` der linken Hälfte auf und nimmt `r`, wenn es `true` liefert, sonst `l`; ist eine Hälfte leer, folgt der Rest der anderen. Das ergibt Stabilität, und auch eine inkonsistente `less` (etwa bei `NaN`) liefert bei jedem Lauf dieselbe Umordnung derselben Elemente; nichts bricht ab. `sort_by` ändert `self` und braucht einen Ort vor dem Punkt (R7); das Literal sieht die Liste, wie sie vor dem Sortieren war (R26). `T` muss nicht `ordered` sein: die Ordnung kommt vom Literal.
- **Randfälle.** Eine leere Liste ruft `f` nie auf: `filter` und `map` liefern `[]`, `any` `false`, `all` `true`, `sort_by` ändert nichts. Ein Abbruch (R14) im Literal beendet das Programm wie überall. `try` im Literal gehört zum Literal (R26): `map` mit `int|E` liefert eine Liste von Ergebnissen, die man mit `for T x in try rs` entpackt (R11).

```dif
struct Person {
	str name
	int age
}

void main() {
	[]Person people = [
		Person{name: "Ada", age: 36},
		Person{name: "Bo", age: 17},
		Person{name: "Cy", age: 52},
		Person{name: "Di", age: 36},
	]
	int limit = 18
	[]Person adults = people.filter(Person p: p.age >= limit)
	print(adults.map(Person p: p.name).join(", "))
	people.sort_by(Person a, Person b: a.age < b.age)
	print(people.map(Person p: p.name).join(" "))
	print(people.any(Person p: p.age < 18))
	print(people.all(Person p: p.age >= 18))
}
```

Ausgabe: `Ada, Cy, Di`, `Bo Ada Di Cy`, `true`, `false`.

```dif error R8
void main() {
	[]int xs = [1, 2, 3]
	print(xs.map(void(int x) { print(x) }))
}
```

```
main.dif:3:15: error[R8]: `map` needs a literal that returns a value, found void(int)
  hint: use a for loop to do something for each element
```

```dif error R8
void main() {
	[]str names = ["a", "b"]
	[]int xs = names.map(str(str n) { return n })
}
```

```
main.dif:3:19: error[R8]: expected []int, found []str
```
