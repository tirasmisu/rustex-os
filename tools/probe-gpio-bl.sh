#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro
echo "########## every GPIO-mode implementation in the tree ##########"
grep -rn -A4 'case MT65XX_LED_MODE_GPIO' $K/drivers/misc/mediatek/leds/ | head -60

echo
echo "########## gpio helpers referenced by the led driver ##########"
grep -rn 'gpio' $K/drivers/misc/mediatek/leds/mt6739/mtk_leds.c | head -20
grep -rn 'gpio' $K/drivers/misc/mediatek/leds/mt6739/mtk_leds_hal.h | head -20

echo
echo "########## does the stock dts describe the backlight pin? ##########"
grep -rn -i 'bl_en\|backlight\|bl-' /mnt/c/Users/edu09/Documents/VortexOS/firmware/kernel-ref/k39tv1_bsp_1g_k419.dts | head -20

echo
echo "########## odm/leds in the vendor dts ##########"
grep -n -A40 'odm' /mnt/c/Users/edu09/Documents/VortexOS/firmware/kernel-ref/k39tv1_bsp_1g_k419.dts | head -60
