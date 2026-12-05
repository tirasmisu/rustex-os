#!/usr/bin/env bash
# What pulls in the two drivers that reference the absent aeon globals?
set -u
K=/root/vortexos/kernel/astro
O=/root/vortexos/kernel/out

echo "=== reachable touchscreen/charger configs that are ON ==="
grep -E '^CONFIG_(TOUCHSCREEN_MTK|MTK_TOUCH|TOUCHSCREEN_GT|MTK_CHG|MTK_CHARGER|MTK_SWITCH_CHARGER|MTK_PD|MTK_PUMP_EXPRESS|MTK_CHG_TYPE)' "$O/.config" | head -20

echo
echo "=== mtk_tpd use site ==="
sed -n '545,565p' "$K/drivers/input/touchscreen/mediatek/mtk_tpd.c"

echo
echo "=== charger use site ==="
sed -n '265,285p' "$K/drivers/power/supply/mediatek/charger/mtk_chg_type_det.c"

echo
echo "=== net_speed_monitor include of math64? ==="
grep -n 'math64\|div_u64\|#include' "$K/drivers/misc/mediatek/eccci/hif/net_speed_monitor.c" | head -12
