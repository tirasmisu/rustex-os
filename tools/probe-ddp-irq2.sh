#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro
dtc -I dtb -O dts /mnt/c/Users/edu09/Documents/VortexOS/device-dump/fdt-live.bin 2>/dev/null > /tmp/live.dts

echo "########## dbi node in live DT ##########"
grep -n -A12 'mediatek,dbi0' /tmp/live.dts | head -25

echo
echo "########## ddp_info DBI table entry ##########"
sed -n '335,360p' $K/drivers/misc/mediatek/video/mt6739/dispsys/ddp_info.c

echo
echo "########## irq dispatcher ##########"
sed -n '450,505p' $K/drivers/misc/mediatek/video/mt6739/dispsys/ddp_irq.c
