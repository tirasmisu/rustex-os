#!/system/bin/sh
# Stock kernel: which DBI interrupt source is periodic? Enable one bit of
# INT_ENABLE (DBI+0x004) at a time, count dbi0 interrupts, then restore 0x39.
F=/sys/kernel/debug/dispsys
EN=0xe8624004
for m in 0x01 0x08 0x10 0x20 0x39; do
    echo "regw:$EN,$m" > $F
    a=$(awk '/dbi0/{print $2}' /proc/interrupts); sleep 2
    b=$(awk '/dbi0/{print $2}' /proc/interrupts)
    echo "INT_ENABLE=$m -> $(( (b - a) / 2 ))/s"
done
echo "regw:$EN,0x39" > $F
echo "regr:$EN" > $F; cat $F
