#!/usr/bin/env bash
V=/root/vortexos/kernel/astro/drivers/misc/mediatek/video
K=$V/mt6739/videox
echo "=== WAIT_OVERLAY_READY handler"
grep -n -A22 "case MTKFB_WAIT_OVERLAY_READY" $K/mtkfb.c
echo
echo "=== FBIO_WAITFORVSYNC anywhere"
grep -rn "FBIO_WAITFORVSYNC" $K $V/include 2>/dev/null | head
echo
echo "=== dbi is_busy / is_idle callers"
grep -rn "ddp_dbi_is_busy\|ddp_dbi_is_idle" $V/mt6739 --include=*.c | head
echo
echo "=== trigger loop: does it wait for DBI idle?"
grep -rn -B3 -A12 "ISR_DONE\|wait_for_completion_timeout" $V/mt6739/dispsys/ddp_dbi.c | head -40
