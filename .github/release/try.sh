#!/bin/sh
# Tries an archive in a clean container: try.sh <archive> <glibc|musl|no-compiler>
set -eu
mkdir -p /tmp/try && cd /tmp/try
tar xzf "$1"
PATH="$PATH:$(echo "$PWD"/dif-*)"
dif --version

cat > hello.dif <<'DIF'
void main(): print("Hello from difficulty")

test "sum" {
	assert(1 + 1 == 2)
}
DIF
dif check hello.dif

if [ "$2" = no-compiler ]; then
	status=0
	dif run hello.dif 2> said || status=$?
	cat said
	[ "$status" = 2 ]
	grep "apt install gcc" said
	exit
fi

# between dif and the compiler: notes how each call ended
cat > compiler <<'CC'
#!/bin/sh
status=0
gcc "$@" || status=$?
echo "$status $*" >> /tmp/try/calls
exit $status
CC
chmod +x compiler
export CC="$PWD/compiler"

[ "$(dif run hello.dif)" = "Hello from difficulty" ]
dif build hello.dif -o hello
[ "$(./hello)" = "Hello from difficulty" ]
dif test hello.dif

cat > start.dif <<'DIF'
use std.process

void main() {
	print(process.output(["cat"], input: "in", limit: 20s))
	print(process.run(["sh", "-c", "exit 3"]))
	print(process.run(["no-such-program"]))
}
DIF
dif run start.dif > ended
cat > want <<'TEXT'
ok(Output{stdout: "in", stderr: ""})
err(Err.Failed("sh", 3, Output{stdout: "", stderr: ""}))
err(Err.NotFound("no-such-program"))
TEXT
cmp ended want
dif build start.dif -o start
./start > ended
cmp ended want

# the library for https links; without the log, it may be built here (src/tls.rs)
cat > https.dif <<'DIF'
use std.http

void main() {
	str|http.Err page = http.get("https://127.0.0.1:1/")
	print(page)
}
DIF
[ "$(CC=gcc dif run https.dif)" = 'err(Err.NoConnection("127.0.0.1:1"))' ]

# with musl dif compiles the runtime along, see build.rs; with glibc that would only be slower
[ "$2" = glibc ] || exit 0
grep "dif_rt.o" calls
if grep -v "^0 " calls; then
	echo "a call of the C compiler failed" >&2
	exit 1
fi
