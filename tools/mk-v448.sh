#!/usr/bin/env bash
# v448: program SENINF VC routing (0x3dc/0x3e4 = 0, single VC0) and log the
# VC registers, SENINF error status (0x128), and camera clocks.
#
#   * cam_program_frontend writes SENINF+0x3dc and SENINF+0x3e4 to 0, matching
#     stock SeninfDrvImp::setSeninfVC for the C2599 (no GET_VC_INFO feature).
#   * Logs SENINF 0x8, 0x3dc, 0x3e4, 0x124, 0x128 after the frontend and after
#     CONTROL, plus GET_CSI_CLK ids 3/8/35/41.
#   * Kernel stays kernel.v442.img; base DTB stays dtb.v221.img.
set -euo pipefail

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v442.img
DTB=$REPO/build/dtb.v221.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v448.img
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
grep -q 'seninf, 0x3dc' "$REPO/os/src/camera.rs" || { echo "camera.rs: SENINF VC0 write missing" >&2; exit 1; }
grep -q 'post SENINF_3dc' "$REPO/os/src/camera.rs" || { echo "camera.rs: SENINF VC readback missing" >&2; exit 1; }
grep -q 'CAM_GET_CSI_CLK' "$REPO/os/src/camera.rs" || { echo "camera.rs: clock query missing" >&2; exit 1; }

# Verify the ramdisk built by tools/build-ramdisk.sh carries the fresh binaries.
CHK=$(mktemp -d)
( cd "$CHK" && cpio -idm --quiet < "$RD" ) || { echo "ramdisk will not extract" >&2; rm -rf "$CHK"; exit 1; }
cmp -s "$CHK/init" "$FRESH" || { echo "STALE RAMDISK: init differs (run tools/build-ramdisk.sh)" >&2; rm -rf "$CHK"; exit 1; }
cmp -s "$CHK/vortex" "$FRESHFB" || { echo "STALE RAMDISK: vortex differs (run tools/build-ramdisk.sh)" >&2; rm -rf "$CHK"; exit 1; }
file "$RD" | grep -q 'SVR4 with no CRC' || { echo "ramdisk is not newc (SVR4 no CRC)" >&2; rm -rf "$CHK"; exit 1; }
if ! grep -aq 'post SENINF_3dc' "$CHK/init"; then
	echo "ramdisk init has no v448 SENINF VC readback" >&2
	rm -rf "$CHK"
	exit 1
fi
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
