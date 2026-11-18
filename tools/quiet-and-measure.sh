#!/system/bin/sh
# Find what actually draws, now that backlight=0 and the CPU is in powersave.
#
# Backlight alone did not help, so the remaining suspects are the panel's own DSI
# power (the LCM stays powered even with the LED off), the radios, and the fuel
# gauge's own notion of current. Each is cut in turn and the current is sampled
# after it has had time to settle, because a single reading on this gauge is noisy.

sample() {
    echo "  [$1] I=$(cat /sys/class/power_supply/battery/current_now 2>/dev/null)" \
         "V=$(cat /sys/class/power_supply/battery/voltage_now 2>/dev/null)" \
         "cap=$(cat /sys/class/power_supply/battery/capacity 2>/dev/null)"
}

echo "=== baseline ==="
sample base

# Radios: an unregistered modem hunting for service can pull hundreds of mA.
echo "=== airplane on + wifi/bt off ==="
settings put global airplane_mode_on 1 2>/dev/null
svc wifi disable 2>/dev/null
svc bluetooth disable 2>/dev/null
svc data disable 2>/dev/null
am broadcast -a android.intent.action.AIRPLANE_MODE --ez state true >/dev/null 2>&1

sleep 20
sample radio-off

# Panel: blanking the LED is not the same as powering the DSI link down.
echo "=== fb0 blank ==="
echo 4 > /sys/class/graphics/fb0/blank 2>/dev/null
echo "  fb_blank=$(cat /sys/class/graphics/fb0/blank 2>/dev/null)"
sleep 20
sample fb-blanked

# Let it settle, then take a short trend so one noisy sample cannot mislead.
echo "=== trend ==="
i=0
while [ $i -lt 5 ]; do
    sample "t+$((i*10))s"
    sleep 10
    i=$((i+1))
done
echo "done"
