#!/usr/bin/env bash
# Cross-compile tools/vxplay.c into a static ARM binary for the handset.
#
# The include path points at the *kernel's own* uapi headers rather than the
# cross toolchain's, so `struct snd_pcm_hw_params` and the SNDRV_PCM_IOCTL_*
# numbers are byte-for-byte what the running kernel expects. A mismatch there
# fails in the worst way: the ioctl is accepted and the layout is garbage.
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
CC=${CC:-arm-linux-gnueabi-gcc-11}
K=${K:-/root/vortexos/kernel/astro}
HDR=${HDR:-/root/vortexos/kernel/hdr/include}
OUT=${OUT:-$here/../build/vxplay}

# `headers_install` output is the only copy that is safe to feed a userspace
# compiler: the raw include/uapi tree pulls in linux/compiler_types.h.
$CC -static -Os -Wall -Wextra -Wno-unused-parameter \
	-I"$HDR" \
	-o "$OUT" "$here/vxplay.c" || exit 1

file "$OUT"
ls -l "$OUT"
