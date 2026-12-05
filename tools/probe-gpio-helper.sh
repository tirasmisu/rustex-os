#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro
echo "########## brightness_set_gpio definition ##########"
grep -rn 'brightness_set_gpio' $K/drivers/misc/mediatek/leds/ | head -10

echo
echo "########## its body ##########"
grep -rn -A20 'static.*brightness_set_gpio' $K/drivers/misc/mediatek/leds/ | head -40

echo
echo "########## stock dmesg: any led/gpio backlight evidence ##########"
grep -a -i 'brightness_set_cust\|LED\]\|lcd-backlight' \
  /mnt/c/Users/edu09/Documents/VortexOS/firmware/dmesg-stock.txt | head -10

echo
echo "########## psci/pmic gpio helpers in tree ##########"
grep -rn 'mt_set_gpio_out' $K/drivers/misc/mediatek/leds/ | head -5
