#!/system/bin/sh
# Hand the panel to our binary, then give it back.
#
# Runs foreground on purpose: when vortex exits, this script restarts the
# compositor, so the phone always comes back to a usable UI even after a crash.
BIN=/data/local/tmp/vortex-fb
LOG=/data/local/tmp/vx.log
chmod 755 $BIN
echo 200 > /sys/class/leds/lcd-backlight/brightness
setprop ctl.stop surfaceflinger
sleep 2
$BIN > $LOG 2>&1
rc=$?
echo "vortex exited rc=$rc"
setprop ctl.start surfaceflinger
sleep 1
getprop init.svc.surfaceflinger
cat $LOG
