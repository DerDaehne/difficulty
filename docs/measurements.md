# Messungen

Messwerte gegen die Zielwerte aus [PLAN.md §10](../PLAN.md). Jede Messung nennt Stand,
Rechner und Befehl, damit sie wiederholbar ist.

## Stand „Hallo, nativ“ (erster Sprachumfang)

Rechner: x86_64, AMD Ryzen 7 7800X3D, Linux, gcc 16.2.0, `dif` als Release-Build
(`cargo build --release`). Zeiten: Wanduhr, Bestwert aus drei Läufen.

| Größe | Ziel | Gemessen | Erfüllt |
|---|---|---|---|
| Hello-World-Binary (x86_64, dynamisch gegen libc, gestrippt) | ≤ 16 KB | 14 352 B (14,0 KB) | ja |
| `dif check`, 10 000 Zeilen | < 100 ms | 10 ms (11 003 Zeilen, 1 000 Funktionen) | ja |
| `dif run hello.dif` (gcc) | < 300 ms | 46 ms | ja |
| Compiler-Binary `dif` | ≤ 5 MB | 680 912 B (0,65 MB) | ja |
| fib(38) gegen C `-O2` (ohne Prüfung) | ≤ 1,5× | gcc 16.2: 21 ms gegen 41 ms = 0,5× (Abschnitt „Funktionen mit `static`“); clang 21: 120–132 ms gegen 78 ms = 1,5–1,7× | gcc ja, clang nein |
| `kino`-Binary (`examples/kino.dif`, x86_64, dynamisch gegen libc, gestrippt) | ≤ 64 KB | 59 784 B (58,4 KB) | ja |
| `llms.txt` | ≤ 24 KB | 21214 B | ja |
| Agenten-pass@1 (Abschnitt „Agenten-Messung 1“) | ≥ Python | Haiku 4/5 gegen 4/5, Sonnet 4/5 gegen 5/5 | Haiku ja, Sonnet nein |
| 1 000 000 × `push` auf `[]int` | < 50 ms | 7,2 ms (Abschnitt „M2-Zielwerte“) | ja |
| Alltags-Benchmark: Wortzählung über 10 MB | ≤ 2× C, ≤ ½ Python | 2,3–2,7× C, 0,26× Python (60–69 ms gegen 25–29 ms) | ½ Python ja, 2× C knapp nein |

Befehle:

```sh
dif build examples/hello.dif -o hello && stat -c %s hello
dif build examples/kino.dif -o kino && strip -s kino && stat -c %s kino
dif build fib.dif -o fib_dif                  # fib(38), rekursiv wie examples/fib.dif
gcc -std=c11 -O2 -s -o fib_c fib.c            # dieselbe Funktion in C, int64_t
time ./fib_dif; time ./fib_c
time dif run examples/hello.dif
time dif check big.dif                        # 1 000 generierte Funktionen à 11 Zeilen
```

fib(38) statt fib(30), weil fib(30) unter 10 ms bleibt und sich so nicht vergleichen lässt.

### fib: Ursache und Abhilfe

Vorher: 131 ms gegen 40 ms (3,3×). Das erzeugte C prüft jedes `+` und `-` (R14) und
legt wegen R29 die Ergebnisse beider Aufrufe in Temporäre. Gemessen wird fib(38) mit `n`
als Laufzeit-Eingabe (`argv`, nicht als Konstante, die der Compiler vorab rechnen
könnte), `-O2`, Wanduhr, kleinster und größter Wert aus 7 Läufen, ms:

| Fassung | gcc 16.2 | clang 21 |
|---|---|---|
| C ohne Prüfung | 37–72 | 84–93 |
| C mit `__builtin_*_overflow` an `+`, `n - 1`, `n - 2`, Panic `cold`/`noinline` | 124–141 | 127–150 |
| C mit Prüfung nur am `+` (`n - c` ungeprüft) | 2–2 | 124–142 |
| erzeugtes C vorher (alles geprüft) | 127–139 | 139–148 |
| erzeugtes C jetzt | 2–2 | 140–154 |

Ursache unter gcc: nicht die Temporären und nicht der Panic-Pfad (handgeschriebenes C
mit kaltem Panic ist so langsam wie das erzeugte), sondern die Prüfungen an `n - 1` und
`n - 2` zwischen den rekursiven Aufrufen; sie lassen gcc die Rekursion nicht umformen.
Hinter `if n < 2 { return … }` ist `n ≥ 2`, die Subtraktionen können nicht überlaufen.

Abhilfe im Backend (`emit_c.rs`):

- `dif_panic` ist `noinline, cold`.
- Kleine Wertebereichsregel: nach `if p < K { …; return … }` (ohne `else`) gilt im Rest
  des Blocks `p ≥ K`, für `int`-Parameter ohne `mut`, die die Funktion nie ändert (keine
  Zuweisung, kein `mut`-Argument; die Suche kennt jede Ausdrucksart ausdrücklich, eine
  neue erzwingt einen Compilerfehler). `p - c` mit Literal `c ≥ 0` und darstellbarem
  `K - c` wird ohne Prüfung erzeugt. Alles andere bleibt geprüft; Panics, Positionen und
  Auswertungsreihenfolge sind unverändert (`range_facts_*` in `tests/backend.rs`).

Ergebnis: Das Ziel ≤ 1,5× ist mit gcc erreicht (2 ms gegen 37 ms), aber mustergebunden:
gcc formt die Rekursion nur ohne die `n - c`-Prüfungen um und rechnet dann kaum noch
Aufrufe; der Wert sagt nichts über allgemeine Rechenleistung. Mit clang ist es nicht
erreicht: 1,6–1,8× gegen C ohne Prüfung, und die Änderung bringt dort nichts, weil der
Verlust an den Prüfungen am `+` und den Aufrufen selbst liegt (auch C mit nur einer
Prüfung am `+` braucht 124–142 ms). Fairer Vergleich mit gleicher Semantik: C mit
`__builtin_*_overflow` überall liegt bei clang mit 127–150 ms auf dem Niveau des
erzeugten C. Weiter wäre nur eine allgemeine Wertebereichsanalyse möglich (außerhalb
dieses Tickets).

### Überlauf nennt die Werte

Der Abbruch bei Überlauf nennt beide Operanden (`integer overflow in +: 9223372036854775807 + 1`).
Sobald ein Operand in den kalten Pfad geht, formt gcc die Rekursion von fib nicht mehr um; der
Vorsprung aus dem vorigen Abschnitt entfällt, und fib liegt mit gcc wie mit clang über dem Ziel.
Andere Programme werden nicht messbar langsamer. gcc 16.2, `-O2`, Wanduhr eines ganzen Prozesses,
Bestwert aus sieben abwechselnden Läufen, Rechner nicht ruhig, ms:

| Programm | ohne Werte | mit Werten |
|---|---|---|
| fib(38) (C ohne Prüfung: 46) | 4 | 77 |
| Primzahlsieb bis 20 000 000 | 72 | 58 |
| Matrixprodukt 300 × 300 | 28 | 23 |
| `bench/push.dif` | 7,8 | 7,6 |
| `bench/wc.dif` über 10 MB | 63 | 63 |

## Stand „Sammlungen“ (Teil 2c, Runtime `rt/dif_rt.h` eingebunden)

Rechner: x86_64, AMD Ryzen 7 7800X3D, Linux, gcc 16.2.0, `dif` als Release-Build
(`cargo build --release`), erzeugtes C mit `-O2 -s`. Zeiten: Wanduhr eines ganzen
Prozesses (mit Start), Bestwert aus sieben Läufen.

| Größe | Ziel | Gemessen | Erfüllt |
|---|---|---|---|
| Hello-World-Binary (gestrippt) mit eingebundener Runtime | ≤ 16 KB | 14 448 B (14,1 KB; vorher 14 352 B) | ja |
| 1 000 000 × `push` in dif (`xs.push(i)` in einer Schleife) | < 50 ms | 5,2 ms (5,2–6,9 ms über sieben Läufe) | ja |
| dasselbe Programm als Binary | – | 14 504 B | – |
| Binary mit Text-, Listen- und Map-Methoden (`tests/ok/24_text.dif`, `23_maps.dif`) | – | 63 816 B, 59 712 B | – |
| `dif run examples/hello.dif` (gcc) | < 300 ms | 74 ms (vorher 46 ms: das C-File trägt jetzt die Runtime) | ja |

Ein Zeilenziel für `rt/dif_rt.h` gibt es nicht mehr (Entscheidung vom 2026-11-30): maßgeblich sind die Binary-Ziele oben (PLAN §10).

Die Runtime besteht nur aus `static inline`-Funktionen und `static const`-Tabellen; was
ein Programm nicht aufruft, erzeugt der C-Compiler nicht (die Unicode-Tabellen und die
Deskriptoren fallen mit weg). Darum bläht sie das Hello-World-Binary nicht auf: das
Binary wächst nur um 96 B (gemessen gegen den Stand „Hallo, nativ“).

Befehle:

```sh
dif build examples/hello.dif -o hello && stat -c %s hello
dif build push.dif -o push                    # 1 000 000 × xs.push(i), dann print(xs.len())
for i in 1 2 3 4 5 6 7; do s=$(date +%s%N); ./push > /dev/null; e=$(date +%s%N); echo $(( (e-s)/1000 )) us; done
```

`tests/run2c.rs` prüft die Grenze der Push-Messung bei jedem Testlauf (hier 10× großzügiger:
ein Lauf unter 50 ms gilt).

## Kopien sparen: Last-Use-Move

Rechner und Werkzeug wie oben (gcc 16.2, `dif` als Release-Build, Aufruf `dif build`, Wanduhr des
Programms einschließlich Start und `repeat`, fünf Läufe, ms). Programm: 1000 Aufrufe auf einer
Liste mit 1 000 000 `int`; `bump` ändert ein Element der übergebenen Liste und gibt sie zurück,
`bump_mut(mut xs, k)` ändert sie am Ort.

```dif
[]int bump([]int xs, int k) {
    xs[k] = xs[k] + 1
    return xs
}

void main() {
    []int xs = repeat(0, 1000000)
    for int i in range(1000) {
        xs = bump(xs, i)       // oder: bump_mut(mut xs, i)
    }
}
```

| Aufruf | vorher (02f3584) | nachher | Ziel |
|---|---|---|---|
| `xs = bump(xs, i)` | 155–161 | 5,0–6,6 | < 20 |
| `bump_mut(mut xs, i)` | 5,2–6,4 | 5,1–6,4 | – |

Ursache vorher: der Argumentwert war eine Kopie (ein Zähler mehr), also kopierte das erste
Schreiben in `bump` 8 MB; 1000 Aufrufe sind 8 GB Speicherverkehr. Jetzt ist die letzte Benutzung
der Variablen ein Move (`DIF_MOVE`), die Liste ist ungeteilt, und das Schreiben geschieht am Ort:
`bump` ist so schnell wie `bump_mut`. Der Rest der 5 ms ist Prozessstart und `repeat`. Gibt der
Aufrufer die Liste weiter, die er danach noch liest, kopiert `bump` weiter (`dif check --hints`
nennt den Parameter). Der Test `tests/copies.rs` hält beides fest (Bewegung unter 40 ms,
Kopie mehr als dreimal so langsam).

## Nur gelesene Parameter ohne Zähler

Vorher zählte jeder Aufruf jeden Text, jede Liste und jede Map in einem Argument ohne `mut` hoch und
am Ende wieder herunter, auch in `self`. Jetzt leiht der Aufgerufene, was er nur liest (Spec R5,
„Nur gelesene Parameter“). AMD Ryzen 7 7800X3D unter Last, gcc, `dif` als Release-Build, Zeiten
innerhalb des Programms in ms, beide Fassungen abwechselnd, Median aus drei Läufen:

| Programm | vorher | nachher |
|---|---|---|
| zwei Aufrufe einer Methode `peek()` je Zeichen, 10 MB, Struct mit zwei Texten und einer Liste | 250 | 8,4 |
| 20 Mio. Aufrufe mit einem `str` | 8,8 | 4,5 |
| mit einer `[]int` | 25,7 | 10,9 |
| mit einer `map[str]int` | 34,7 | 8,7 |
| mit einem Struct aus Text, Liste und Map, als Parameter | 58,4 | 28,0 |
| derselbe Struct als `self` | 63,4 | 27,7 |
| 20 000 Rekursionen der Tiefe 1000, die einen `str` weitergeben | 94,5 | 54,2 |
| 2 Mio. Aufrufe mit einem frisch gebauten `str` | 63,2 | 63,1 |

Ein Struct kommt weiter als Ganzes über den Stapel, nicht als Zeiger. Wortzählung, `push`, `fib` und
die Größe der erzeugten Programme ändern sich nicht messbar; ein Programm mit `std.json` wird 4 KB
kleiner.

## Agenten-Messung 1 (Stand M2)

Erster Lauf des Messgerüsts aus `eval/` (Aufgaben, Protokoll und Kosten: [eval/README.md](../eval/README.md)).
Je Sprache, Modell und Aufgabe ein Lauf mit höchstens 5 Runden; der Kontext jedes Aufrufs ist nur
`llms.txt` (bei difficulty) und die Aufgabe, das Feedback nach einem Fehlversuch zeigt nie die erwartete
Ausgabe. Compiler auf dem Stand der Teile 1 bis 2d mit Standardbibliothek v0. Rohdaten:
`eval/results/2026-11-27-m2/`.

| Sprache | Modell | pass@1 | pass@5 | Runden im Mittel | Tokens (Eingabe+Cache / Ausgabe) |
|---|---|---|---|---|---|
| difficulty | Haiku | 4/5 | 5/5 | 1,2 | 64 623 / 56 115 |
| difficulty | Sonnet | 4/5 | 5/5 | 1,2 | 64 556 / 13 615 |
| Python | Haiku | 4/5 | 5/5 | 1,6 | 13 032 / 21 894 |
| Python | Sonnet | 5/5 | 5/5 | 1,0 | 6 096 / 5 883 |

Beobachtungen:

- Kein einziger difficulty-Lauf hat eine Meldung des Compilers bekommen: alle Programme übersetzten
  im ersten Versuch. Die Regelverstöße je Regel sind damit in diesem Lauf null.
- Der einzige Fehlversuch in difficulty ist bei beiden Modellen dieselbe Aufgabe (`vending`, Test
  `strikes`, erste Abweichung in Zeile 12) mit identischer Ausgabe; Haiku brauchte für dieselbe Aufgabe
  in Python vier Runden. Ursache ist der Aufgabentext: Er sagte nicht, ob `coin 010` und `coin +10`
  als 10 gelten; die Modelle nahmen 10 an, der Test erwartet `rejected`. Beide reparierten es in der
  zweiten Runde. Der Aufgabentext sagt es seit diesem Lauf ausdrücklich.
- Ziel aus PLAN §10 „pass@1 ≥ Python“: mit Haiku erreicht (4/5 gegen 4/5), mit Sonnet knapp nicht
  (4/5 gegen 5/5). Bei fünf Aufgaben ist ein Lauf der ganze Unterschied.
- Kosten: Ein difficulty-Aufruf trägt `llms.txt` mit (etwa 10 500 Eingabetokens gegen 1 200 bei Python).
  Haiku schreibt in difficulty deutlich mehr Ausgabe als Sonnet.
- Opus: nach ADR 011 erst bei stabilen Ergebnissen. Ein Lauf mit fünf Aufgaben ist das noch nicht;
  zuerst kommt ein zweiter Lauf mit Haiku und Sonnet auf dem geklärten Aufgabentext.

## M2-Zielwerte: `push` und Wortzählung

Rechner: x86_64, AMD Ryzen 7 7800X3D (16 Threads), Linux, gcc 16.2.0 (`-O2` für C, Backend von `dif`),
Python 3.14.8, `dif` als Release-Build. Zeit: Wanduhr des fertigen Programms
(`dif build`), Median aus 5 Läufen, Eingabedatei vorher gelesen (Page Cache warm).

```sh
nix develop -c nix shell nixpkgs#python3 -c bench/run.sh
```

Das Skript (`bench/`) erzeugt den Text (10 000 019 Byte, fester Seed, Zipf-artig über
5 010 Wörter, Groß-/Kleinschreibung, Satzzeichen, einige Umlaute), baut, prüft, dass die
drei Ausgaben byte-gleich sind, und misst. Ein Wort ist eine Folge ASCII-Buchstaben
(so lassen sich C und Python ohne Unicode-Tabellen gleich halten; `rune.is_letter` in
difficulty kennt Unicode); Umlaute trennen Wörter, in allen drei Programmen gleich. Es sind 1 304 206 Wörter.

| Messung | Ziel | Gemessen | Erfüllt |
|---|---|---|---|
| 1 000 000 × `push` (`bench/push.dif`, ganzes Programm samt Start) | < 50 ms | 7,2 ms | ja |
| Wortzählung dif | ≤ 2× C | 248,6 ms = 9,4× C | nein |
| Wortzählung C (C11, eigene Hash-Tabelle, `-O2`) | – | 26,4 ms | – |
| Wortzählung Python (`Counter`) | dif ≤ ½ Python | 256,5 ms; dif = 0,97× | nein |

### Wortzählung: Zeitanteile (dif)

Varianten des Programms, Wanduhr, ms (ungefähr, je 3 Läufe):

| Stufe | Zeit |
|---|---|
| nur `io.lines()` und `line.len()` | 30 |
| plus Schleife über `line.runes()` mit Vergleich | 45 |
| plus Wort zeichenweise mit `word += str(r)` aufbauen | 125 |
| plus `word.lower()` je Wort | 165 |
| vollständig (Map-Zugriffe mit `counts.add(w, 1)`, Sortieren) | 249 |

Die Zeit liegt vor allem im zeichenweisen Aufbau der Wörter (rund 80 ms), in den
Allokationen von `lower()` (rund 40 ms) und in Map-Zugriffen und Sortieren (rund
85 ms). `perf` war auf dem Rechner nicht erlaubt (`perf_event_paranoid`), die Anteile
stammen aus den Programmvarianten. Beide Ziele sind verfehlt; Folgetickets liegen vor.

### Nach dem Umbau der Strings in der Runtime

Das Anhängen am Ort (`s += t` bei nicht geteiltem Text) gab es schon; 1 000 000 × `s += "a"`
und × `s += str(r)` brauchen je 3 ms. Der Aufbau war langsam, weil jedes Wort bei Kapazität
2, 4, 8 ... neu allokierte. Geändert: kleine Texte bekommen beim ersten Wachsen gleich 32 Byte,
`s += str(r)` hängt die UTF-8-Bytes ohne Zwischentext an, `lower()`/`upper()` auf reinem ASCII
machen einen Durchgang mit einer Allokation (sonst wie bisher, Unicode-Tabellen).

| Stufe (Varianten wie oben, ms) | vorher | nachher |
|---|---|---|
| Wort zeichenweise aufbauen | 81 | 73 |
| plus `word.lower()` je Wort | 131 | 82 |
| vollständig `bench/wc.dif` | 273 | 121 |

| Messung | Ziel | Gemessen | Erfüllt |
|---|---|---|---|
| Wortzählung dif | ≤ 2× C | 121,2 ms = 4,5× C | nein |
| Wortzählung C | – | 27,0 ms | – |
| Wortzählung Python | dif ≤ ½ Python | 269,8 ms; dif = 0,45× | ja |

Es bleiben Map-Zugriffe und Sortieren (rund 40 ms) sowie Allokation je Wort.

### Wortzählung: Map-Zugriffe und Sortieren

Die Schätzung „rund 85 ms“ für Map und Sortieren war zu hoch: die Variante ohne
`counts.add` und Sortieren (Rest des Programms unverändert) braucht 208,5 ms, das volle
Programm 231,4 ms, der Map-Anteil liegt also bei rund 23 ms (Median aus 7 Läufen, gcc
der Nix-Umgebung, gleicher Text wie `bench/run.sh`). Kleinst-Programme, Wanduhr, Median aus 7 Läufen:

| Programm | vorher | nachher |
|---|---|---|
| 1,3 Mio. `m.add(k, 1)` auf 5 000 Schlüsseln (Schlüssel aufbauen eingeschlossen) | 27,1 ms | 9,9 ms |
| 20 × 5 000 Schlüssel `sort_by` mit je zwei Lookups (2,4 Mio. Lookups) | 75,3 ms | 57,7 ms |
| `bench/wc.dif`, Map+Sort-Anteil (voll gegen Variante ohne Map-Teil) | 22,9 ms | 23,3 ms (Streuung ±5 ms) |

Ursachen: `add` suchte den Schlüssel zweimal (`dif_map_get`, dann `dif_map_set` mit
erneutem Hash) und räumte den doppelten Schlüssel danach weg; jetzt liefert
`dif_map_slot` die Wertstelle mit einem Hash und einer Suche. Der Hash über Bytes lief
byteweise (FNV); jetzt liest er 8 Byte je Schritt (kurze Schlüssel: zwei überlappende
Lesezugriffe). Reihenfolge der Einträge (R28) bleibt die Einfügereihenfolge. Die
Wortzählung blieb damit (vor dem Umbau der Strings gemessen) bei rund 9× C. Mit beiden Umbauten zusammen: dif 105 ms, C 25 ms, Python 244 ms (4,3× C, 0,43× Python).

### Wortzählung: Einlesen, Schleife, Wortaufbau

Gleiche Varianten wie oben (Wanduhr, Median aus 7 Läufen, gleicher Text, gleiche Toolchain);
jede Stufe enthält die davor.

| Stufe | vorher (ms) | nachher (ms) |
|---|---|---|
| nur `io.lines()` und `line.len()` | 32 | 8 |
| plus Schleife über `line.runes()` | 55 | 27 |
| plus Wort zeichenweise aufbauen | 86 | 37 |
| plus `word.lower()` je Wort | 92 | 48 |
| vollständig `bench/wc.dif` | 108 | 60 |

Geändert (nur Runtime und Backend, kein Programm ändert sich):

- `io.lines()` las mit `getc` Zeichen für Zeichen; jetzt liest `getdelim` in einen
  wiederverwendeten Puffer, je Zeile entsteht ein Block genauer Größe. Die UTF-8-Prüfung
  überspringt ASCII in 8-Byte-Schritten. Fehlerverhalten (`InvalidUtf8`) unverändert.
- `for rune r in s.runes()` baut keine Liste mehr; das erzeugte C dekodiert im Schleifenkopf
  (ASCII-Schnellweg, sonst `dif_utf8_step`).
- `s = ""` auf einem nicht geteilten kleinen Text behält den Block (der nächste Wortaufbau
  braucht keine Allokation); `s == ""` und `s != ""` prüfen die Länge; Blöcke bis 32 Byte
  werden über eine kurze Liste wiederverwendet; ASCII-`str(r)` schreibt direkt in freien Platz.

Ergebnis `bench/run.sh`: dif 60 bis 68 ms gegen C 25 bis 29 ms, das sind 2,3 bis 2,7× C
(vorher 4,3×), Python 0,26× (Streuung des Rechners ±3 ms je Lauf). Das Ziel 2× C wird knapp
verfehlt. Der Rest verteilt sich ungefähr gleich auf Einlesen (8 ms, eine Allokation je Zeile),
die Zeichenschleife (19 ms, verzweigungsreich wie in C), Wortaufbau (10 ms), `lower()` mit
Allokation je Wort (11 ms) und Map-Zugriffe mit Sortieren (13 ms, davon 3 ms Sortieren).
C braucht dafür keine Allokation je Wort, sondern zeigt in den Eingabepuffer. Weiter käme man
nur mit Aufbau der Wörter als Teilstrings des Zeilentexts oder mit `lower` am Ort, also mit
Änderungen der Sprache oder der Speichersemantik.

## Agenten-Messung 2 (Stand M3 ohne std in difficulty)

Gleiches Protokoll wie Lauf 1, nur difficulty, Aufgabentext von `vending` geklärt, Compiler mit
Raw-Strings, Formatbreiten, benannten Parametern, gespeicherten Funktionswerten und Generics.
Rohdaten: `eval/results/2026-11-27-m3/`.

| Sprache | Modell | pass@1 | pass@5 | Runden im Mittel | Tokens (Eingabe+Cache / Ausgabe) |
|---|---|---|---|---|---|
| difficulty | Haiku | 5/5 | 5/5 | 1,0 | 58 809 / 53 797 |
| difficulty | Sonnet | 3/5 | 5/5 | 1,4 | 83 637 / 13 371 |

Die beiden Fehlversuche von Sonnet waren Compiler-Meldungen, beide in der zweiten Runde repariert:
`R4` (`min` als freie Funktion statt `a.min(b)`; der Hinweis schlug `main` vor) und `S1`
(`=` an einer Stelle, an der ein Ausdruck stehen muss). Haiku löste alle fünf Aufgaben im ersten
Versuch. Bei fünf Aufgaben und einem Lauf je Modell sind das Schwankungen, keine Tendenz; Python
wurde in diesem Lauf nicht wiederholt (Lauf 1: Haiku 4/5, Sonnet 5/5).

## Umlaufendes Rechnen: Operatoren gegen Methoden

Gemessen wird dieselbe Schleife, ein Hash über 10^8 Schritte, vor (`h = h *% 31 +% i`,
Stand vor dem Umstellen) und nach dem Umstellen (`h = h.wrap_mul(31).wrap_add(i)`). Rechner
und Compiler wie oben (gcc 16.2.0, `dif build`, also `-O2`), Wanduhr in ms, sieben Läufe,
sortiert:

| Fassung | Läufe (ms) | Median |
|---|---|---|
| Operatoren `*%` `+%` | 66 66 66 66 66 67 68 | 66 |
| Methoden `wrap_mul` `wrap_add` | 65 66 66 66 66 67 67 | 66 |

Beide Programme geben `-8935165015759581049` aus. Der Unterschied liegt unter 1 %, innerhalb
von ±5 %. Der Grund: das erzeugte C ist dasselbe (`dif_wadd(dif_wmul(d_h, INT64_C(31)), d_i)`),
`diff` der beiden C-Dateien zeigt nur den Dateinamen und die `#line`-Zeilen. Dafür darf eine
Ganzzahl-Methode `wrap_*` im Backend nicht als Aufruf mit Wirkung gelten (sonst legte die
Reihenfolgeregel R29 die Operanden in Temporäre; ein erster Entwurf tat das, der Test
`wrap_methods_need_no_temporaries` hält es fest).

```sh
dif build old.dif -o old_bin && dif build new.dif -o new_bin   # alter und neuer Compiler
CC=./cc.sh KEEP=new.c dif build new.dif -o new_bin             # cc.sh: C-Datei merken, dann gcc
diff old.c new.c
for i in 1 2 3 4 5 6 7; do s=$(date +%s%N); ./new_bin > /dev/null; e=$(date +%s%N); echo $(( (e - s) / 1000000 )); done
```

## Formatangaben werden Methoden

Binary-Größe vor (Formatangaben `{x:.1f}`, `{n:02}` …) und nach dem Umstellen auf `fixed`,
`pad`, `pad_left`, `pad_right` (ADR 017 Punkt 5). Rechner und Compiler wie oben (gcc 16.2.0,
`dif build`, x86_64, dynamisch gegen libc, gestrippt):

| Programm | vorher | nachher | Ziel |
|---|---|---|---|
| `examples/hello.dif` | 14 512 B | 14 512 B | ≤ 16 KB |
| `examples/kino.dif` | 63 968 B | 63 968 B | ≤ 64 KB |

Die Ausgabe von `kino` ist bei gleicher Eingabe byte-gleich. Die neuen Laufzeitfunktionen
(`dif_fill`, `dif_str_pad`, `dif_f64_fixed`) landen nur im Binary, wenn das Programm sie aufruft.

```sh
dif build examples/hello.dif -o hello && strip -s hello && stat -c %s hello
dif build examples/kino.dif -o kino && strip -s kino && stat -c %s kino
```

## `[N]T` entfällt: Listen statt Arrays fester Länge

Vor dem Umstellen lag `[N]T` inline im erzeugten C, danach ist jede Folge eine Liste `[]T`
(ADR 017 Punkt 9). Rechner und Compiler wie oben (gcc 16.2.0, `dif build`), Wanduhr in ms,
Median aus sieben Läufen (bei (a) 21); Binary gestrippt. Der alte Compiler ist der Stand direkt davor.

(a) 10^7 Lese- und Schreibzugriffe auf acht Elemente; die alte Fassung ist dasselbe Programm
mit `[8]int a` vom alten Compiler:

```dif
void main() {
	[]int a = [0, 0, 0, 0, 0, 0, 0, 0]
	int s = 0
	for int i in range(10000000) {
		a[i % 8] = (a[(i + 3) % 8] + i) % 1000003
		s = (s + a[i % 8]) % 1000003
	}
	print(s)
}
```

21 Läufe je Fassung, abwechselnd (alt, neu, alt, …), Median:

| Fassung | Median (ms) | Spanne (ms) | Bytes |
|---|---|---|---|
| `[8]int`, alter Compiler | 27,9 | 27,3–28,7 | 14 528 |
| `[]int`, neuer Compiler | 28,4 | 27,9–29,8 | 14 576 |

Beide geben `999278` aus. Die Liste ist etwa 2 % langsamer, weit unter der Schwelle von 1,5-mal.
Eine erste Reihe mit je sieben Läufen nacheinander zeigte 35 gegen 29 ms; das war Last auf
dem Rechner, nicht das Programm. Eine unabhängige Nachmessung im Review (eine Variante, die
`a[0]` ausgibt, zwei Reihen à sieben Läufe) ergab etwa 1,23-mal; auch das bleibt unter der Schwelle.

(b) Programme, je alter gegen neuen Compiler:

| Programm | Median vorher | Median nachher | Bytes vorher | Bytes nachher |
|---|---|---|---|---|
| `bench/wc.dif` (10 000 019 Byte Text von `bench/gen.py`) | 56 | 57 | 55 688 | 55 688 |
| `bench/push.dif` | 6 | 6 | 14 568 | 14 568 |
| `examples/kino.dif` (Eingabe `1`, `2`, `q`) | 3 | 3 | 63 968 | 63 968 |

Die Ausgaben sind je gleich (`md5sum`). Kein Programm ist mehr als 5 % langsamer (wc +1,8 %,
innerhalb der Streuung); eine Inline-Ablage von Listen fester Länge ist darum nicht nötig.

## `assert` nennt die Werte

Ein `assert`, das hält, legt die Operanden nur in Variablen; Text entsteht erst beim Scheitern, in
einer eigenen kalten C-Funktion je `assert`. Alter gegen neuen Compiler, abwechselnd, Minimum aus
7 Läufen (die letzten zwei Zeilen: 21 Läufe) in ms, gcc 16.2 und clang 21, `-O2`:

| Schleife mit einem `assert` | gcc vorher | gcc nachher | clang vorher | clang nachher |
|---|---|---|---|---|
| `assert(i >= 0)`, 10^9 Durchläufe | 630 | 628 | 639 | 635 |
| `assert(xs.len() == 1000)`, 3 · 10^8 | 171 | 168 | 219 | 212 |
| fib(42) mit `assert(n >= 0)` | 1 175 | 1 004 | 926 | 912 |
| `assert(s != "none" && s.len() > 0)`, 10^8 | 127 | 142 | 159 | 161 |
| Text bauen, dann `assert(s.len() > 9)`, 2 · 10^7 | 2 013 | 2 204 | 2 471 | 2 368 |

Mit gcc kostet die vierte Schleife rund 12 %, das sind 0,15 ns je `assert`: gcc muss den Text für
den kalten Pfad bereithalten. Die 10 % der letzten Zeile traten mit einem zweiten gcc derselben
Version ohne die Härtungs-Schalter der Entwicklungsumgebung nicht auf (1 994 gegen 1 980).

Größe mit gcc: ein Programm mit einem `assert` wächst um rund 2,9 KB Code und Daten, eines mit
zehn um 6,6 KB; hello, fib und die übrigen Beispiele (ohne `assert`) bleiben gleich groß.

## `range` als gewöhnlicher Ausdruck

`range(…)` ist eine Funktion mit dem Ergebnis `[]int`; eine Schleife direkt darüber zählt
weiter, statt die Liste zu bauen (ADR 017 Punkt 8). Alter Compiler = Stand direkt davor, gcc
16.2.0, `dif build`, 21 Läufe je Fassung abwechselnd, Median in ms, Binary gestrippt:

| Programm | Median vorher | Median nachher | Bytes vorher | Bytes nachher |
|---|---|---|---|---|
| `examples/fib.dif` | 3,2 | 3,0 | 14 568 | 14 568 |
| `bench/push.dif` | 6,5 | 6,2 | 14 568 | 14 568 |

Die Ausgaben sind gleich. Das erzeugte C unterscheidet sich nur um die (ungenutzte)
Runtime-Funktion `dif_range` und einen Typdeskriptor für `[]int`; der Programmteil ist gleich,
die Unterschiede der Laufzeit (fib −6 %, push −5 %) sind Streuung, keines der Programme
ist langsamer. Dass eine Schleife über `range(…)` keine Liste baut, prüft `tests/run2c.rs`
(`range_loop_builds_no_list`: kein Aufruf von
`dif_range` im C, 10^9 Schritte unter einer Grenze von 64 MB Adressraum).

## Eigene Module: 10 Dateien zu je 1 000 Zeilen

Startdatei und neun Module (vier neben ihr, fünf in einem Unterordner), zusammen 10 922 Zeilen,
1 000 Funktionen, erzeugt und nicht eingecheckt; dagegen dasselbe Programm in einer Datei.
AMD Ryzen 7 7800X3D, gcc 16.2.0, `dif` als Release-Build, fünf Läufe, Median in ms:

| Befehl | zehn Dateien | eine Datei |
|---|---|---|
| `dif check` | 29 | 28 |
| `dif build` | 1 837 | 1 762 |
| `dif run` | 1 795 | 1 753 |

`check` bleibt unter dem Ziel von 100 ms. Die Aufteilung kostet beim Bauen rund 4 %. `run` liegt
bei beiden Fassungen über 500 ms: die Zeit geht in den C-Compiler. Die Ausgaben sind gleich.

## `dif fmt` auf 10 000 Zeilen

Eine erzeugte, nicht eingecheckte Datei mit 500 Funktionen (Kommentare hinter Code, `switch`,
Schleifen), einmal schon angeordnet und einmal mit vier Leerzeichen je Ebene und ohne Leerzeichen
um Operatoren. AMD Ryzen 7 7800X3D unter Last, `dif` als Release-Build, elf Läufe in ms:

| Befehl | Median | Maximum |
|---|---|---|
| `dif fmt -`, schon angeordnet (182 784 Byte) | 22,4 | 23,5 |
| `dif fmt -`, anzuordnen (208 284 Byte) | 22,9 | 23,7 |
| `dif fmt datei.dif`, anzuordnen und zu schreiben | 23,3 | – |
| `dif check` derselben Datei zum Vergleich | 29,5 | – |

Das Ziel von 100 ms ist erreicht. Beide Fassungen ergeben dieselben Bytes.

Für `some(x)` und die Feldreihenfolge braucht `dif fmt` die Typen und prüft das Programm, aber nur
wenn die Datei ein `some(` außerhalb eines Musters oder ein Struct-Literal enthält. 500 erzeugte
Funktionen mit rund 10 500 Zeilen, dieselbe Maschine unter Last, 15 Läufe mit `--check` in ms:

| Datei | Minimum | Median |
|---|---|---|
| ohne `some(` und Struct-Literal | 24 | 29 |
| beides je Funktion, schon in der Form | 50 | 69 |
| beides je Funktion, umzuschreiben (1 500 Stellen) | 98 | 113 |
| `dif check` der mittleren Datei zum Vergleich | 25 | 34 |

Umgeschriebenes wird noch einmal geprüft, bevor es angeordnet wird; das kostet die Zeit in der
dritten Zeile.

## Funktionen mit `static`, Schreiben in Listen ohne Aufruf

`dif build` legt das ganze Programm in eine C-Datei. Seine Funktionen sind dort jetzt `static`, also
darf gcc sie umformen und weglassen, was niemand ruft. `xs[i] = v` und `xs.pop()` rufen die Runtime
nur noch, wenn die Liste geteilt ist. Ryzen 7 7800X3D, gcc 16.2.0, `-O2`, Wanduhr eines ganzen
Prozesses, neun abwechselnde Läufe, andere Arbeit auf dem Rechner (Last etwa 2), Bestwert (Median)
in ms:

| Programm | vorher | nachher | C |
|---|---|---|---|
| `bench/fib.dif`, fib(38) | 135,8 (137,0) | 20,9 (21,7) | 41,0 (41,3) |
| `bench/sieve.dif`, bis 20 000 000 | 107,1 (109,5) | 57,5 (58,2) | 44,6 (45,8) |
| `bench/wc.dif` über 10 MB | 58,0 (59,3) | 52,0 (53,3) | 23,1 (24,3) |
| `bench/orbit.dif` | 236,6 (236,8) | 236,7 (237,1) | 236,4 (237,0) |
| `bench/push.dif` | 5,3 (5,7) | 5,3 (5,7) | – |

| `dif build`, sieben Läufe | ms vorher | ms nachher | Bytes vorher | Bytes nachher |
|---|---|---|---|---|
| `examples/kino.dif` | 814 | 804 | 63 640 | 59 544 |
| `site/tutorial/9/robot.dif` | 2 459 | 1 976 | 194 904 | 153 944 |

- Der Gewinn bei fib hängt am Muster: gcc rollt die Rekursion aus. Er sagt wenig über andere Programme.
- Mit clang 21 bleibt fib bei denselben Befehlen; 120 ms vorher und 132 ms nachher liegen an der Lage
  der Funktion im Programm (mit `-falign-functions=64` beide 121 ms). Das Sieb braucht 71,5 statt 125,9 ms.
- `main` bleibt sichtbar. Als `static` zöge gcc es in das `main` von C und behandelte alles, was nur
  von dort gerufen wird, wie Code, der einmal läuft: fib brauchte damit wieder 132 ms.
- Dieselbe Prüfung vor dem Aufruf bringt bei Maps nichts (78,9 gegen 78,3 ms), bei `swap` 3 % und
  bei `pop` 23 % (209 gegen 161 ms); geändert ist nur `pop`.
- `-O3` lohnt nicht: kaum Gewinn, rund 20 % längeres Übersetzen, größere Programme.
- **Ältere Zahlen für fib und das Primzahlsieb sind mit diesen nicht vergleichbar.** Der Compiler von
  damals erzeugt für fib dieselbe Maschinensprache und braucht heute ebenso 135 ms statt 77 ms.

Wo die Wortzählung ihre Zeit lässt, gemessen an Programmen, die Schritt für Schritt wachsen (Bestwert
aus neun Läufen, ms; C kennt zwei der Schritte nicht):

| bis zu diesem Schritt | dif | C |
|---|---|---|
| Text einlesen (dif: in Zeilen) | 8,9 | 5,3 |
| Zeichen prüfen, Wörter erkennen (C: auch klein schreiben und hashen) | 21,5 | 16,7 |
| Wort als Text aufbauen | 28,0 | – |
| `lower()` | 39,0 | – |
| in der Map zählen | 44,9 | – |
| sortieren und ausgeben | 51,9 | 22,4 |

C schreibt im Lesepuffer klein und merkt sich Zeiger; dif baut je Wort einen Text (6,5 ms) und mit
`lower()` einen zweiten (11 ms). Das ist gut die Hälfte des Abstands.

## CSV: 100 MB lesen

2027-01-02, Commit c0dd087, AMD Ryzen 7 7800X3D, gcc 16.2, Go 1.27.5, Python 3; leichte Last daneben.
Ziel vorher: schneller als Python `csv`, höchstens doppelt so lange wie Go `encoding/csv`. 1 963 924 Zeilen
mit fünf Spalten, jede zehnte mit Anführungszeichen; Zeit vom Start bis zum Ende des Programms, kleinster
und größter Wert aus drei Läufen, in Sekunden:

| | difficulty | Go | Python |
|---|---|---|---|
| Zeilen als Texte (`csv.parse`) | 0,41–0,43 | 0,43–0,46 | 2,12–2,15 |
| in einen `struct` (`csv.decode`) | 0,49 | 0,59–0,69 | 2,72–2,95 |

Das Ziel ist erreicht. Go rechnet dabei auf mehreren Kernen (Speicherverwaltung), die Spalte zeigt die Wanduhr.

```sh
nix shell nixpkgs#go nixpkgs#python3 nixpkgs#gcc -c bench/csv.sh target/release/dif /tmp/csv
```

## Startzeiten von `dif run`: gcc und tcc

2027-01-02, Commit c0dd087, derselbe Rechner, gcc 16.2, tcc 0.9.27 (unstable 2026-09-22); leichte Last
daneben. Median aus fünf Läufen in ms. Erster Start: ohne gespeichertes Programm.

| Programm | gcc, erster Start | tcc, erster Start | gcc, unverändert | tcc, unverändert |
|---|---|---|---|---|
| `examples/kino.dif` | 276 | 22 | 7,5 | 7,2 |
| `site/tutorial/9/robot.dif` | 544 | 65 | 50 | 49 |
| 9 959 erzeugte Zeilen | 2 209 | 136 | 89 | 94 |

Das Ziel „10 000 Zeilen unter 500 ms“ ist mit tcc schon beim ersten Start erreicht, mit gcc nicht.
Der Preis ist die Laufzeit des Programms, hier ohne `dif run` davor (gcc mit `-O1`, wie `dif run` es nimmt):

| Programm | gcc | tcc | tcc / gcc |
|---|---|---|---|
| `bench/fib.dif` | 149,5 | 252,7 | 1,7 |
| `bench/sieve.dif` | 71,9 | 538,3 | 7,5 |
| `bench/wc.dif`, 1 000 000 Wörter | 51,5 | 77,0 | 1,5 |

`bench/start.sh` wiederholt beide Tabellen; es startet die Programme der zweiten mit `dif run` aus dem
Speicher, zählt also dessen wenige ms mit.

```sh
nix develop -c bench/start.sh target/release/dif "$(command -v tcc)" /tmp/start
```

## http: Anfragen an denselben Rechner

2027-01-02, Commit b1d007f, derselbe Rechner, gcc 16.2, Go 1.27.5, Python 3, curl; keine anderen schweren
Läufe, Last etwa 2. Ein Server in Go auf 127.0.0.1 antwortet mit 1000 Bytes über HTTP/1.1. Median aus neun
Läufen in ms, vom Start bis zum Ende des Programms, die Anfragen nacheinander:

| | http, 1 | http, 100 | https, 1 | https, 100 |
|---|---|---|---|---|
| difficulty | **3,5** | 11,7 | **4,5** | 149,8 |
| Go `net/http`, wie vorgegeben | 4,6 | **9,8** | 14,1 | 19,5 |
| Go, neue Verbindung je Anfrage | 4,8 | 17,8 | 14,2 | 156,4 |
| Python `urllib` | 37,6 | 56,7 | 37,8 | 108,4 |
| curl, ein Aufruf | 10,2 | 17,3 | 11,1 | **19,2** |

- **Bei vielen Anfragen über https verliert difficulty deutlich**, auch gegen Python. `std.http` öffnet für jede
  Anfrage eine eigene Verbindung, und jede kostet hier rund 1,5 ms für den Handschlag. Go und curl behalten
  ihre Verbindung; mit neuen Verbindungen braucht Go ebenso lange. Python öffnet auch jedes Mal eine neue und
  ist trotzdem schneller, sein OpenSSL rechnet also schneller als Mbed TLS.
- Bei einer Anfrage zählt vor allem der Start des Programms.
- Über ein echtes Netz kommen je neuer Verbindung Hin- und Rückwege dazu; das ist hier nicht gemessen.
- Alle vier vertrauen nur dem einen Zertifikat des Servers (ECDSA, P-256). Die Zertifikate des Systems zu
  lesen kostet extra.

```sh
nix shell nixpkgs#go nixpkgs#python3 nixpkgs#gcc nixpkgs#curl nixpkgs#openssl \
  -c bench/http.sh target/release/dif /tmp/http
```
