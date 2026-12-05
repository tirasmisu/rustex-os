#!/usr/bin/env bash
# Where does 180-degree panel rotation come from? Compare configs and code.
K=/root/vortexos/kernel/astro
echo "=== ours (.config.base) ==="
grep -n 'ROTATION\|LCM_WIDTH\|LCM_HEIGHT' /root/vortexos/kernel/out/.config.base
echo "=== stock (/proc/config.gz dump) ==="
S=$(ls /mnt/c/Users/edu09/Documents/VortexOS/device-dump/*config* 2>/dev/null | head -3); echo "$S"
for f in $S; do
    case $f in *.gz) zcat $f ;; *) cat $f ;; esac | grep -n 'ROTATION\|LCM_WIDTH\|LCM_HEIGHT'
done
echo "=== code using the rotation options (mt6739 video) ==="
grep -rn 'LCM_PHYSICAL_ROTATION\|PHYSICAL_ROTATION_HW' $K/drivers/misc/mediatek/video/mt6739 $K/drivers/misc/mediatek/video/common 2>/dev/null | head -30
