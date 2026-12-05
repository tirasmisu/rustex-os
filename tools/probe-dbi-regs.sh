#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739/dispsys
echo "########## DBI_REG_INTERRUPT layout ##########"
grep -rn -B4 -A20 'struct DBI_REG_INTERRUPT' $K/ddp_reg_dbi.h | head -40

echo
echo "########## DBI_REG accessor macros ##########"
grep -n 'define DBI_OUTREG32\|define DBI_READREG32\|define DBI_REG\b\|define DBI_OUTREGBIT' $K/ddp_dbi.h

echo
echo "########## DBI outreg implementations ##########"
grep -n -A8 'void DBI_OUTREG32\|void DBI_READREG32' $K/ddp_dbi.c | head -30

echo
echo "########## ddp_dbi.h prototypes tail ##########"
tail -40 $K/ddp_dbi.h
