#!/system/bin/sh
# Hinge / lid diagnostic. Read-only: nothing here writes to the device.

echo "=== key events in logcat ==="
for k in 4 19 20 23 24 25 26 56 57 58 77 84; do
    n=$(logcat -d 2>/dev/null | grep -c "keyCode: $k,")
    echo "  keyCode $k : $n"
done

echo
echo "=== power / screen transitions ==="
logcat -d 2>/dev/null | grep -iE "Going to sleep|Waking up|screen_toggled|Display power|mWakefulness" | tail -12

echo
echo "=== hall bootmode ==="
for f in /sys/firmware/devicetree/base/hall/bootmode /sys/firmware/devicetree/base/hall/status; do
    if [ -r "$f" ]; then
        printf '  %s = ' "$f"
        cat "$f" 2>/dev/null | tr -d '\000'
        echo
    fi
done

echo
echo "=== current screen state ==="
dumpsys power 2>/dev/null | grep -m2 -E "mWakefulness=|Display Power"

echo
echo "=== candidate lid-state sysfs nodes ==="
for d in /sys/class/hall /sys/class/lid /sys/class/switch /sys/class/input; do
    [ -e "$d" ] && echo "  exists: $d"
done
find /sys/devices -maxdepth 3 -iname "*hall*" 2>/dev/null | head -10
