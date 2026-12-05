#!/usr/bin/env bash
# Install the hinge hall driver into the kernel tree, as a built-in.
#
# It started life as a module so the pin and its polarity could be corrected
# with insmod/rmmod instead of a flash cycle (docs/OWN-OS.md). Both are settled
# now, and a module disappears on reboot, so it belongs in the image.
#
# Idempotent: safe to re-run.
#
# Usage:
#   bash tools/install-lid.sh [kernel-tree]   default /root/vortexos/kernel/astro
set -uo pipefail
export HOME=/root

K=${1:-/root/vortexos/kernel/astro}
SRC=/mnt/c/Users/edu09/Documents/VortexOS/kernel-patches/lid

[ -d "$SRC" ] || { echo "no staged source at $SRC" >&2; exit 1; }
[ -d "$K/drivers/misc" ] || { echo "no kernel tree at $K" >&2; exit 1; }

echo "== copying driver -> $K/drivers/misc/vortex_lid.c"
cp "$SRC/vortex_lid.c" "$K/drivers/misc/vortex_lid.c"
sed -i 's/\r$//' "$K/drivers/misc/vortex_lid.c"

M="$K/drivers/misc/Makefile"
if grep -q 'vortex_lid' "$M"; then
	echo "== Makefile already builds it"
else
	echo "== Makefile: adding vortex_lid.o"
	tail -c 1 "$M" | od -An -c | grep -q '\\n' || echo >> "$M"
	echo 'obj-y += vortex_lid.o' >> "$M"
fi

echo
echo "== verification"
grep -n 'vortex_lid' "$M"
ls -l "$K/drivers/misc/vortex_lid.c"
