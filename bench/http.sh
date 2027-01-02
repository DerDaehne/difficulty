#!/usr/bin/env bash
# 1 and 100 requests, one after the other, to a server on this machine: difficulty against Python
# `urllib`, curl and Go `net/http`, over http and https.
# Usage, on a quiet machine: bench/http.sh <dif program> <new empty work folder>
#   nix shell nixpkgs#go nixpkgs#python3 nixpkgs#gcc nixpkgs#curl nixpkgs#openssl \
#     -c bench/http.sh target/release/dif /tmp/http
# Each time is the median of RUNS (9) runs in ms, from the start of the program to its end.
set -euo pipefail
dif=$(realpath "$1"); runs=${RUNS:-9}
mkdir "$2"; cd "$2"; export HOME=$PWD GOCACHE=$PWD/cache GO111MODULE=off

cat > client.dif <<'X'
use std.http
use std.os

void|http.Err main() {
	[]str args = os.args()
	int bytes = 0
	for int _ in range(args[1].parse_int() ?? 0) {
		str page = try http.get(args[0])
		bytes += page.len()
	}
	print(bytes)
}
X
cat > client.py <<'X'
import sys
import urllib.request

size = 0
for _ in range(int(sys.argv[2])):
    with urllib.request.urlopen(sys.argv[1]) as answer:
        size += len(answer.read().decode())
print(size)
X
mkdir client server
cat > client/main.go <<'X'
package main

import (
	"fmt"
	"io"
	"net/http"
	"os"
	"strconv"
)

func main() {
	count, _ := strconv.Atoi(os.Args[2])
	// "new": a connection of its own for each request, as difficulty and urllib have it
	client := &http.Client{Transport: &http.Transport{DisableKeepAlives: os.Args[3] == "new"}}
	size := 0
	for i := 0; i < count; i++ {
		answer, err := client.Get(os.Args[1])
		if err != nil {
			panic(err)
		}
		body, err := io.ReadAll(answer.Body)
		answer.Body.Close()
		if err != nil {
			panic(err)
		}
		size += len(body)
	}
	fmt.Println(size)
}
X
cat > server/main.go <<'X'
package main

import (
	"crypto/tls"
	"fmt"
	"net"
	"net/http"
	"strings"
)

func main() {
	page := strings.Repeat("x", 1000)
	http.HandleFunc("/", func(w http.ResponseWriter, _ *http.Request) { fmt.Fprint(w, page) })
	plain, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		panic(err)
	}
	secure, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		panic(err)
	}
	fmt.Printf("http://%s/ https://%s/\n", plain.Addr(), secure.Addr())
	go http.Serve(plain, nil)
	// without HTTP/2, which only some of the clients speak
	server := &http.Server{TLSConfig: &tls.Config{NextProtos: []string{"http/1.1"}}}
	panic(server.ServeTLS(secure, "server.pem", "server.key"))
}
X
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -keyout server.key -out server.pem \
	-days 2 -subj /CN=bench -addext subjectAltName=IP:127.0.0.1 2>/dev/null
export SSL_CERT_FILE=$PWD/server.pem # all four trust only this certificate
"$dif" build client.dif -o client-dif
go build -o client-go client/main.go
go build -o server-go server/main.go
./server-go > addresses & server=$!
trap 'kill $server' EXIT
for _ in $(seq 50); do [ -s addresses ] && break; sleep 0.1; done
read -r plain secure < addresses

curl_many() { # one call of curl, which keeps its connection
	local all=(); for _ in $(seq "$2"); do all+=("$1"); done
	curl -qsS --cacert server.pem "${all[@]}" | wc -c
}
median() { # median <bytes that have to arrive> <command…>
	local want=$1 start end got; shift
	for _ in $(seq "$runs"); do
		start=$(date +%s%N); got=$("$@"); end=$(date +%s%N)
		[ "$((got))" = "$want" ] || { echo "$*: $got bytes instead of $want" >&2; exit 1; }
		echo $(((end - start) / 1000))
	done | sort -n | awk '{ms[NR] = $1 / 1000} END {printf "%.1f ms\n", ms[int((NR + 1) / 2)]}'
}
echo "load $(cut -d' ' -f1-3 /proc/loadavg)"
for url in "$plain" "$secure"; do
	for count in 1 100; do
		echo "== ${url%%:*}, $count"
		size=$((count * 1000))
		echo "difficulty            $(median $size ./client-dif "$url" $count)"
		echo "go, new connections   $(median $size ./client-go "$url" $count new)"
		echo "go, as it comes       $(median $size ./client-go "$url" $count kept)"
		echo "python urllib         $(median $size python3 -I client.py "$url" $count)"
		echo "curl, one call        $(median $size curl_many "$url" $count)"
	done
done
echo "load $(cut -d' ' -f1-3 /proc/loadavg)"
