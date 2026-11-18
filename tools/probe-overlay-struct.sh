#!/usr/bin/env bash
I=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/include
V=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739/videox
echo "=== struct fb_overlay_layer"
grep -n -A30 "struct fb_overlay_layer {" $I/mtkfb_info.h | head -45
echo "=== handler for SET_MULTIPLE_LAYERS / SET_OVERLAY_LAYER"
grep -n "MTKFB_SET_MULTIPLE_LAYERS\|MTKFB_SET_OVERLAY_LAYER" $V/mtkfb.c | head
