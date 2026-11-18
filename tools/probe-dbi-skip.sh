#!/usr/bin/env bash
D=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739/dispsys
echo "=== dbi functions"
grep -n "^static\|^void\|^int" $D/ddp_dbi.c | head -40
echo "=== roi"
grep -n roi $D/ddp_dbi.c | head -25
echo "=== transfer/trigger"
grep -n "transfer\|trigger\|kick" $D/ddp_dbi.c | head -25
