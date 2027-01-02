#!/usr/bin/env bash
# 100 MB of CSV: difficulty against Python `csv` and Go `encoding/csv`, as rows of texts and as
# structs. Goal set before: faster than Python, at most twice the time of Go.
# Usage, on a quiet machine: bench/csv.sh <dif program> <new empty work folder>
#   nix shell nixpkgs#go nixpkgs#python3 nixpkgs#gcc -c bench/csv.sh target/release/dif /tmp/csv
set -euo pipefail
dif=$(realpath "$1"); work=$2
mkdir "$work"; cd "$work"

cat > rows.dif <<'X'
use std.csv
use std.io

void main() {
	[][]str rows = csv.parse(io.read_file("big.csv") ?? "") ?? []
	print(rows.len() - 1)
}
X
cat > structs.dif <<'X'
use std.csv
use std.io

struct Sale {
	int id
	str product
	f64 unit_price
	int count
	?str note
}

void main() {
	[]Sale sales = csv.decode(io.read_file("big.csv") ?? "") ?? []
	int count = 0
	for Sale sale in sales: count += sale.count
	print("{sales.len()} {count}")
}
X
cat > rows.py <<'X'
import csv
with open("big.csv", newline="", encoding="utf-8") as f:
    print(len(list(csv.reader(f))) - 1)
X
cat > structs.py <<'X'
import csv
from dataclasses import dataclass

@dataclass(slots=True)
class Sale:
    id: int
    product: str
    unit_price: float
    count: int
    note: str | None

with open("big.csv", newline="", encoding="utf-8") as f:
    reader = csv.reader(f)
    next(reader)
    sales = [Sale(int(r[0]), r[1], float(r[2]), int(r[3]), r[4] or None) for r in reader]
print(len(sales), sum(s.count for s in sales))
X
mkdir go; cat > go/main.go <<'X'
package main

import (
	"bytes"
	"encoding/csv"
	"fmt"
	"os"
	"strconv"
)

type Sale struct {
	ID        int
	Product   string
	UnitPrice float64
	Count     int
	Note      *string
}

func must[T any](v T, err error) T {
	if err != nil {
		panic(err)
	}
	return v
}

func main() {
	reader := csv.NewReader(bytes.NewReader(must(os.ReadFile("big.csv"))))
	if os.Args[1] == "rows" {
		fmt.Println(len(must(reader.ReadAll())) - 1)
		return
	}
	must(reader.Read())
	var sales []Sale
	count := 0
	for {
		r, err := reader.Read()
		if err != nil {
			break
		}
		s := Sale{ID: must(strconv.Atoi(r[0])), Product: r[1], UnitPrice: must(strconv.ParseFloat(r[2], 64)), Count: must(strconv.Atoi(r[3]))}
		if r[4] != "" {
			s.Note = &r[4]
		}
		count += s.Count
		sales = append(sales, s)
	}
	fmt.Println(len(sales), count)
}
X
awk 'BEGIN {
	print "Id,Product,Unit Price,Count,Note"
	for (i = 1; size < 100000000; i++) {
		note = i % 10 == 0 ? "\"says \"\"ok\"\", twice\"" : i % 3 == 0 ? "" : "delivered on time"
		line = i ",product number " i % 9973 "," (i % 100000) / 8 "," i % 97 "," note
		size += length(line) + 1
		print line
	}
}' > big.csv
ls -l big.csv | awk '{print $5, "bytes"}'

"$dif" build rows.dif -o rows-dif
"$dif" build structs.dif -o structs-dif
GOCACHE="$work/cache" GO111MODULE=off go build -o sales-go go/main.go

TIMEFORMAT='%R s real, %U s user, %S s system'
for round in 1 2 3; do
	for form in rows structs; do
		echo "== $form, round $round"
		echo -n "difficulty "; time "./$form-dif"
		echo -n "go         "; time ./sales-go "$form"
		echo -n "python     "; time python3 -I "$form.py"
	done
done
