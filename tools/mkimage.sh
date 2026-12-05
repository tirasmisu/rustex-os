#!/usr/bin/env bash
# Package build/ramdisk-v3.cpio into build/boot_A.v<NNN>.img.
#
#   tools/mkimage.sh 156
#
# One script instead of a new one per build: the packaging steps never changed
# between versions, only the version number did, and the accumulated _mk_vNNN.sh
# files were a good way to package a stale ramdisk by editing the wrong copy.
#
# The reference image (v103) supplies the DTB, because the DTB came from the stock
# dump and is not something this build produces.
set -e
REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=/root/vortexos/kernel/out/arch/arm/boot/zImage
RD=$REPO/build/ramdisk-v3.cpio
REF=$REPO/build/boot_A.v103.img

V=${1:?usage: mkimage.sh <version number, e.g. 156>}
OUT=$REPO/build/boot_A.v$V.img
WORK=/tmp/mkimg-$V

[ -f "$KERNEL" ] || { echo "missing $KERNEL; run tools/kbuild.sh zImage" >&2; exit 1; }
[ -f "$RD" ] || { echo "missing $RD; run tools/build-ramdisk.sh" >&2; exit 1; }
[ -f "$REF" ] || { echo "missing $REF" >&2; exit 1; }

rm -rf "$WORK" && mkdir -p "$WORK/boot"
python3 "$MK/unpack_bootimg.py" --boot_img "$REF" --out "$WORK/boot" >/dev/null

python3 "$MK/mkbootimg.py" \
	--kernel "$KERNEL" \
	--ramdisk "$RD" \
	--dtb "$WORK/boot/dtb" \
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

# boot_a is a fixed 24 MiB slot; short images are padded, and mkbootimg does not do
# it, so an unpadded image relies on the flasher to fill the tail.
python3 - "$OUT" <<'PY'
import sys
p = sys.argv[1]
d = open(p, 'rb').read()
want = 25165824
if len(d) < want:
    d += b'\0' * (want - len(d))
    open(p, 'wb').write(d)
print("padded to", len(d))
PY

echo "== $OUT"
md5sum "$OUT"
