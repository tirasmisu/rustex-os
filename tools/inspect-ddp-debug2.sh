#!/usr/bin/env bash
D=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739/dispsys
echo "=== ddp_debug.c commands ==="
grep -n 'strncmp(opt, "' $D/ddp_debug.c
echo
echo "=== is_reg_addr_valid ==="
grep -n -A22 'is_reg_addr_valid(unsigned int isVa' $D/*.c | head -30
echo
echo "=== how debugfs write is dispatched ==="
grep -n 'process_dbg_cmd\|process_dbg_opt\|static ssize_t debug_write\|static ssize_t debug_read' $D/ddp_debug.c | head
