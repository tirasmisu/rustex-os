#!/usr/bin/env bash
set -u
echo "########## live DTS leds section ##########"
sed -n '3735,3830p' /tmp/live.dts

echo
echo "########## mode enum ##########"
grep -n -B3 -A14 'MT65XX_LED_MODE_PWM' \
  /root/vortexos/kernel/astro/drivers/misc/mediatek/leds/mt6739/mtk_leds_sw.h
