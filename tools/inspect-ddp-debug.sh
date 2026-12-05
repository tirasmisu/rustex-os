#!/usr/bin/env bash
D=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739/dispsys
echo "=== debugfs register commands (ddp_debug.c) ==="
grep -n '"regr\|"regw\|strncmp(opt, "reg\|debugfs_create_file\|"dispsys"' $D/ddp_debug.c | head -20
grep -n -A12 'strncmp(opt, "regr:"' $D/ddp_debug.c | head -30
echo
echo "=== module physical bases (ddp_info.c) ==="
grep -n -B1 -A3 '"mediatek,mmsys_config"\|"mediatek,disp_mutex\|"mediatek,disp_rdma0"\|"mediatek,dbi0"\|"mediatek,dsi0"' $D/ddp_info.c | head -40
echo
echo "=== mutex register layout ==="
grep -n 'DISP_REG_CONFIG_MUTEX_MOD0\|DISP_REG_CONFIG_MUTEX_SOF\|DISP_REG_CONFIG_MUTEX_EN\|define DISP_REG_CONFIG_MUTEX(\|DISP_REG_CONFIG_MUTEX_INTEN\b' $D/*.h | head
echo
echo "=== mmsys routing registers ==="
grep -n 'RDMA0_SOUT_SEL_IN\|DBI_SEL_IN\|DSI0_SEL_IN\|UFOE_SEL_IN\|UFOE_MOUT_EN\|DITHER_MOUT_EN\|OVL0_MOUT_EN\|COLOR_SEL_IN\|WDMA0_SEL_IN' $D/ddp_reg_mmsys.h
echo
echo "=== SOF values ==="
grep -rn 'SOF_VAL_MUTEX0_SOF' $D/*.h | head
