#!/usr/bin/env bash
I=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/include
f=$(grep -rl "MTK_FB_FORMAT_RGBX_8888" $I | head -1)
echo "file: $f"
n=$(grep -n "enum MTK_FB_FORMAT" "$f" | head -1 | cut -d: -f1)
echo "enum starts at $n"
sed -n "$((n)),$((n+25))p" "$f"
echo "=== orientation"
grep -n -A8 "MTK_FB_ORIENTATION_0" "$f" | head -14
