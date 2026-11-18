#!/system/bin/sh
# Boot timeline around the filesystem-mount block, plus per-partition probe timing.
echo "=== bootprof lines between 4s and 24s"
sed -n '1p' /proc/bootprof >/dev/null
awk '{ t=$1+0; if (t>4000 && t<24000) print }' /proc/bootprof
echo "=== mount block markers"
grep -E 'Mount_START|Mount_END|post-fs|vold|fsck|zygote-start|INIT:' /proc/bootprof
echo "=== switch to timer list for the whole file (count)"
grep -c . /proc/bootprof
echo "=== block device queue: rotates/trim support"
for d in /sys/block/mmcblk0/queue /sys/block/mmcblk0; do
    [ -e $d/discard_max_bytes ] && echo "discard_max_bytes=$(cat $d/discard_max_bytes)"
    [ -e $d/queue/rotational ] && echo "rotational=$(cat $d/queue/rotational)"
done
echo "=== f2fs state"
cat /sys/fs/f2fs/*/gc_urgent 2>/dev/null | head -3
grep -E 'userdata' /proc/mounts | cut -c1-200
