#!/usr/bin/env bash
# v451: fix v450's early TG_VF_CON bit 0.
#
#   * v450 wrote 0x4414 = 0x1001 in cam_program_frontend, setting VF enable
#     before BUFFER_CTRL ENQUE. The mt6739 driver checks TG_VF_CON bit 0 at
#     ENQUE (camera_isp.c:5102-5110); with VF already enabled and
#     ring_buf[imgo].active still false (DMA_EN has not run), ENQUE returns
#     -EFAULT (-14). v451 leaves bit 0 clear here and keeps the existing
#     cam_or(img, 0x4414, 1) after enqueue + DMA_EN, ending at stock 0x1001.
#   * Keeps all other v450 stock streaming words (EN1 0x0e0e1ff3, EN2 0xad,
#     INT_EN 0x14280400, FMT_SEL 0x03811013, FMT_SEL_P1_D 0x03802013,
#     CTRL_SEL 0, SENINF 0x3ac=0, IMGO stride 0x000107d0, YSIZE 1199).
#   * Kernel stays kernel.v442.img; base DTB stays dtb.v221.img.
set -euo pipefail

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v442.img
DTB=$REPO/build/dtb.v221.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v451.img
FRESH=$REPO/os/target/armv7-unknown-linux-gnueabihf/release/vortex-init
FRESHFB=$REPO/os/target/armv7-unknown-linux-gnueabihf/release/vortex-fb

for f in "$KERNEL" "$DTB" "$RD" "$FRESH" "$FRESHFB"; do
	[ -f "$f" ] || { echo "missing $f" >&2; exit 1; }
done

k=$(md5sum "$KERNEL" | cut -d' ' -f1)
if [ "$k" != "ffd22bd31352451feb691d3926cdc206" ]; then
	echo "UNEXPECTED kernel: $KERNEL is $k" >&2
	exit 1
fi
grep -q '0x0e0e_1ff3' "$REPO/os/src/camera.rs" || { echo "camera.rs: EN1 stock value missing" >&2; exit 1; }
grep -q '0x0381_1013' "$REPO/os/src/camera.rs" || { echo "camera.rs: FMT_SEL stock value missing" >&2; exit 1; }
grep -q '(v & !3) | 0x1000);' "$REPO/os/src/camera.rs" || { echo "camera.rs: VF_CON deferred start missing" >&2; exit 1; }
if grep -q '0x1000 | 1' "$REPO/os/src/camera.rs"; then
	echo "camera.rs: early VF_CON bit 0 still present" >&2
	exit 1
fi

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
