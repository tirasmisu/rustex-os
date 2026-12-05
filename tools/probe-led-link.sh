#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro
echo "=== includes in mtk_leds.c ==="
grep -n "#include" $K/drivers/misc/mediatek/leds/mt6739/mtk_leds.c | head -25
echo
echo "=== mtkfb backlight API ==="
grep -rn "mtkfb_set_backlight_level" $K/drivers/misc/mediatek/video/include/mtkfb.h
echo
echo "=== our config ==="
grep -E "^CONFIG_MTK_FB=|^CONFIG_MTK_LEDS=|^CONFIG_MTK_PWM=|^CONFIG_MTK_FB_DUMMY|^CONFIG_BACKLIGHT_SUPPORT" /root/vortexos/kernel/out/.config
echo
echo "=== symbol in our build ==="
grep -c "mtkfb_set_backlight_level" /root/vortexos/kernel/out/System.map
echo
echo "=== mtkfb implementation ==="
grep -rn -A12 "int mtkfb_set_backlight_level" $K/drivers/misc/mediatek/video/common/mtkfb.c | head -25
