#!/usr/bin/env bash
# Pack build/zImage into a flashable boot image, reusing the ramdisk and DTB
# from a known-good boot image so only the kernel changes.
#
# Usage: tools/pack-boot.sh [output-name] [reference-image]
set -e
OUT_NAME=${1:-boot_a.vx.img}
REF=${2:-/mnt/c/Users/edu09/Documents/VortexOS/build/boot_a.dbi3.img}
REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
WORK=/tmp/boot_parts
PART=25165824   # boot partition size; images are padded to it

rm -rf $WORK && mkdir -p $WORK
python3 $MK/unpack_bootimg.py --boot_img "$REF" --out $WORK >/dev/null

# Everything except the kernel comes from the reference image.
[ -f "$WORK/ramdisk" ] || { echo "no ramdisk in $REF" >&2; exit 1; }
KB=$(python3 $MK/unpack_bootimg.py --boot_img "$REF" | awk '/kernel load address/ {print $4}')

python3 $MK/mkbootimg.py \
    --kernel $REPO/build/zImage \
    --ramdisk $WORK/ramdisk \
    --dtb $WORK/dtb \
    --header_version 2 \
    --os_version 11.0.0 --os_patch_level 2022-12 \
    --cmdline "bootopt=64S3,32S1,32S1 buildvariant=userdebug" \
    --base 0x40000000 \
    --kernel_offset 0x00008000 \
    --ramdisk_offset 0x05000000 \
    --tags_offset 0x04000000 \
    --dtb_offset 0x04000000 \
    --pagesize 2048 \
    --output $REPO/build/$OUT_NAME

# Pad to the partition size like the images that flashed cleanly before.
sz=$(stat -c %s $REPO/build/$OUT_NAME)
if [ "$sz" -lt "$PART" ]; then
    truncate -s $PART $REPO/build/$OUT_NAME
fi
ls -l $REPO/build/$OUT_NAME
python3 $MK/unpack_bootimg.py --boot_img $REPO/build/$OUT_NAME | head -6
echo "kernel load address in reference: $KB"
