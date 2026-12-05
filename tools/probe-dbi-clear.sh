#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739/dispsys
echo "########## DBI_REG base macro ##########"
grep -rn 'define DBI_REG\|DBI_READREG32(\|DBI_OUTREG32(' $K/ddp_dbi.c $K/ddp_dbi.h $K/ddp_reg_dbi.h | head -10

echo
echo "########## INT_STATUS use ##########"
grep -rn 'INT_STATUS' $K/ddp_dbi.c | head -10

echo
echo "########## macro definitions ##########"
grep -rn -A12 'define DBI_OUTREG32' $K/ | head -30

echo
echo "########## how ddp_dbi_trigger clears irq ##########"
grep -n -A30 'int ddp_dbi_trigger' $K/ddp_dbi.c | head -45
