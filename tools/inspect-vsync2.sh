#!/usr/bin/env bash
D=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739/dispsys
V=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739/videox
echo "=== DDP_IRQ_BIT definition ==="
grep -rn -A3 'define DDP_IRQ_BIT\|DDP_IRQ_DSI0_EXT_TE\s*=' $D/*.h | head -12
grep -n 'DDP_IRQ_DSI0_EXT_TE\|DDP_IRQ_DBI' $D/*.h | head
echo
echo "=== dpmgr_irq_handler ==="
sed -n '1746,1790p' $D/ddp_manager.c
echo
echo "=== rest of primary_display_wait_for_vsync ==="
sed -n '4030,4075p' $V/primary_display.c
echo
echo "=== DBI interrupt bits in ddp_dbi.c ==="
grep -n -i 'int_en\|INT_ENABLE\|int_sta\|INT_STATUS\|te_\|_TE\|frame_done\|FRAME_DONE\|irq' $D/ddp_dbi.c | head -40
echo
echo "=== how is the LCM type known in primary_display ==="
grep -n 'is_video_mode\|LCM_TYPE_DBI\|lcm_param->type\|params->type' $V/primary_display.c | head -15
