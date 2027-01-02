#!/usr/bin/env bash
# Takes the files of Mbed TLS that `dif` needs out of an archive of the library:
#   mbedtls/update.sh mbedtls-4.1.2.tar.bz2
# The archive has to be the one whose checksum README.md names, and the files go to mbedtls/src.
# Which files that are is found out here: all that end up in a program with the two configurations.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
archive=$(realpath "$1")
wanted=$(sed -n 's/^- sha256: `\([0-9a-f]\{64\}\)`$/\1/p' "$here/README.md")
echo "$wanted  $archive" | sha256sum --check

work=$(mktemp -d)
trap 'rm -r "$work"' EXIT
tar -C "$work" --strip-components=1 -xf "$archive"
cd "$work"

crypto=tf-psa-crypto
flags=(-std=c11 -D_GNU_SOURCE -O2 -ffunction-sections -fdata-sections -I"$here" -I"$here/../rt"
	-DMBEDTLS_CONFIG_FILE='"tls_config.h"' -DTF_PSA_CRYPTO_CONFIG_FILE='"crypto_config.h"'
	-Iinclude -Ilibrary)
for folder in include core dispatch extras platform utilities drivers/builtin/include drivers/builtin/src; do
	flags+=(-I"$crypto/$folder")
done

gcc "${flags[@]}" -MMD -MF glue.o.d -c "$here/../rt/dif_tls.c" -o glue.o
objects=()
while read -r file; do
	object=${file//\//_}.o
	gcc "${flags[@]}" -MMD -MF "$object.d" -c "$file" -o "$object"
	objects+=("$object")
done < <(find library "$crypto"/{core,dispatch,extras,platform,utilities,drivers/builtin/src} -name '*.c' | sort)
echo 'extern int dif_tls_start(void); int main(void) { return dif_tls_start(); }' > main.c
gcc -w main.c glue.o "${objects[@]}" -Wl,--gc-sections,-Map=map -o program

# empty on x86: without them nothing links on ARM
arm=(aesce chacha20_neon)

# a file is needed if something of it is in the program; those for ARM always
needed() {
	awk '/^Linker script and memory map/ { on = 1 }
		on && $NF ~ /\.c\.o$/ && $(NF-1) ~ /^0x/ && $(NF-1) != "0x0" && $(NF-2) !~ /^0x0+$/ { print $NF }' map | sort -u
	printf "${crypto}_drivers_builtin_src_%s.c.o\n" "${arm[@]}"
}
mapfile -t dependencies < <(needed | sed 's/$/.d/')
cat glue.o.d "${dependencies[@]}" | tr ' \\' '\n\n' | grep -E "^(include|library|$crypto)/" | sort -u > files
# headers that only ARM reads
for name in $(printf "$crypto/drivers/builtin/src/%s.c\n" "${arm[@]}" | xargs grep -ho '#include "[a-z0-9_]*\.h"' | cut -d'"' -f2); do
	find include library "$crypto"/{include,core,dispatch,extras,platform,utilities,drivers/builtin} -name "$name"
done >> files
sort -u -o files files

rm -rf "$here/src"
mkdir "$here/src"
tar -cf - -T files LICENSE | tar -C "$here/src" -xf -
echo "$(wc -l < files) files in mbedtls/src; now run the tests and look at git diff --stat"
