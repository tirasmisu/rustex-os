#!/system/bin/sh
# Kill the boot-time drain so the phone can net-charge.
#
# bootanim is still running with sys.boot_completed=1: the animation only exits
# once SurfaceFlinger retires a Home frame, and on this panel path it never does.
# So the "stuck boot screen" is the boot animation, not a hung kernel.

echo "boot_completed=$(getprop sys.boot_completed)"
echo "bootanim=$(getprop init.svc.bootanim)"
echo "surfaceflinger=$(getprop init.svc.surfaceflinger)"

# Backlight is the single largest load. Blank it first.
echo 0 > /sys/class/leds/lcd-backlight/brightness 2>/dev/null
echo "backlight=$(cat /sys/class/leds/lcd-backlight/brightness 2>/dev/null)"

# Retire the animation so it stops compositing frames.
setprop ctl.stop bootanim 2>/dev/null
sleep 1
echo "bootanim_after=$(getprop init.svc.bootanim)"

# Park the CPU governor low; the post-boot storm is what out-runs the charger.
for g in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do
    echo powersave > "$g" 2>/dev/null
done
echo "governor=$(cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor 2>/dev/null)"

echo "--- battery ---"
for f in current_now voltage_now capacity; do
    echo "$f=$(cat /sys/class/power_supply/battery/$f 2>/dev/null)"
done
echo "usb_online=$(cat /sys/class/power_supply/usb/online 2>/dev/null)"
echo "done"
