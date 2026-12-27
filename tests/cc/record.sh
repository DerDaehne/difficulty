#!/bin/sh
# The C compiler $REAL_CC. Every call adds its arguments as one line to $CC_LOG. With $BAD_OBJECT
# that file takes the place of the object files a call names.
[ "$1" = --version ] && exit 0
echo " $* " >>"$CC_LOG"
if [ -n "$BAD_OBJECT" ]; then
	for arg in "$@"; do
		case $arg in *.o) cp "$BAD_OBJECT" "$arg" ;; esac
	done
fi
exec "$REAL_CC" "$@"
