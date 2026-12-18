#!/usr/bin/env bash
# Cross-compile tools/vxcap.c into a static ARM binary for the handset.
#
# Same include path and flags as build-vxplay.sh on purpose: the recorder and the
# player must agree byte-for-byte on `struct snd_pcm_hw_params`, or the capture
# request that succeeds here would describe a different device than the one the
# chime plays through -- and the measurement would be of the wrong stream.
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
CC=${CC:-arm-linux-gnueabi-gcc-11}
K=${K:-/root/vortexos/kernel/astro}
HDR=${HDR:-/root/vortexos/kernel/hdr/include}
OUT=${OUT:-$here/../build/vxcap}

$CC -static -Os -Wall -Wextra -Wno-unused-parameter \
	-I"$HDR" \
	-o "$OUT" "$here/vxcap.c" || exit 1

file "$OUT"
ls -l "$OUT"
