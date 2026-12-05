#!/usr/bin/env bash
L=/root/vortexos/kernel/out/build.log
O=/root/vortexos/kernel/out
ls -l --time-style=+%H:%M:%S $L
for f in dispsys/ddp_dbi.o dispsys/ddp_mutex.o dispsys/ddp_clkmgr.o dispsys/ddp_irq.o videox/primary_display.o; do
    ls -l --time-style=+%H:%M:%S $O/drivers/misc/mediatek/video/mt6739/$f
done
ls -l --time-style=+%H:%M:%S $O/drivers/misc/mediatek/lcm/st7789p3_dbi_4wire/*.o
ls -l --time-style=+%H:%M:%S $O/vmlinux $O/arch/arm/boot/zImage
echo "--- warnings/errors touching our files (both logs) ---"
grep -hE 'warning:|error:' $L /mnt/c/Users/edu09/Documents/VortexOS/build/kbuild.log 2>/dev/null \
    | grep -E 'ddp_dbi|primary_display|ddp_mutex|ddp_clkmgr|ddp_irq|ddp_manager|st7789' | sort -u | head -20
echo "--- symbols ---"
nm $O/vmlinux 2>/dev/null | grep -E ' ddp_dbi_trigger$| ddp_dbi_build_cmdq$| _get_dst_module_by_lcm$'
