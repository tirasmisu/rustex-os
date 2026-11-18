#!/system/bin/sh
# Load the hall module and show what it reads. Captures /dev/kmsg live because
# the fpsgo warning flood evicts messages from the ring within a second.
LOG=/data/local/tmp/lid-kmsg.log
D=/sys/bus/platform/devices/hall

rmmod vortex_lid 2>/dev/null
sleep 1
rm -f "$LOG"
cat /dev/kmsg > "$LOG" &
CAT=$!
sleep 0.3
insmod /data/local/tmp/vortex_lid.ko
echo "insmod rc=$?"
sleep 1
kill $CAT 2>/dev/null

echo
echo "== driver said"
grep -i vortex_lid "$LOG" | grep -v 'Modules linked in'
echo
echo "== lid"
cat "$D/lid" 2>&1
echo
echo "== banks"
cat "$D/banks" 2>&1
echo
echo "== display DBG (DO readbacks: dc hi, dc lo, base addr)"
cat /sys/devices/platform/serial_lcm@0/dbg 2>&1
