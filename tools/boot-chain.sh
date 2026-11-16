#!/system/bin/sh
# What do the immutable layers look like here? Read-only.

echo "=== boot chain partitions ==="
ls -l /dev/block/by-name/ 2>/dev/null | grep -iE "preloader|atf|tee|lk|md1|scp|sspm|mcupm|spmfw" | sed 's|/dev/block/by-name/||'

echo
echo "=== is a preloader partition even visible from Android? ==="
for p in preloader preloader_raw; do
    if [ -e "/dev/block/by-name/$p" ]; then
        echo "  $p: present"
    else
        echo "  $p: NOT exposed to Android"
    fi
done

echo
echo "=== secure boot / trust state ==="
getprop | grep -iE "boot\.(verified|flash|hwcrypto|secure)|tee|trustonic|secureboot" | sed 's/^/  /'

echo
echo "=== TEE / trustlets ==="
ps -A 2>/dev/null | grep -iE "tee|trustonic|tz|mcDriver|mtee" | awk '{print "  " $9}'
ls /vendor/bin/ 2>/dev/null | grep -iE "tee|tz|trustonic" | sed 's/^/  bin: /' | head

echo
echo "=== modem: which images, how big ==="
for p in md1img_a md1dsp_a; do
    sz=$(blockdev --getsize64 "/dev/block/by-name/$p" 2>/dev/null)
    echo "  $p: ${sz:-?} bytes"
done

echo
echo "=== does anything verify the modem at runtime? ==="
getprop | grep -iE "modem|md1" | sed 's/^/  /'
