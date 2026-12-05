#!/usr/bin/env bash
# Pack a boot image from the freshly built kernel in out/ plus our ramdisk.
#
# Different from pack-img.sh, which reuses a reference image's kernel: this one
# takes the kernel that tools/kbuild.sh just produced, so a config change
# actually reaches the phone. The DTB still comes from the reference, because the
# DT is board data and not something we are changing.
set -e
REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=/root/vortexos/kernel/out/arch/arm/boot/zImage
OUT=${1:-boot_A.v18.img}
REF=${2:-$REPO/build/boot_A.v14.trim.img}
WORK=/tmp/newk_parts

cd "$REPO"
[ -f "$KERNEL" ] || { echo "no kernel at $KERNEL; run tools/kbuild.sh zImage" >&2; exit 1; }
[ -f build/ramdisk-v3.cpio ] || { echo "no ramdisk" >&2; exit 1; }

rm -rf "$WORK" && mkdir -p "$WORK"
python3 "$MK/unpack_bootimg.py" --boot_img "$REF" --out "$WORK" >/dev/null

echo "== kernel going in:"
md5sum "$KERNEL"

python3 "$MK/mkbootimg.py" \
	--kernel "$KERNEL" \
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

# Verify both halves are the ones just built.
EXT=/tmp/newk_check
rm -rf "$EXT" && mkdir -p "$EXT"
python3 "$MK/unpack_bootimg.py" --boot_img "build/$OUT" --out "$EXT" >/dev/null
cmp -s "$EXT/ramdisk" build/ramdisk-v3.cpio || { echo "ramdisk mismatch" >&2; exit 1; }
cmp -s "$EXT/kernel" "$KERNEL" || { echo "kernel mismatch" >&2; exit 1; }
rm -rf "$EXT"
echo "== verified: kernel and ramdisk in image match the build"
ls -l "build/$OUT"
