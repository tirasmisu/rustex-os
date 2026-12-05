#!/usr/bin/env bash
# Cross-compile tools/vxsuper.c into a static ARM binary.
#
# Uses the kernel's *installed* uapi headers (headers_install output), so
# `struct dm_ioctl` and the DM_* ioctl numbers are exactly what the running
# kernel expects. udev/devtmpfs are absent on this phone, which is why the tool
# makes its own /dev/device-mapper node instead of relying on one existing.
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
CC=${CC:-arm-linux-gnueabi-gcc-11}
HDR=${HDR:-/root/vortexos/kernel/hdr/include}
OUT=${OUT:-$here/../build/vxsuper}

$CC -static -Os -Wall -Wextra -Wno-unused-parameter \
	-I"$HDR" \
	-o "$OUT" "$here/vxsuper.c" || exit 1

file "$OUT"
ls -l "$OUT"
