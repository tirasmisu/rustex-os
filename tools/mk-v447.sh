#!/usr/bin/env bash
# v447: fix SENINF CSI2 header order and add sensor/MIPI/TG diagnostics.
#
#   * camera.rs ORs 0x0401_0011 into SENINF+0x3a0 (bit 16 HeaderOrder=1 was
#     missing; stock set-seninf-csi2 writes 0x0401_0011 for c2599).
#   * After CAM_CONTROL, read back c2599 registers 0x0000/0x0001/0x0100 etc
#     through SENSOR_FEATURE_GET_REGISTER (0xbc4) to prove I2C and stream-on.
#   * Log MIPI analog readbacks (0x00/0x20/0x24/0x4c/0x50) to prove the
#     0x11c10000 mapping accepts writes.
#   * Log TG_INTER_ST (0x1500444c) before/after the wait timeout and post-fix
#     SENINF 0x3a0/0x3a8/0x3ac/0x3b0/0x3d8/0x338/0x33c/0x100/0x120.
#   * Kernel stays kernel.v442.img; base DTB stays dtb.v221.img.
set -euo pipefail

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v442.img
DTB=$REPO/build/dtb.v221.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v447.img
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
grep -q 'sens 0100' "$REPO/os/src/camera.rs" || { echo "camera.rs: sensor readback log missing" >&2; exit 1; }
grep -q '0x0401_0011' "$REPO/os/src/camera.rs" || { echo "camera.rs: SENINF order bit fix missing" >&2; exit 1; }
grep -q 'post ANA_24' "$REPO/os/src/camera.rs" || { echo "camera.rs: MIPI analog readback missing" >&2; exit 1; }
grep -q 'ctl2 TG_INTER' "$REPO/os/src/camera.rs" || { echo "camera.rs: TG counter readback missing" >&2; exit 1; }

# Verify the ramdisk built by tools/build-ramdisk.sh carries the fresh binaries.
CHK=$(mktemp -d)
( cd "$CHK" && cpio -idm --quiet < "$RD" ) || { echo "ramdisk will not extract" >&2; rm -rf "$CHK"; exit 1; }
cmp -s "$CHK/init" "$FRESH" || { echo "STALE RAMDISK: init differs (run tools/build-ramdisk.sh)" >&2; rm -rf "$CHK"; exit 1; }
cmp -s "$CHK/vortex" "$FRESHFB" || { echo "STALE RAMDISK: vortex differs (run tools/build-ramdisk.sh)" >&2; rm -rf "$CHK"; exit 1; }
file "$RD" | grep -q 'SVR4 with no CRC' || { echo "ramdisk is not newc (SVR4 no CRC)" >&2; rm -rf "$CHK"; exit 1; }
if ! grep -aq 'sens 0100' "$CHK/init"; then
	echo "ramdisk init has no v447 sensor readback" >&2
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
