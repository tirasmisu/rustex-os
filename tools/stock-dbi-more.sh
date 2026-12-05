#!/system/bin/sh
# Stock kernel: remaining DBI registers + which DBI interrupt bits fire.
F=/sys/kernel/debug/dispsys
DBI=0xe8624
rd() {
    off=$(($2))
    while [ $off -le $(($3)) ]; do
        echo "regr:$(printf '%s%03x' $1 $off)" > $F
        v=$(cat $F | sed -n 's/.*= \(0x[0-9A-Fa-f]*\).*/\1/p' | tail -1)
        [ "$v" != "0x00000000" ] && printf 'dbi+0x%03x %s\n' $off $v
        off=$((off + 4))
    done
}
rd $DBI 0x200 0x3fc
rd $DBI 0xe00 0xe4c
rd $DBI 0xf00 0xfbc

echo "--- dbi0 irq rate (5 s, screen idle) ---"
a=$(awk '/dbi0/{print $2}' /proc/interrupts); sleep 5
b=$(awk '/dbi0/{print $2}' /proc/interrupts); echo "dbi0: $(( (b - a) / 5 ))/s"

echo "--- irq_log for 1 s ---"
dmesg -c > /dev/null
echo irq_log:1 > $F; sleep 1; echo irq_log:0 > $F
dmesg | grep -i 'dbi' | head -20
dmesg | grep -ic 'irq_status'
