#!/usr/bin/env bash
# v456: zero SENINF+0x204 (stock setMclk1) + C2599 stream-on delays + D-PHY/GPIO telemetry.
#
#   * v455 confirmed IMG_CG=0xc1e, IMG delay words and 24 MHz CAMTG / 208 MHz
#     SENINF clocks match stock, but SENINF_130=0x0000c303 (no lock),
#     SENINF_134/138=0, CSI2_EN/IRQ/PKT=0 and 3d0=0.
#   * v456 writes SENINF+0x204=0 (stock setMclk1 clears bits [5:0]/[21:16] for
#     TG=0; stock streaming reads 0, idle read 0x10001; VortexOS never wrote it).
#   * Driver now matches stock streaming_control: mdelay(10) after 0x0100=1 and
#     mdelay(2) after 0x340f=0x13.
#   * Logs SENINF 0x204/344/348/3b4/300/304/30c/310, sensor PLL/MIPI regs, and
#     stock GPIO pinctrl words (+0/10/30/40/50/60/90/d0/3f0).
set -euo pipefail

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v456.img
DTB=$REPO/build/dtb.v221.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v456.img
FRESH=$REPO/os/target/armv7-unknown-linux-gnueabihf/release/vortex-init
FRESHFB=$REPO/os/target/armv7-unknown-linux-gnueabihf/release/vortex-fb

for f in "$KERNEL" "$DTB" "$RD" "$FRESH" "$FRESHFB"; do
	[ -f "$f" ] || { echo "missing $f" >&2; exit 1; }
done

k=$(md5sum "$KERNEL" | cut -d' ' -f1)
if [ "$k" != "b5942f19cbae0b16ea8b91264b5a9030" ]; then
	echo "UNEXPECTED kernel: $KERNEL is $k" >&2
	exit 1
fi
grep -q 'cam_wr(seninf, 0x204' "$REPO/os/src/camera.rs" || { echo "camera.rs: SENINF 0x204 write missing" >&2; exit 1; }
grep -q 'ctl2 SENINF_204' "$REPO/os/src/camera.rs" || { echo "camera.rs: SENINF 0x204 telemetry missing" >&2; exit 1; }
grep -q 'ctl2 GPIO_3f0' "$REPO/os/src/camera.rs" || { echo "camera.rs: GPIO telemetry missing" >&2; exit 1; }
grep -q 'mdelay(10)' "$REPO/kernel-patches/imgsensor/c2599_mipi_raw/c2599mipiraw_Sensor.c" || { echo "driver: stream-on delay missing" >&2; exit 1; }
grep -q 'mdelay(2)' "$REPO/kernel-patches/imgsensor/c2599_mipi_raw/c2599mipiraw_Sensor.c" || { echo "driver: post-gain delay missing" >&2; exit 1; }

# Verify the ramdisk built by tools/build-ramdisk.sh carries the fresh binaries.
CHK=$(mktemp -d)
( cd "$CHK" && cpio -idm --quiet < "$RD" ) || { echo "ramdisk will not extract" >&2; rm -rf "$CHK"; exit 1; }
cmp -s "$CHK/init" "$FRESH" || { echo "STALE RAMDISK: init differs (run tools/build-ramdisk.sh)" >&2; rm -rf "$CHK"; exit 1; }
cmp -s "$CHK/vortex" "$FRESHFB" || { echo "STALE RAMDISK: vortex differs (run tools/build-ramdisk.sh)" >&2; rm -rf "$CHK"; exit 1; }
file "$RD" | grep -q 'SVR4 with no CRC' || { echo "ramdisk is not newc (SVR4 no CRC)" >&2; rm -rf "$CHK"; exit 1; }
if [ ! -x "$CHK/vxsuper" ]; then
	echo "RAMDISK MISSING /vxsuper" >&2
	rm -rf "$CHK"
	exit 1
fi
rm -rf "$CHK"

echo "ramdisk: $RD $(stat -c%s "$RD") bytes (init $(stat -c%s "$FRESH"))"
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
want = 25165824
if len(d) < want:
    d += b'\0' * (want - len(d))
    open(p, 'wb').write(d)
    print("padded to", len(d), "bytes")
PY
md5sum "$OUT"
stat -c%s "$OUT"
