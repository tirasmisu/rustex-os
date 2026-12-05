#!/usr/bin/env bash
# Survey the MTK LCM framework so the new panel drivers match its conventions.
set -u
L=/root/vortexos/kernel/astro/drivers/misc/mediatek/lcm

echo "=== framework files ==="
ls "$L" | grep -v '^[a-z0-9_]*_dbi\|_dsi_\|_rgb_\|_lvds' | head -20

echo
echo "=== inc/ headers ==="
ls "$L/inc" 2>/dev/null

echo
echo "=== LCM_TYPE_* usage ==="
grep -rn 'LCM_TYPE_DBI' "$L" --include=*.c --include=*.h | head -10

echo
echo "=== a small reference driver (kd070d5450nha6_rgb_dpi) ==="
ls "$L/kd070d5450nha6_rgb_dpi" 2>/dev/null
head -60 "$L/kd070d5450nha6_rgb_dpi/kd070d5450nha6_rgb_dpi.c" 2>/dev/null

echo
echo "=== how lcm_list registers drivers ==="
sed -n '1,40p' "$L/mt65xx_lcm_list.c"
grep -n 'extern struct LCM_DRIVER' "$L/mt65xx_lcm_list.c" | head -5
grep -n 'lcm_driver_list\[\]' -A15 "$L/mt65xx_lcm_list.c" | head -25

echo
echo "=== Kconfig pattern ==="
head -40 "$L/Kconfig"
