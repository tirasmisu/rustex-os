#!/usr/bin/env bash
V=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739
echo "=== DBI register bitfields ==="
sed -n '20,160p' $V/dispsys/ddp_reg_dbi.h
echo
echo "=== _get_dst_module_by_lcm / ddp_set_dst_module / dpmgr_create_path users ==="
grep -n '_get_dst_module_by_lcm\|ddp_set_dst_module\|dpmgr_create_path\|DDP_SCENARIO_PRIMARY_DISP' $V/videox/primary_display.c | head -30
echo
echo "=== ddp_set_dst_module (ddp_path.c) ==="
grep -n -A40 '^int ddp_set_dst_module' $V/dispsys/ddp_path.c | head -60
echo
echo "=== irq logging in ddp_irq.c ==="
grep -n 'irq_log\|DDPIRQ\|irq_status' $V/dispsys/ddp_irq.c | head -20
