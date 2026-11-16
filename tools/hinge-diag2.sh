#!/system/bin/sh
# Correlate the lid action with key events and hall state. Read-only.

echo "=== timestamps of POWER (26) key events ==="
logcat -d 2>/dev/null | grep "keyCode: 26," | sed 's/^\(.\{18\}\).*keyCode: 26, repeatCount: \([0-9]*\), down: \([a-z]*\).*/\1  repeat=\2 down=\3/'

echo
echo "=== hall state value distribution ==="
logcat -d 2>/dev/null | grep -o 'mHallState: [0-9]*' | sort | uniq -c

echo
echo "=== hall state transitions (first and last 12) ==="
logcat -d 2>/dev/null | grep 'mHallState' | sed -n '1,12p'
echo "   ..."
logcat -d 2>/dev/null | grep 'mHallState' | tail -12

echo
echo "=== non-1 hall states only ==="
logcat -d 2>/dev/null | grep 'mHallState' | grep -v 'mHallState: 1' | tail -12
