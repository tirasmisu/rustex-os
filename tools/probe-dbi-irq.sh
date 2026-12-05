#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739/dispsys
echo "########## handler prologue + DSI branch (reference) ##########"
sed -n '330,420p' $K/ddp_irq.c

echo
echo "########## DBI irq registers ##########"
grep -n 'INTSTA\|INTEN' $K/ddp_reg_dbi.h | head -20
grep -n 'INTSTA\|INTEN\|irq' $K/ddp_dbi.h | head -20

echo
echo "########## ddp_dbi.c irq-related code ##########"
grep -n -i 'irq\|intsta\|inten' $K/ddp_dbi.c | head -30
