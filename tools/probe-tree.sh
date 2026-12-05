#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro
L=$K/drivers/misc/mediatek/leds/mt6739/mtk_leds.c

echo "########## how the DT config fills cust.mode / cust.data ##########"
grep -n 'led_mode\|of_property\|cust->data\|cust\.data\|\.data =\|data =' "$L" | head -30

echo
echo "########## set_backlight in the LCM interface ##########"
grep -rn 'set_backlight' "$K/drivers/misc/mediatek/lcm/inc/lcm_drv.h" 2>/dev/null
grep -rn 'set_backlight' "$K/drivers/misc/mediatek/video/include/" 2>/dev/null | head -5

echo
echo "########## does OUR panel driver implement it? ##########"
grep -n 'set_backlight\|LCM_DRIVER\|\.name' \
  "$K/drivers/misc/mediatek/lcm/st7789p3_dbi_4wire/st7789p3_dbi_4wire.c" | head

echo
echo "########## how other mt6739 panels do it ##########"
grep -rln 'set_backlight' "$K/drivers/misc/mediatek/lcm/" 2>/dev/null | head -8
