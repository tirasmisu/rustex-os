#!/usr/bin/env bash
# v455: IMGSYS clock-gate clear + CSI-2/SENINF telemetry for the v454 stall.
#
#   * v454 landed every stock ISP_TOP word (0x4010/0x4014/0x4018/0x401c/0x4058)
#     and the C2599 sensor streams (sens 0100=1), but CSI2_EN/CSI2_IRQ/CSI2_PKT
#     all read 0, SENINF 0x134 reads 0, and TG_INTER stays 0x00000102.
#   * v455 writes IMGSYS+0x8 (IMG_CG_CLR) = 0x000003e1 so the six camera clock
#     gates (larb2_smi, cam_smi, cam_cam, sen_tg, sen_cam, cam_sv; stock
#     IMG_CG_CON 0xc1e has bits 0/5/6/7/8/9 ungated) are definitely open.
#   * Logs pre/post IMG_CG_CON, IMG_SRAM_DEL0..8, IMG_SENINF_SEL, IMG_MB_* and
#     the full SENINF0 CSI-2 telemetry set after CONTROL.
#   * Kernel stays kernel.v442.img; base DTB stays dtb.v221.img.
set -euo pipefail

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v442.img
DTB=$REPO/build/dtb.v221.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v455.img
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
grep -q '0x0000_03e1' "$REPO/os/src/camera.rs" || { echo "camera.rs: IMG_CG_CLR camera mask missing" >&2; exit 1; }
grep -q 'post IMG_CG' "$REPO/os/src/camera.rs" || { echo "camera.rs: IMG_CG telemetry missing" >&2; exit 1; }
grep -q 'ctl2 SENINF_3d0' "$REPO/os/src/camera.rs" || { echo "camera.rs: CSI2 telemetry missing" >&2; exit 1; }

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
