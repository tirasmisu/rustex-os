#!/usr/bin/env bash
D=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739/dispsys
V=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739/videox
echo "=== primary_display.c 940-1070 (per-interface event mapping) ==="
sed -n '940,1070p' $V/primary_display.c
echo
echo "=== ddp_dbi.c internal irq handler ==="
sed -n '150,200p' $D/ddp_dbi.c
echo
echo "=== DBI_REG_INTERRUPT bitfields ==="
grep -rn -B2 -A14 'struct DBI_REG_INTERRUPT\s*{' $D/ | head -30
echo
echo "=== max irq bit per module ==="
grep -n -A30 'int ddp_get_module_max_irq_bit' $D/*.c | grep -n 'DBI\|DSI0\|default\|return' | head
echo
echo "=== find_handle_by_module + module_path_table fill ==="
grep -n -A12 'find_handle_by_module(enum' $D/ddp_manager.c | head -16
echo
echo "=== DBI in scenario module lists ==="
grep -n 'DISP_MODULE_DBI' $D/ddp_path.c | head
