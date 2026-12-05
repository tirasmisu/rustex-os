#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro/drivers/misc/mediatek
echo "########## who registers ddp_irq_handler ##########"
grep -rn 'ddp_irq_handler' $K/video/mt6739/ | head
echo
grep -rn -B6 -A10 'request_irq(' $K/video/mt6739/*.c $K/video/mt6739/dispsys/*.c 2>/dev/null | head -40
echo
echo "########## mt6739 module irq numbers ##########"
grep -n -A8 '^\s*{DISP_MODULE' $K/video/mt6739/dispsys/ddp_info.c | grep -E '\{DISP_MODULE|^\s*[0-9]+-\s+(0x[0-9a-f]+|[0-9]+),' | paste - - | head -30
