#!/usr/bin/env bash
K=/root/vortexos/kernel/astro/drivers/misc/mediatek
V=$K/video/mt6739
echo "=== our panel driver get_params ==="
awk '/static void lcm_get_params/,/^}/' $K/lcm/st7789p3_dbi_4wire/st7789p3_dbi_4wire.c
echo
echo "=== LCM_DBI_PARAMS / serial params / enums (lcm_drv.h) ==="
H=$(find $K/video/include $K/lcm/inc $K/include -name lcm_drv.h 2>/dev/null | head -1); echo "$H"
grep -n -B2 -A40 '^struct LCM_DBI_SERIAL_PARAMS\|^struct LCM_DBI_PARAMS {' $H | head -110
grep -n 'LCM_DBI_C_2DATA_PIN\|LCM_DBI_C_1DATA_PIN\|LCM_DBI_C_3WIRE\|LCM_DBI_C_4WIRE\|LCM_DBI_DATA_WIDTH_8BITS\b' $H
echo
echo "=== dpmgr_path_trigger ==="
grep -n -A45 '^int dpmgr_path_trigger' $V/dispsys/ddp_manager.c | head -60
echo
echo "=== DISP_REG_CMDQ_POLLING ==="
grep -rn 'define DISP_REG_CMDQ_POLLING' -A3 $V/dispsys/*.h | head
echo
echo "=== DDP_IRQ_DSI0_EXT_TE definition ==="
grep -n 'DDP_IRQ_DSI0_EXT_TE\|DDP_IRQ_RDMA0_DONE\b' $V/dispsys/*.h | head
