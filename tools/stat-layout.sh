#!/usr/bin/env bash
# Print sizeof/offsetof for struct stat64 under the ARM EABI cross compiler.
# Runs the program under qemu-arm if available, otherwise falls back to a
# preprocessor-only dump (offsets are still checkable via a static assert).
set -uo pipefail
SRC=/mnt/c/Users/edu09/Documents/VortexOS/tools/stat-layout.c
OUT=/tmp/stat-layout
CC=arm-linux-gnueabi-gcc-11

"$CC" -static -o "$OUT" "$SRC" || exit 1
if command -v qemu-arm-static >/dev/null 2>&1; then
	exec qemu-arm-static "$OUT"
fi
if command -v qemu-arm >/dev/null 2>&1; then
	exec qemu-arm "$OUT"
fi
echo "no qemu-arm; falling back to a host-side compile with -m32 is not valid"
echo "for EABI. Install qemu-user-static to run this, or read the values from:"
echo "  $CC -E -P $SRC | grep -n st_mtime"
