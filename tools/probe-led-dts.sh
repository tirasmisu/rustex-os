#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro
echo "########## dts files with led_mode ##########"
grep -rln 'led_mode' $K/arch/arm/boot/dts/ 2>/dev/null | head -20
echo
echo "########## the mt6739 led node definition ##########"
grep -rn -B4 -A14 'led_mode' $K/arch/arm/boot/dts/mt6739.dtsi 2>/dev/null | head -40
echo
echo "########## board dts includes ##########"
grep -n 'include' $K/arch/arm/boot/dts/k39tv1_bsp_1g.dts 2>/dev/null | head -20
echo
echo "########## default table in mtk_leds.c? ##########"
grep -n 'MT65XX_LED_MODE_CUST_BLS_PWM\|disp_bls_set_backlight\|static struct cust_mt65xx_led' \
  $K/drivers/misc/mediatek/leds/mt6739/mtk_leds.c | head
echo
echo "########## is disp_bls_set_backlight defined anywhere? ##########"
grep -rn 'int disp_bls_set_backlight' $K/drivers/misc/mediatek/ | head
