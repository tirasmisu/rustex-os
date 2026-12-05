#!/usr/bin/env bash
# Routing tables and scenario lists for DBI in the MT6739 display path.
D=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739/dispsys
V=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739/videox
echo "=== ddp_path.c 1-260 ==="
sed -n '1,260p' $D/ddp_path.c
