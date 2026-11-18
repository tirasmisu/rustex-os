#!/usr/bin/env bash
# Build the hinge hall module out of tree, for the kernel that is already
# running. Loadable on purpose: the pin can be identified and the polarity
# corrected with insmod/rmmod instead of a flash cycle.
#
# Usage:  wsl -d Ubuntu -u root --exec bash /mnt/c/.../tools/build-lid-module.sh
set -uo pipefail

export HOME=/root
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
export LC_ALL=C

K=${K:-/root/vortexos/kernel/astro}
OUT=${OUT:-/root/vortexos/kernel/out}
SRC=/mnt/c/Users/edu09/Documents/VortexOS/kernel-patches/lid
DST=/root/vortexos/kmods/lid
CROSS=${CROSS:-arm-linux-gnueabi-}
CC11=${CC11:-arm-linux-gnueabi-gcc-11}

[ -d "$SRC" ] || { echo "no module source at $SRC" >&2; exit 1; }
[ -d "$K" ] || { echo "no kernel tree at $K" >&2; exit 1; }
[ -f "$OUT/Module.symvers" ] || { echo "no Module.symvers in $OUT" >&2; exit 1; }

mkdir -p "$DST"
cp "$SRC/Makefile" "$SRC/vortex_lid.c" "$DST/"
sed -i 's/\r$//' "$DST/Makefile" "$DST/vortex_lid.c"

# The freshly copied files are newer than anything already built.
make -C "$K" O="$OUT" M="$DST" ARCH=arm \
	CROSS_COMPILE="$CROSS" CC="$CC11" \
	KCFLAGS="-Wno-error" \
	modules 2>&1 | tail -25

KO="$DST/vortex_lid.ko"
[ -f "$KO" ] || { echo "build produced no .ko" >&2; exit 1; }

echo
echo "== $KO"
ls -l "$KO"
echo "== vermagic"
arm-linux-gnueabi-objdump -s -j .modinfo "$KO" 2>/dev/null | tr -d '\0' |
	grep -o 'vermagic=[^ ]*' || strings "$KO" | grep vermagic
echo "== running kernel says"
echo "   (compare with: adb shell cat /proc/version)"
