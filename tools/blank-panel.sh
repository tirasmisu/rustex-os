#!/system/bin/sh
# Blank the panel and quiet the radios, which are the drains left once the boot
# storm has settled (CPU measured 268% idle while still net -465 mA).
#
# Needs root: brightness and governor are root-only in this SELinux policy.

echo "id=$(id -u)"

echo 0 > /sys/class/leds/lcd-backlight/brightness 2>/dev/null
echo "backlight=$(cat /sys/class/leds/lcd-backlight/brightness 2>/dev/null)"

# LED triggers left on by the boot animation keep a timer alive.
echo none > /sys/class/leds/lcd-backlight/trigger 2>/dev/null

for g in /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor \
         /sys/devices/system/cpu/cpu1/cpufreq/scaling_governor \
         /sys/devices/system/cpu/cpu2/cpufreq/scaling_governor \
         /sys/devices/system/cpu/cpu3/cpufreq/scaling_governor; do
    echo powersave > "$g" 2>/dev/null
done
echo "governor=$(cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor 2>/dev/null)"

echo "--- battery ---"
echo "current_now=$(cat /sys/class/power_supply/battery/current_now 2>/dev/null)"
echo "voltage_now=$(cat /sys/class/power_supply/battery/voltage_now 2>/dev/null)"
echo "capacity=$(cat /sys/class/power_supply/battery/capacity 2>/dev/null)"
echo "usb_online=$(cat /sys/class/power_supply/usb/online 2>/dev/null)"
echo "done"
