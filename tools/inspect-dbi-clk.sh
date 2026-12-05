#!/usr/bin/env bash
K=/root/vortexos/kernel/astro/drivers/misc/mediatek
D=$K/video/mt6739/dispsys
echo "=== ddp_clkmgr.h enum ==="
awk '/enum DDP_CLK_ID/,/};/' $D/ddp_clkmgr.h
echo "=== ddp_clks[] names ==="
grep -n '{NULL, "' $D/ddp_clkmgr.c
echo "=== dts clock-names for dispsys ==="
grep -n 'univpll3_d2\|univpll2_d4\|dbi0_sel\|mm_dbi' /root/vortexos/kernel/astro/arch/arm/boot/dts/mt6739.dts* 2>/dev/null | head
echo "=== LCM enums ==="
H=$K/lcm/inc/lcm_drv.h
grep -n 'LCM_DBI_TE_MODE_\|LCM_POLARITY_RISING\|LCM_POLARITY_FALLING\|LCM_COLOR_ORDER_RGB\|LCM_COLOR_ORDER_BGR' $H
echo "=== DISP_REG_CMDQ_POLLING / DISP_REG_SET ==="
sed -n '200,250p' $D/ddp_reg.h
