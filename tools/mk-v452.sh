#!/usr/bin/env bash
# v452: program the stock SENINF MUX / CSI-2 / D-PHY config words.
#
#   * v451 reached enqueue/dma_en/control/dequeue rc=0 with sensor stream on
#     (sens 0100=1) but TG stayed idle. The full stock streaming SENINF block
#     (logs/stock-oracle/rd-stream.txt) has many config words v451 never wrote:
#     0x8=0x3210, 0x120=0xa6df8180, 0x124=0x8000007f, 0x200=0x80000005,
#     0x208=0x00300004, 0x324=0xe4000000, 0x360..0x390, 0x3a0=0x05896171,
#     0x3cc=0x01010101, plus ANA 0x28/0x30.
#   * Adds readbacks for those words and the CSI-2 telemetry block
#     (0xa00 CSI2_EN, 0xac8 CSI2_IRQ, 0xadc CSI2_PKT) plus 0x134 sizing.
#   * Kernel stays kernel.v442.img; base DTB stays dtb.v221.img.
set -euo pipefail

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v442.img
DTB=$REPO/build/dtb.v221.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v452.img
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
grep -q '0xa6df_8180' "$REPO/os/src/camera.rs" || { echo "camera.rs: SENINF 0x120 stock value missing" >&2; exit 1; }
grep -q '0x0589_6171' "$REPO/os/src/camera.rs" || { echo "camera.rs: SENINF 0x3a0 stock value missing" >&2; exit 1; }
grep -q '(v & !3) | 0x1000);' "$REPO/os/src/camera.rs" || { echo "camera.rs: VF_CON deferred start missing" >&2; exit 1; }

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
