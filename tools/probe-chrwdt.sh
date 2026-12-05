#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro
echo "########## CHRWDT strings ##########"
grep -rn 'CHRWDT' $K --include=*.c --include=*.h | head -20

echo
echo "########## charger watchdog symbols ##########"
grep -rn 'charger_wdt\|chrwdt\|CHG_WDT' $K --include=*.c --include=*.h | head -20

echo
echo "########## config: charger drivers ##########"
grep -E 'CONFIG_MTK_CHARGER|CONFIG_CHARGER|CONFIG_MTK_PMIC|CONFIG_MTK_GAUGE|CONFIG_POWER_SUPPLY' /root/vortexos/kernel/out/.config | head -20

echo
echo "########## stock config, same keys ##########"
zcat /mnt/c/Users/edu09/Documents/VortexOS/device-dump/kernel/config-stock.gz | grep -E 'CONFIG_MTK_CHARGER|CONFIG_CHARGER|CONFIG_MTK_PMIC|CONFIG_MTK_GAUGE|CONFIG_POWER_SUPPLY' | head -20
