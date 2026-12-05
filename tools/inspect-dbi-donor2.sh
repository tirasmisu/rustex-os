#!/usr/bin/env bash
K=/root/vortexos/kernel/astro/drivers/misc/mediatek/video
A=$K/mt6771; B=$K/mt6739
show() { echo "----- $1:$2-$3 -----"; sed -n "$2,$3p" "$1"; }

echo "######## mutex module table + SOF selection ########"
show $A/dispsys/ddp_mutex.c 20 140
echo
show $B/dispsys/ddp_mutex.c 20 150
echo
echo "######## mt6771 primary_display: dst module, format, vsync map ########"
show $A/videox/primary_display.c 1325 1350
show $A/videox/primary_display.c 4760 4800
show $A/videox/primary_display.c 5950 5975
echo
echo "######## mt6739 primary_display: same places ########"
grep -n 'DDP_IRQ_DSI0_EXT_TE\|dpmgr_map_event_to_irq\|LCM_DSI_FORMAT_RGB\|lcm_param->dsi.data_format' $B/videox/primary_display.c | head
echo
echo "######## ddp_manager.c:100-130 both ########"
show $A/dispsys/ddp_manager.c 95 125
show $B/dispsys/ddp_manager.c 95 130
echo
echo "######## ddp_info.c DBI row both ########"
grep -n -A10 '{DISP_MODULE_DBI,' $A/dispsys/ddp_info.c
grep -n -A10 '{DISP_MODULE_DBI,' $B/dispsys/ddp_info.c
grep -n -B2 -A8 'struct module_reg_info {\|struct module_map_s {' $B/dispsys/ddp_info.h | head -30
echo
echo "######## mt6771 ddp_path.c ~250 ########"
show $A/dispsys/ddp_path.c 240 275
