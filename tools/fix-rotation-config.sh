#!/usr/bin/env bash
# Match the shipped kernel: no hardware 180-degree flip, real panel size.
set -e
K=/root/vortexos/kernel/astro
C=/root/vortexos/kernel/out/.config.base
$K/scripts/config --file $C \
    --disable MTK_LCM_PHYSICAL_ROTATION_HW \
    --set-str LCM_WIDTH 240 \
    --set-str LCM_HEIGHT 320
grep -n 'ROTATION\|LCM_WIDTH\|LCM_HEIGHT' $C
mkdir -p /mnt/c/Users/edu09/Documents/VortexOS/kernel-patches/config
cp $C /mnt/c/Users/edu09/Documents/VortexOS/kernel-patches/config/vortexos.config
