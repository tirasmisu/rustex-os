#!/usr/bin/env bash
# Small helper: grep the kernel tree for one or more literal strings.
F=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739/videox
for pat in "$@"; do
    echo "=== $pat"
    grep -rn --include=*.c --include=*.h "$pat" "$F" | head -12
done
