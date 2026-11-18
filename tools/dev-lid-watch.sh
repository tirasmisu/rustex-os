#!/system/bin/sh
# Sample the hall pin for a while and print only the transitions, so the
# polarity can be read off a physical open/close without watching a console.
D=/sys/bus/platform/devices/hall/lid
N=${1:-250}
i=0
prev=-1
start=$(date +%s%3N 2>/dev/null)
while [ $i -lt $N ]; do
	v=$(cat "$D" 2>/dev/null)
	if [ "$v" != "$prev" ]; then
		now=$(date +%s%3N 2>/dev/null)
		printf '%6d ms  lid=%s\n' $((now - start)) "$v"
		prev=$v
	fi
	i=$((i + 1))
	sleep 0.1
done
