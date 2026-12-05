#!/usr/bin/env bash
set -u
for f in /mnt/c/Users/edu09/Documents/VortexOS/firmware/base.dtb \
         /mnt/c/Users/edu09/Documents/VortexOS/build/boot_a.dbi.img \
         /mnt/c/Users/edu09/Documents/VortexOS/build/boot_a.nodbi.img ; do
  printf '%-72s lcd-backlight=%s  mediatek,leds=%s\n' "$f" \
    "$(grep -a -c 'lcd-backlight' "$f")" "$(grep -a -c 'mediatek,leds' "$f")"
done

echo
echo "=== where cust led list comes from ==="
grep -rn 'get_cust_led_dtsi\|cust_led_list' /root/vortexos/kernel/astro/drivers/misc/mediatek/leds/*.c \
  /root/vortexos/kernel/astro/drivers/misc/mediatek/leds/mt6739/*.c | head -20

echo
echo "=== probe path ==="
grep -rn -A25 'static int mt_leds_probe' /root/vortexos/kernel/astro/drivers/misc/mediatek/leds/mtk_leds_drv.c | head -45
