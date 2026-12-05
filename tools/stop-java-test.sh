#!/system/bin/sh
# Stop Android's Java side and watch what the modem/IMS do without it.
T=/data/local/tmp/ims-at-trace.sh
echo "=== before ($(date +%T))"
sh $T state | head -9
mark=$(date '+%m-%d %H:%M:%S')
setprop ctl.stop zygote
for s in 15 45 90; do
    sleep $((s - ${prev:-0})); prev=$s
    echo; echo "=== +${s}s ($(date +%T))"
    sh $T state | head -9
done
echo; echo "=== modem traffic since stop"
logcat -b radio -d -T "$mark.000" 2>/dev/null | grep -a -E 'AT[<>] ' \
    | sed -e 's/.*\(AT[<>] \)/\1/' -e 's/ (RIL_.*//' | cut -c1-90 | uniq -c | tail -40
echo; echo "=== IMS registration query from the shell, no Java running"
logcat -b radio -d | grep -a -E 'CIREGU?[:=]' | tail -3 | cut -c1-120
