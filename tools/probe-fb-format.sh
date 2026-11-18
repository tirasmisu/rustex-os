#!/usr/bin/env bash
# Find the MTK_FB_FORMAT enum and the layer-id options the fb driver uses.
K=/root/vortexos/kernel/astro
V=$K/drivers/misc/mediatek/video
echo "=== header search (whole video + include trees)"
grep -rln "MTK_FB_FORMAT_RGBX_8888" $V $K/include 2>/dev/null | head -5
echo
echo "=== _convert_fb_layer_to_disp_input format switch"
n=$(grep -n "_convert_fb_layer_to_disp_input" $V/mt6739/videox/mtkfb.c | head -1 | cut -d: -f1)
echo "starts at $n"
sed -n "$((n)),$((n+80))p" $V/mt6739/videox/mtkfb.c | grep -n -A12 "src_fmt\|fmt" | head -40
echo
echo "=== where FB_LAYER option is defined"
grep -rn "FB_LAYER" $V --include=*.c --include=*.h 2>/dev/null | grep -v mtkfb.c | head -10
