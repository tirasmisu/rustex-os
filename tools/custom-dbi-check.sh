#!/system/bin/sh
# Custom kernel: DBI register state vs stock, display errors, frame activity.
uname -v
F=/sys/kernel/debug/dispsys
[ -e $F ] || F=/proc/dispsys
echo "debug node: $F"
echo get_module_addr > $F
dbi=$(cat $F | sed -n 's/.*module=dbi0, va=0x\([0-9a-f]*\)000,.*/0x\1/p')
mutex=$(cat $F | sed -n 's/.*module=mutex, va=0x\([0-9a-f]*\)000,.*/0x\1/p')
config=$(cat $F | sed -n 's/.*module=config, va=0x\([0-9a-f]*\)000,.*/0x\1/p')
echo "dbi=$dbi mutex=$mutex config=$config"
rd() {
    echo "regr:$(printf '%s%03x' $2 $3)" > $F
    printf '%s+0x%03x %s\n' $1 $(($3)) "$(cat $F | sed -n 's/.*= \(0x[0-9A-Fa-f]*\).*/\1/p' | tail -1)"
}
for o in 0x004 0x010 0x018 0x01c 0x028 0x02c 0x040 0x060 0x064 0x068 0x06c 0x084 0x088 0x0a8; do rd dbi $dbi $o; done
rd mutex $mutex 0x02c; rd mutex $mutex 0x030
rd config $config 0xf20; rd config $config 0xf28
echo "--- clocks ---"
grep -iE 'dbi0_sel|mm_dbi' /sys/kernel/debug/clk/clk_summary 2>/dev/null
echo "--- dbi0 irq rate, idle 3 s ---"
a=$(awk '/dbi0/{print $2}' /proc/interrupts); sleep 3
b=$(awk '/dbi0/{print $2}' /proc/interrupts); echo "dbi0: $(( (b - a) / 3 ))/s"
echo "--- display errors in dmesg ---"
dmesg | grep -iE 'DBI|dst module|cmdq.*(timeout|error)|ddp.*(err|assert)|primary.*fail' | tail -25
