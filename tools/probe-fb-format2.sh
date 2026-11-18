#!/usr/bin/env bash
K=/root/vortexos/kernel/astro
echo "=== who defines MTK_FB_FORMAT_RGBX_8888 (whole tree)"
grep -rln "MTK_FB_FORMAT_RGBX_8888" $K --include=*.h 2>/dev/null | head -5
echo
echo "=== FB_LAYER assignment"
grep -rn "FB_LAYER *=" $K/drivers/misc/mediatek/video/mt6739/videox/*.c | head -10
echo
echo "=== get_option / option table"
grep -rn "primary_display_get_option" $K/drivers/misc/mediatek/video/mt6739/videox/primary_display.c | head -5
grep -rn "\"FB_LAYER\"" $K/drivers/misc/mediatek/video/mt6739/videox/*.c $K/drivers/misc/mediatek/video/mt6739/dispsys/*.c 2>/dev/null | head -10
