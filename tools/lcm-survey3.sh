#!/usr/bin/env bash
# Learn the DBI driver interface + how the per-panel macro gets defined.
set -u
K=/root/vortexos/kernel/astro
L=$K/drivers/misc/mediatek/lcm

echo "=== where is a panel macro like ES6311_ANX6585_ZIGZAG_WXGA defined? ==="
grep -rn 'ES6311_ANX6585_ZIGZAG_WXGA' "$K" --include=Makefile --include=Kconfig --include=*.h --include=*.mk 2>/dev/null | head -8
echo "--- any auto-generated define plumbing? ---"
grep -rn 'CUSTOM_KERNEL_LCM' "$K/drivers/misc/mediatek" --include=Makefile --include=*.h 2>/dev/null | head -8

echo
echo "=== LCM_DBI_PARAMS + LCM_DRIVER struct ==="
awk '/struct LCM_DBI_PARAMS/,/^};/' "$L/inc/lcm_drv.h" | head -40
echo "---- driver struct ----"
awk '/^struct LCM_DRIVER/,/^};/' "$L/inc/lcm_drv.h" | head -70

echo
echo "=== how mt65xx_lcm_list.c picks by name at runtime ==="
grep -n 'lcm_count\|lcm_driver_list\|lcm_name\|strcmp' "$L/mt65xx_lcm_list.c" | head -20
