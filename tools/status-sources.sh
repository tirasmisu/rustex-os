#!/system/bin/sh
# What real status data can a program read without Android's Java layer?
echo "=== power supplies"
for d in /sys/class/power_supply/*; do
    echo "-- $d"
    for f in type capacity voltage_now temp status current_now; do
        v=$(cat "$d/$f" 2>/dev/null)
        [ -n "$v" ] && echo "   $f=$v"
    done
done
echo "=== rtc"
head -4 /proc/driver/rtc
echo "=== md channels"
ls /sys/kernel/ccci/md_chn 2>/dev/null | head -5
cat /sys/kernel/ccci/md_en 2>/dev/null
echo "=== net names"
cat /sys/class/net/ccmni0/operstate 2>/dev/null
echo "=== node types available to us"
ls /proc/mtktscpu 2>/dev/null
