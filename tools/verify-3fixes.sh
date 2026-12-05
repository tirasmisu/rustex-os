#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro
echo "=== CHRWDT kick present? ==="
grep -c 'PMIC_RG_CHRWDT_WR, 1' $K/drivers/misc/mediatek/pmic/mt6357/v1/mt6357_charger.c
grep -n -A4 'static void watchdog_int_handler' $K/drivers/misc/mediatek/pmic/mt6357/v1/mt6357_charger.c

echo
echo "=== DBI irq branch present? ==="
grep -n 'DISP_MODULE_DBI' $K/drivers/misc/mediatek/video/mt6739/dispsys/ddp_irq.c

echo
echo "=== LED backlight fix present? ==="
grep -n 'mtkfb_set_backlight_level(level)' $K/drivers/misc/mediatek/leds/mt6739/mtk_leds.c
