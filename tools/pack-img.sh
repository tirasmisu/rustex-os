#!/usr/bin/env bash
# Pack a flashable boot image from a known-good kernel+dtb plus the ramdisk we
# just built. Usage: tools/pack-img.sh [out-name] [ref-image]
#
# The reference is a file in the repo, not /tmp: WSL restarts clear /tmp, and an
# earlier version of this script failed with "can't open /tmp/v14/kernel" the
# second time it ran. Everything this needs now survives a reboot.
set -e
REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
OUT=${1:-boot_A.v16.img}
REF=${2:-$REPO/build/boot_A.v14.trim.img}
WORK=/tmp/pack_parts

cd "$REPO"

[ -f build/ramdisk-v3.cpio ] || { echo "no ramdisk; run tools/build-ramdisk.sh" >&2; exit 1; }
[ -f "$REF" ] || { echo "no reference $REF" >&2; exit 1; }

rm -rf "$WORK" && mkdir -p "$WORK"
python3 "$MK/unpack_bootimg.py" --boot_img "$REF" --out "$WORK" >/dev/null

python3 "$MK/mkbootimg.py" \
	--kernel "$WORK/kernel" \
	--ramdisk build/ramdisk-v3.cpio \
	--dtb "$WORK/dtb" \
	--header_version 2 \
	--os_version 11.0.0 --os_patch_level 2022-12 \
	--cmdline "bootopt=64S3,32S1,32S1 buildvariant=userdebug" \
	--base 0x40000000 \
	--kernel_offset 0x00008000 \
	--ramdisk_offset 0x05000000 \
	--tags_offset 0x04000000 \
	--dtb_offset 0x04000000 \
	--pagesize 2048 \
	--output "build/$OUT"

cp "build/$OUT" "build/${OUT%.img}.trim.img"

# Prove the payload is the one just built, not a stale copy. A stale ramdisk
# silently shipped for several builds once and cost a whole debugging session.
EXT=/tmp/pack_check
rm -rf "$EXT" && mkdir -p "$EXT"
python3 "$MK/unpack_bootimg.py" --boot_img "build/$OUT" --out "$EXT" >/dev/null
if ! cmp -s "$EXT/ramdisk" build/ramdisk-v3.cpio; then
	echo "ramdisk in image does not match build/ramdisk-v3.cpio" >&2
	exit 1
fi
rm -rf "$EXT"
ls -l "build/$OUT"
