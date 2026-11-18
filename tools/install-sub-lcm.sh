#!/usr/bin/env bash
# Install the recovered outer (lid) display driver into the kernel tree.
#
# The vendor driver for the serial_lcm node was never shipped as source; ours is
# a clean-room replacement derived from the stock binary (docs/OUTER-SCREEN.md).
#
# Idempotent: safe to re-run.
#
# Usage:
#   bash tools/install-sub-lcm.sh [kernel-tree]   default /root/vortexos/kernel/astro
set -uo pipefail
export HOME=/root

K=${1:-/root/vortexos/kernel/astro}
SRC=/mnt/c/Users/edu09/Documents/VortexOS/kernel-patches/sub_lcm

[ -d "$SRC" ] || { echo "no staged source at $SRC" >&2; exit 1; }
[ -d "$K/drivers/misc" ] || { echo "no kernel tree at $K" >&2; exit 1; }

echo "== copying driver -> $K/drivers/misc/vortex_sub_lcm.c"
cp "$SRC/vortex_sub_lcm.c" "$K/drivers/misc/vortex_sub_lcm.c"
sed -i 's/\r$//' "$K/drivers/misc/vortex_sub_lcm.c"

M="$K/drivers/misc/Makefile"
if grep -q 'vortex_sub_lcm' "$M"; then
	echo "== Makefile already builds it"
else
	echo "== Makefile: adding vortex_sub_lcm.o"
	# The file does not end with a newline in this tree; keep it well formed.
	tail -c 1 "$M" | od -An -c | grep -q '\\n' || echo >> "$M"
	echo 'obj-y += vortex_sub_lcm.o' >> "$M"
fi

echo
echo "== verification"
grep -n 'vortex_sub_lcm' "$M"
ls -l "$K/drivers/misc/vortex_sub_lcm.c"
