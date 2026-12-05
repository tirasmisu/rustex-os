#!/usr/bin/env bash
V=/root/vortexos/kernel/astro/drivers/misc/mediatek/video
echo "=== who issues DDP_DBI_SW_INIT ==="
grep -rn 'DDP_DBI_SW_INIT' $V --include=*.c | grep -v 'case DDP_DBI_SW_INIT\|return "DDP_DBI_SW_INIT"'
echo
echo "=== mt6771 disp_lcm.c around DBI ==="
sed -n '1140,1175p' $V/mt6771/videox/disp_lcm.c
echo
echo "=== mt6739 disp_lcm.c around DBI ==="
sed -n '1125,1160p' $V/mt6739/videox/disp_lcm.c
sed -n '1495,1515p' $V/mt6739/videox/disp_lcm.c
echo
echo "=== mt6739 primary_display IF_VSYNC mapping sites ==="
P=$V/mt6739/videox/primary_display.c
for l in 1885 2035 2105 3495; do echo "--- $l ---"; sed -n "${l},$((l+16))p" $P; done
echo
echo "=== primary_display_wait_for_vsync ==="
grep -n -A40 '^int primary_display_wait_for_vsync' $P | head -55
echo
echo "=== dpmgr_path_get_dst_module_type ==="
grep -n -A20 'dpmgr_path_get_dst_module_type(disp_path_handle' $V/mt6739/dispsys/ddp_manager.c | head -25
