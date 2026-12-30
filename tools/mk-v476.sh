#!/usr/bin/env bash
# v476: Denoised adaptive-filter lossless PNG + 2-way LZ77 + 32K Dynamic Huffman,
# iPhone-style 3x3 Photos thumbnail grid (.thb cache), and custom spatial two-tap
# neighbor-key SMS Compose IME with hold-for-digit, predictive bar, and quick replies.
set -euo pipefail

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v467.img
DTB=$REPO/build/dtb.v221.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v476.img
FRESH=$REPO/os/target/armv7-unknown-linux-gnueabihf/release/vortex-init
FRESHFB=$REPO/os/target/armv7-unknown-linux-gnueabihf/release/vortex-fb

for f in "$KERNEL" "$DTB" "$RD" "$FRESH" "$FRESHFB"; do
	[ -f "$f" ] || { echo "missing $f" >&2; exit 1; }
done

k=$(md5sum "$KERNEL" | cut -d' ' -f1)
if [ "$k" != "2d1c9deed2a94c30425b957c2ffe09e0" ]; then
	echo "UNEXPECTED kernel: $KERNEL is $k" >&2
	exit 1
fi

grep -q 'PNG_DENOISE_RGB' "$REPO/os/src/cam_ui.rs" || { echo "cam_ui.rs: PNG_DENOISE_RGB missing" >&2; exit 1; }
grep -q 'ensure_grid_thumbs' "$REPO/os/src/photos_ui.rs" || { echo "photos_ui.rs: ensure_grid_thumbs missing" >&2; exit 1; }
grep -q 'lookup_neighbor' "$REPO/os/src/compose_ime.rs" || { echo "compose_ime.rs: lookup_neighbor missing" >&2; exit 1; }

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

echo "ramdisk: $RD $(stat -c%s "$RD") bytes (init $(stat -c%s "$FRESH"), vortex $(stat -c%s "$FRESHFB"))"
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
b = open(sys.argv[1], "rb").read()
pad = 25165824
if len(b) > pad:
	raise SystemExit(f"too big: {len(b)} > {pad}")
b += b"\x00" * (pad - len(b))
open(sys.argv[1], "wb").write(b)
print(f"padded to {len(b)} bytes")
PY
md5sum "$OUT"
stat -c%s "$OUT"
