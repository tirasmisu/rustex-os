#!/usr/bin/env bash
# Cross-compile tools/vxroute.c into a static ARM binary for the handset.
#
# Same headers and flags as build-vxplay.sh: the control structs are passed
# straight through ioctl, so the ABI has to come from this kernel's own UAPI or
# ELEM_WRITE writes into the wrong fields of a struct the kernel reads.
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
CC=${CC:-arm-linux-gnueabi-gcc-11}
HDR=${HDR:-/root/vortexos/kernel/hdr/include}
OUT=${OUT:-$here/../build/vxroute}

$CC -static -Os -Wall -Wextra -Wno-unused-parameter \
	-I"$HDR" \
	-o "$OUT" "$here/vxroute.c" || exit 1

file "$OUT"
ls -l "$OUT"
