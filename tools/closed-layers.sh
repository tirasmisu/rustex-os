#!/system/bin/sh
# Inventory of the "closed" layers: what is a binary blob, what is replaceable.
# Read-only.

echo "=== IMS / RIL: running services ==="
ps -A 2>/dev/null | grep -iE "ims|volte|rcs|ril|modem" | awk '{print "  " $9, $1}'

echo
echo "=== IMS stack binaries ==="
for d in /vendor/bin /vendor/lib /vendor/lib64 /system_ext/bin; do
    [ -d "$d" ] || continue
    ls "$d" 2>/dev/null | grep -iE "ims|volte|rcs" | head -14 | sed "s|^|  $d/|"
done

echo
echo "=== RIL libs ==="
for d in /vendor/lib /vendor/lib64; do
    [ -d "$d" ] || continue
    ls "$d" 2>/dev/null | grep -iE "libril|ril\.|mtkril" | head -10 | sed "s|^|  $d/|"
done

echo
echo "=== camera: HAL and ISP blobs ==="
for d in /vendor/lib /vendor/lib64; do
    [ -d "$d" ] || continue
    ls "$d" 2>/dev/null | grep -iE "camera|libcam|isp|dpf|tuning" | head -20 | sed "s|^|  $d/|"
done

echo
echo "=== camera HAL impls registered ==="
if [ -r /vendor/etc/camera ]; then ls /vendor/etc/camera 2>/dev/null | head; fi
grep -o 'android.hardware.camera[^"]*' /vendor/etc/vintf/manifest.xml 2>/dev/null | sort -u | head

echo
echo "=== modem firmware partition ==="
ls -l /dev/block/by-name/md1img /dev/block/by-name/modem 2>/dev/null

echo
echo "=== are these files source or binary? (checked by magic) ==="
for f in /vendor/lib/libcamdrv.so /vendor/lib/librilmtk.so; do
    [ -e "$f" ] && printf '  %s: ' "$f" && head -c 4 "$f" | od -An -tx1 | tr -d '\n' && echo " (7f454c46 = ELF)"
done
