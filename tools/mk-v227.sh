#!/usr/bin/env bash
# v227: v222 exactly, except init publishes stock's by-name partition tree at
# the path the MTK vendor daemons actually resolve.
#
# The defect (read off the handset's own logd, not inferred):
#   [SYSENV]read_env_area():144, open /dev/block/platform/bootdevice/
#           by-name/para fail: No such file or directory
#   (1):get md_type (null)
#   (1):md_img_exist 0 0 0 0
#   (1):trigger modem to run! 0 1
#
# ccci_mdinit resolves both ida inputs through get_partition_path(), which
# builds exactly /dev/block/platform/bootdevice/by-name/<name>. This init had
# only ever created /dev/block/by-name/, so the daemon had no md_type (it comes
# from /para) and no firmware (md1img_a is mmcblk0p19). It then triggered a
# modem with no image, which is why:
#   /sys/kernel/ccci/boot      -> md1:0   (0 INVALID, 4 READY)
#   md_en                      -> E-D-D-D-D  (MD1 is enabled, so not a DTB issue)
#   /dev/radio                 -> empty
#   mux -> "wait for modem boot up" ... "modem already exception, exit"
#
# So the entire cellular stack was unreachable because one directory was
# missing. md1:0 is earlier than any mux/rild/IMS failure we had been chasing.
#
# Also carried: `dmesg [text]`, which reads the WHOLE printk ring filtered
# (dump_kmsg reads 3 KB, i.e. the tail, so the driver's one-shot probe verdict
# was gone by the time anyone could ask), and a boot-time capture of it to
# /tmp/md-boot.log.
#
# Kernel and DTB are v222's, byte for byte, and the display binary is untouched.
set -e

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v196.img
DTB=$REPO/build/dtb.v221.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v227.img

for f in "$KERNEL" "$DTB" "$RD"; do
	[ -f "$f" ] || { echo "missing $f" >&2; exit 1; }
done

k=$(md5sum "$KERNEL" | cut -d' ' -f1)
echo "kernel: $k $(stat -c%s "$KERNEL") bytes"
if [ "$k" != "4e791a833d1539de93113f0424b5f524" ]; then
	echo "UNEXPECTED kernel (want 4e791a83...)" >&2
	exit 1
fi

d=$(md5sum "$DTB" | cut -d' ' -f1)
echo "dtb   : $d $(stat -c%s "$DTB") bytes"
if ! grep -aq 'reserve-memory-ccci_md1' "$DTB"; then
	echo "DTB has no ccci reserved-memory node -- the modem will not probe" >&2
	exit 1
fi
# v221's charging fix must survive this build.
if grep -aq 'LinearCharging' "$DTB"; then
	echo "regression: DTB says LinearCharging again, charging would die" >&2
	exit 1
fi
if ! grep -aq 'SwitchCharging' "$DTB"; then
	echo "DTB lost its algorithm_name" >&2
	exit 1
fi

FRESH=$REPO/os/target/armv7-unknown-linux-gnueabihf/release/vortex-init
FRESHFB=$REPO/os/target/armv7-unknown-linux-gnueabihf/release/vortex-fb
CHK=$(mktemp -d)
( cd "$CHK" && cpio -idm --quiet < "$RD" ) || { echo "ramdisk will not extract" >&2; rm -rf "$CHK"; exit 1; }
cmp -s "$CHK/init" "$FRESH" || { echo "STALE RAMDISK: init differs" >&2; rm -rf "$CHK"; exit 1; }
cmp -s "$CHK/vortex" "$FRESHFB" || { echo "STALE RAMDISK: vortex differs" >&2; rm -rf "$CHK"; exit 1; }

# The guarantee the user asked for: the display binary did not change.
WANT_FB=f514945adeb2622c7135d82876236d8d
got=$(md5sum "$CHK/vortex" | cut -d' ' -f1)
echo "display: /vortex $got"
if [ "$got" != "$WANT_FB" ]; then
	echo "DISPLAY CHANGED: /vortex is $got, want $WANT_FB" >&2
	rm -rf "$CHK"
	exit 1
fi
rm -rf "$CHK"
echo "ramdisk: carries the current init ($(stat -c%s "$FRESH") bytes)"

# The fix must actually be in the shipped binary, not just in the source.
if ! grep -aq 'platform/bootdevice' "$FRESH"; then
	echo "the init in the ramdisk has no platform/bootdevice path -- the modem fix is not in it" >&2
	exit 1
fi

python3 "$MK/mkbootimg.py" \
	--kernel "$KERNEL" \
	--ramdisk "$RD" \
	--dtb "$DTB" \
	--header_version 2 \
	--os_version 11.0.0 --os_patch_level 2022-12 \
	--cmdline "bootopt=64S3,32S1,32S1 buildvariant=userdebug" \
	--base 0x40000000 \
	--kernel_offset 0x00008000 \
	--ramdisk_offset 0x05000000 \
	--tags_offset 0x04000000 \
	--dtb_offset 0x04000000 \
	--pagesize 2048 \
	--output "$OUT"

echo "== $OUT"
python3 - "$OUT" <<'PY'
import sys
p = sys.argv[1]
d = open(p, 'rb').read()
want = 25165824          # the size v218-v222 flashed successfully
if len(d) < want:
    d += b'\0' * (want - len(d))
    open(p, 'wb').write(d)
    print("padded to", len(d), "bytes")
PY
md5sum "$OUT"
stat -c%s "$OUT"
