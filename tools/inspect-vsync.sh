#!/usr/bin/env bash
# How do display interrupts become DISP_PATH_EVENT_IF_VSYNC, and is DBI wired in?
D=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739/dispsys
V=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739/videox
echo "=== irq -> event map (ddp_manager.c) ==="
grep -n -B2 -A40 'ddp_irq_event_map\|irq_event_map\[' $D/ddp_manager.c | head -90
echo
echo "=== who dispatches module irqs to dpmgr ==="
grep -n 'disp_register_irq_callback\|irq_callback_table\|dpmgr_irq_handler' $D/*.c | head -20
echo
echo "=== tail of disp_irq_handler (callback dispatch) ==="
grep -n -A25 'module = DISP_MODULE_DBI;' $D/ddp_irq.c | head -40
echo
echo "=== DBI references in manager/primary ==="
grep -n 'DBI' $D/ddp_manager.c $V/primary_display.c 2>/dev/null | head -30
echo
echo "=== vsync wait implementation ==="
grep -n -A25 '^int primary_display_wait_for_vsync' $V/primary_display.c | head -45
