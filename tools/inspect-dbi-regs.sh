#!/usr/bin/env bash
D=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739/dispsys
ls -l $D/ddp_reg_dbi.h $D/ddp_dbi.c $D/ddp_dbi.h 2>&1
echo "=== struct names in ddp_reg_dbi.h ==="
grep -n '^struct\|^typedef\|^}' $D/ddp_reg_dbi.h | head -80
echo "=== main register struct (fields with offsets) ==="
awk '/^struct DBI_REGS|^struct DISP_DBI_REGS|REGS \{/{p=1} p{print NR": "$0} /^\};/{if(p){exit}}' $D/ddp_reg_dbi.h | head -150
