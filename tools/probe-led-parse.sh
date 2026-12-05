#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro
L=$K/drivers/misc/mediatek/leds/mt6739/mtk_leds.c

echo "########## mode enum ##########"
grep -n -A10 'MT65XX_LED_MODE_PWM' $K/drivers/misc/mediatek/leds/mtk_leds_sw.h | head -20

echo
echo "########## driver probe: which array / dts lookup ##########"
sed -n '195,270p' "$L"

echo
echo "########## does our compiled DTB contain the leds node? ##########"
DTB=$K/../out/arch/arm/boot/dts/k39tv1_bsp_1g.dtb
ls -l "$DTB" 2>/dev/null || echo "no dtb at $DTB"
if [ -f "$DTB" ]; then
  /usr/bin/dtc -I dtb -O dts "$DTB" 2>/dev/null | grep -n -B2 -A6 'lcd-backlight' | head -30
fi
