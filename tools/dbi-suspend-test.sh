#!/system/bin/sh
# Screen off/on on the custom kernel: DBI state and frame flow before and after.
T=/data/local/tmp/custom-dbi-check.sh
dbirq() { awk '/dbi0/{print $2}' /proc/interrupts; }
echo "===== before ====="
sh $T | grep -E '^(dbi|mutex|config)\+|dbi0:'
dmesg -c > /dev/null
input keyevent KEYCODE_SLEEP
sleep 6
echo "===== screen off ====="
dumpsys power | grep -E 'mWakefulness=|Display Power: state='
a=$(dbirq); sleep 3; b=$(dbirq); echo "dbi0 while off: $(( (b - a) / 3 ))/s"
input keyevent KEYCODE_WAKEUP
sleep 4
echo "===== after wake ====="
dumpsys power | grep -E 'mWakefulness=|Display Power: state='
sh $T | grep -E '^(dbi|mutex|config)\+|dbi0:'
input keyevent 20; sleep 1; input keyevent 19
echo "--- suspend/resume dmesg ---"
dmesg | grep -v 'addr valid\|DDP/DEBUG\]i=' | grep -iE 'DBI|primary_display_(suspend|resume)|suspend.*(done|fail)|resume.*(done|fail)|cmdq.*(timeout|error)|ddp.*(err|assert)|lcm' | tail -30
