#!/usr/bin/env bash
# A/B test image: the STOCK kernel + our current diagnostic ramdisk.
#
# Why: every image so far carried our rebuilt kernel. If the stock kernel (which
# boots Android and therefore plainly sees the eMMC) also fails to bind msdc once
# our /init is PID 1, then the kernel is innocent and the fault is in how we
# bring the machine up. If the stock kernel binds it, the fault is in our build.
# That is one flash for a definitive answer, instead of another guess.
set -e
REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
STOCK=$REPO/build/boot_A.stockk_ourrd.trim.img
WORK=/tmp/ab_parts

cd "$REPO"
[ -f "$STOCK" ] || { echo "no stock-kernel image $STOCK" >&2; exit 1; }
[ -f build/ramdisk-v3.cpio ] || { echo "no ramdisk" >&2; exit 1; }

rm -rf "$WORK" && mkdir -p "$WORK"
python3 "$MK/unpack_bootimg.py" --boot_img "$STOCK" --out "$WORK" >/dev/null
echo "== stock image contents"
ls -l "$WORK"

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
	--output build/boot_A.stockk.v16.img

cp build/boot_A.stockk.v16.img build/boot_A.stockk.v16.trim.img
ls -l build/boot_A.stockk.v16.img
