#!/usr/bin/env bash
# Build the CCB window module out of tree, for the kernel in the tree.
#
# Loadable rather than built in on purpose: the mapping flags and the window
# size are exactly the things being experimented with, and a rebuild of the
# kernel to try MEMREMAP_WC instead of MEMREMAP_WB costs a flash cycle plus a
# battery pull whenever the console wedges.
#
# Usage:  wsl -d Ubuntu -u root --exec bash /mnt/c/.../tools/build-ccb-module.sh
set -uo pipefail

export HOME=/root
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
export LC_ALL=C

K=${K:-/root/vortexos/kernel/astro}
OUT=${OUT:-/root/vortexos/kernel/out}
SRC=/mnt/c/Users/edu09/Documents/VortexOS/kernel-patches/ccb
DST=/root/vortexos/kmods/ccb
CROSS=${CROSS:-arm-linux-gnueabi-}
CC11=${CC11:-arm-linux-gnueabi-gcc-11}

[ -d "$SRC" ] || { echo "no module source at $SRC" >&2; exit 1; }
[ -d "$K" ] || { echo "no kernel tree at $K" >&2; exit 1; }
[ -f "$OUT/Module.symvers" ] || { echo "no Module.symvers in $OUT" >&2; exit 1; }

mkdir -p "$DST"
# The .c in kernel-patches is the source of truth; the copy in kmods/ is a
# build artefact directory and had silently drifted (it still had the ioremap
# version from the first attempt).
cp "$SRC/Makefile" "$SRC/vx_ccb.c" "$DST/"
sed -i 's/\r$//' "$DST/Makefile" "$DST/vx_ccb.c"
rm -f "$DST"/*.o "$DST"/*.ko "$DST"/*.mod.c

make -C "$K" O="$OUT" M="$DST" ARCH=arm \
	CROSS_COMPILE="$CROSS" CC="$CC11" \
	KCFLAGS="-Wno-error" \
	modules 2>&1 | tail -25

KO="$DST/vx_ccb.ko"
[ -f "$KO" ] || { echo "build produced no .ko" >&2; exit 1; }

echo
echo "== $KO"
ls -l "$KO"
echo "== strings that say what the build contains"
arm-linux-gnueabi-objdump -s -j .modinfo "$KO" 2>/dev/null | tr -d '\0' |
	grep -o 'vermagic=[^ ]*'
strings "$KO" | grep -E 'memremap_w(cc|t|b)|ioremap_nocache|UNRELIABLE' | sort -u
