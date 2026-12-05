#!/usr/bin/env bash
# Build the kernel from the base config and copy zImage to build/.
cp /root/vortexos/kernel/out/.config.base /root/vortexos/kernel/out/.config
cd /mnt/c/Users/edu09/Documents/VortexOS
bash tools/kbuild.sh zImage 24 > build/kbuild.log 2>&1
rc=$?
grep -nE 'error:|Error [0-9]' build/kbuild.log | head -30
grep -nE 'warning:' build/kbuild.log \
    | grep -E 'ddp_dbi|primary_display|ddp_mutex|ddp_clkmgr|ddp_irq|st7789' | head -30
tail -5 build/kbuild.log
ls -l build/zImage 2>/dev/null
exit $rc
