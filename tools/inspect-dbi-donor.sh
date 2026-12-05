#!/usr/bin/env bash
# How does a donor SoC (mt6771) wire DBI into the primary display, vs mt6739?
K=/root/vortexos/kernel/astro/drivers/misc/mediatek/video
for soc in mt6771 mt6739; do
    echo "################ $soc ################"
    echo "=== DBI mentions in videox/ ==="
    grep -n 'DBI' $K/$soc/videox/*.c 2>/dev/null | grep -v '^\s*//' | head -60
    echo
    echo "=== DBI mentions in dispsys/ (excluding ddp_dbi.c, ddp_reg_dbi.h) ==="
    grep -n 'DBI' $K/$soc/dispsys/*.c $K/$soc/dispsys/*.h 2>/dev/null \
        | grep -v 'ddp_dbi\.\|ddp_reg_dbi\.h' | head -60
    echo
done
