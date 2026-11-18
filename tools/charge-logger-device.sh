#!/system/bin/sh
# Background charge logger that runs ON the phone.
#
# The USB link drops constantly (112 preloader transitions in 90 minutes), so a
# logger driven over adb loses most of its samples. This one writes to a file on
# the device and keeps going through every disconnect; we read it whenever a
# window opens.
#
# Voltage is the trustworthy signal here. current_now on this gauge swings by
# hundreds of mA between samples and even flips sign, so it is logged but should
# be read as noise. charge_counter is the fuel gauge's own integrated count and
# is the number that must rise.

OUT=/data/local/tmp/charge-trend.log
: > "$OUT"

i=0
while [ $i -lt 480 ]; do
    C=$(cat /sys/class/power_supply/battery/current_now 2>/dev/null)
    V=$(cat /sys/class/power_supply/battery/voltage_now 2>/dev/null)
    CC=$(cat /sys/class/power_supply/battery/charge_counter 2>/dev/null)
    CP=$(cat /sys/class/power_supply/battery/capacity 2>/dev/null)
    T=$(cat /sys/class/power_supply/battery/temp 2>/dev/null)
    echo "$(date +%H:%M:%S) I=$C V=$V cc=$CC cap=$CP t=$T" >> "$OUT"
    i=$((i+1))
    sleep 20
done
echo "END" >> "$OUT"
