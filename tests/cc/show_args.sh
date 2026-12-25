#!/bin/sh
# A C compiler that builds nothing: it writes its arguments to stderr and fails.
[ "$1" = --version ] && exit 0
echo "$@" >&2
exit 1
