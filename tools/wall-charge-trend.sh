#!/system/bin/sh
# Quiet the phone down and watch whether the gauge ever crosses positive.
#
# Deliberately does NOT touch /sys/class/graphics/fb0/blank: writing 4 there
# reboots this kernel (measured 2026-11-18), which loses the window we are
# measuring in.
#
# One sample is meaningless on this gauge -- it swings by hundreds of mA -- so
# this prints a trend and the caller judges the direction, not a single number.

sample() {
    C=$(cat /sys/class/power_supply/battery/current_now 2>/dev/null)
    V=$(cat /sys/class/power_supply/battery/voltage_now 2>/dev/null)
    A=$(cat /sys/class/power_supply/battery/current_avg 2>/dev/null)
    echo "[$1] I=$C avg=$A V=$V"
}

echo "=== baseline (wall, booted) ==="
sample base

# Radios are the cheapest large load and need no root.
settings put global airplane_mode_on 1 2>/dev/null
am broadcast -a android.intent.action.AIRPLANE_MODE --ez state true >/dev/null 2>&1
svc wifi disable 2>/dev/null
svc bluetooth disable 2>/dev/null

# Backlight: root-only. Try, and report whether it took.
if [ "$(id -u)" = "0" ]; then
    echo 0 > /sys/class/leds/lcd-backlight/brightness 2>/dev/null
fi
echo "backlight=$(cat /sys/class/leds/lcd-backlight/brightness 2>/dev/null)"

# Stop the boot animation if it is still spinning; it never retires a frame on
# this panel path. adbd is native and survives this, which zygote does not.
setprop ctl.stop bootanim 2>/dev/null

sleep 25
echo "=== after radios/backlight off ==="
sample quiet

i=0
while [ $i -lt 6 ]; do
    sleep 15
    sample "t+$((25 + i*15))s"
    i=$((i+1))
done
echo "done"
