#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro
echo "===== CHRWDT IRQ string ====="
grep -rn "CHRWDT IRQ\|chr_wdt\|chr_wdt_irq" $K/drivers --include=*.c --include=*.h | head -20

echo
echo "===== charger watchdog API ====="
grep -rn "chr_wdt_reset\|chr_wdt_init\|charger_wdt" $K/drivers/power $K/drivers/misc/mediatek --include=*.c --include=*.h | head -25

echo
echo "===== pmic irq register dump source ====="
grep -rn "Reg\[0x%x\]=0x%x,name=" $K/drivers --include=*.c | head
