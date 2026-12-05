#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro
echo "===== who registers watchdog_int_handler ====="
grep -rn -B6 -A6 "watchdog_int_handler" $K/drivers/misc/mediatek/pmic/mt6357/v1/mt6357_charger.c

echo
echo "===== kick_wdt callers in the charger framework ====="
grep -rn "kick_wdt" $K/drivers/power/supply/mediatek/ $K/drivers/misc/mediatek/ --include=*.c | grep -v "chg_dev->ops->kick_wdt)" | head -20
