#!/system/bin/sh
# Hand the panel to our binary, then give it back.
#
# Runs foreground on purpose: when vortex exits, this script restarts the
# compositor, so the phone always comes back to a usable UI even after a crash.
BIN=/data/local/tmp/vortex-fb
LOG=/data/local/tmp/vx.log
chmod 755 $BIN

# The hinge switch is built into the kernel now, so /sys/bus/platform/devices/
# hall/lid is there before this ever runs. The insmod is a leftover from the
# development module: harmless, and it keeps this script working on an older
# boot image.
if [ ! -e /sys/bus/platform/devices/hall/lid ]; then
	insmod /data/local/tmp/vortex_lid.ko 2>/dev/null &&
		echo "hall module loaded (old kernel)"
fi

# The lid was left blanked by a previous run; make sure it is on.
echo 0 > /sys/devices/platform/serial_lcm@0/blank 2>/dev/null

# Keep the screen from timing out while this runs. Not because the OS cannot
# cope with the panel going away, but because a bring-up session that silently
# suspends wastes the whole session - and a bad image hung on exactly this path
# once already.
svc power stayon true >/dev/null 2>&1

echo 200 > /sys/class/leds/lcd-backlight/brightness
setprop ctl.stop surfaceflinger
sleep 2
$BIN > $LOG 2>&1
rc=$?
echo "vortex exited rc=$rc"
svc power stayon false >/dev/null 2>&1
setprop ctl.start surfaceflinger
sleep 1
getprop init.svc.surfaceflinger
cat $LOG
