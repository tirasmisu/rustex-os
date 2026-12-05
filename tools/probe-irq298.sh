#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro/drivers/misc/mediatek/video
echo "########## the literal 298 anywhere in the display driver ##########"
grep -rn '\b298\b' $K/ | head -20

echo
echo "########## every registered module irq ##########"
grep -rn 'request_irq\|request_threaded_irq' $K/mt6739/dispsys/ddp_irq.c | head
echo "--- irq table ---"
grep -n -A60 'DISP_MODULE_CONFIG,' $K/mt6739/dispsys/ddp_info.c | grep -E 'mediatek,|^\s*[0-9]+-\s+[0-9]+,' | head -40

echo
echo "########## live DT interrupts > 0x100 ##########"
grep -n 'interrupts = <0x00 0x1' /tmp/live.dts | head -20
