#!/system/bin/sh
# Sample the hinge pin, the main backlight and the lid blank state once a
# second, so a physical open/close can be matched to what the kernel and our
# binary actually did. Bring-up tool: writes to the file named in $1.
OUT=${1:-/data/local/tmp/sample.txt}
: > "$OUT"
i=0
while [ $i -lt 120 ]; do
	i=$((i + 1))
	echo "$(date +%H:%M:%S) lid=$(cat /sys/bus/platform/devices/hall/lid 2>/dev/null) bl=$(cat /sys/class/leds/lcd-backlight/brightness 2>/dev/null) sub=$(cat /sys/bus/platform/devices/serial_lcm@0/blank 2>/dev/null)" >> "$OUT"
	sleep 1
done
