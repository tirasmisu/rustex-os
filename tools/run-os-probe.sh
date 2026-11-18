#!/system/bin/sh
# Hand the panel to our own binary: stop the compositor, run vortex-fb, restore.
BIN=/data/local/tmp/vortex-fb
LOG=/data/local/tmp/vfb.log
chmod 755 $BIN
echo "--- before: surfaceflinger=$(getprop init.svc.surfaceflinger)"
$BIN > $LOG 2>&1 &
PID=$!
sleep 6
cat $LOG
echo "--- our process: $(ps -A -o PID,NAME | grep vortex-fb | tr -s ' ')"
