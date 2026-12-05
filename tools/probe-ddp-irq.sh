#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro
echo "########## DBI entry in ddp_info ##########"
grep -n 'dbi0' $K/drivers/misc/mediatek/video/mt6739/dispsys/ddp_info.c

echo
echo "########## live DT nodes with SPI 266 / 298 ##########"
grep -n -B6 'GIC_SPI 266\|GIC_SPI 298\|0x01 0x0a\|0x01 0x2a' /tmp/live.dts | head -40

echo
echo "########## ddp_irq: who prints invalid irq ##########"
grep -rn 'invalid irq' $K/drivers/misc/mediatek/video/ | head
grep -rn 'invalid irq' $K/drivers/misc/mediatek/video/mt6739/dispsys/ddp_irq.c
sed -n '1,80p' $K/drivers/misc/mediatek/video/mt6739/dispsys/ddp_irq.c
