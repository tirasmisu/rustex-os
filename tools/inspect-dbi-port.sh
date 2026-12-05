#!/usr/bin/env bash
# What does the DBI port consist of, and what did we change vs. the base tree?
cd /root/vortexos/kernel/astro || exit 1
D=drivers/misc/mediatek/video/mt6739
echo "=== dbi-related files on disk ==="
find drivers/misc/mediatek -iname '*dbi*' | sort
find drivers/misc/mediatek/lcm -iname '*st7789*' | sort
echo
echo "=== tracked? ==="
for f in $(find drivers/misc/mediatek -iname '*dbi*'); do
    if git ls-files --error-unmatch "$f" >/dev/null 2>&1; then echo "tracked   $f"; else echo "untracked $f"; fi
done
echo
echo "=== content diff (no whitespace/mode noise) ==="
git -c core.fileMode=false diff --ignore-all-space -- \
    $D/dispsys/Makefile $D/dispsys/ddp_info.c $D/dispsys/ddp_info.h \
    $D/dispsys/ddp_reg.h $D/dispsys/ddp_clkmgr.c $D/dispsys/ddp_clkmgr.h \
    drivers/misc/mediatek/lcm/mt65xx_lcm_list.c drivers/misc/mediatek/lcm/mt65xx_lcm_list.h \
    drivers/misc/Makefile
