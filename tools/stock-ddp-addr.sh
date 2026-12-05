#!/system/bin/sh
# Stock kernel: list display engine virtual addresses via the dispsys debugfs.
F=/sys/kernel/debug/dispsys
[ -e $F ] || mount -t debugfs debugfs /sys/kernel/debug 2>/dev/null
ls -l $F /proc/dispsys 2>&1
echo get_module_addr > $F
cat $F
