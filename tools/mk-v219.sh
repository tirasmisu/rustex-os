#!/usr/bin/env bash
# v219: v218's kernel and DTB, with the userspace fixes from the VoLTE pass.
#
# Kernel and DTB are deliberately unchanged from v218, because v218 is the first
# build whose device tree declares the CCCI reserved-memory node, and that node is
# the only reason the modem probes at all. Changing two variables at once is how
# v217 lost the display.
#
# Userspace changes:
#   1. APN profiles: bearer_bitmask 1 -> 2147483647, plus a bare AT+EAPNSET to
#      clear the modem's persistent table before writing. Stock's own logged write
#      lengths now match exactly (ims 183, resellermht 191); with mask=1 they were
#      174 and 182, and no such write appears anywhere in stock's log.
#   2. +EIMSPDIS is answered, so the modem's P-CSCF discovery gets a reply at all.
#   3. Vendor IMS daemons on by default, sockets chmod 0666, liveness verified.
#   4. clcc_state reads on the descriptor the call already holds instead of
#      opening a second AT descriptor every 2 s.
set -e

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v196.img
DTB=$REPO/build/dtb.v218.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v219.img

for f in "$KERNEL" "$DTB" "$RD"; do
	[ -f "$f" ] || { echo "missing $f" >&2; exit 1; }
done

k=$(md5sum "$KERNEL" | cut -d' ' -f1)
echo "kernel: $k $(stat -c%s "$KERNEL") bytes"
if [ "$k" != "4e791a833d1539de93113f0424b5f524" ]; then
	echo "UNEXPECTED kernel (want v196/v218 4e791a83...)" >&2
	exit 1
fi

d=$(md5sum "$DTB" | cut -d' ' -f1)
echo "dtb   : $d $(stat -c%s "$DTB") bytes"
if ! grep -aq 'reserve-memory-ccci_md1' "$DTB"; then
	echo "DTB has no ccci reserved-memory node -- the modem will not probe" >&2
	exit 1
fi

FRESH=$REPO/os/target/armv7-unknown-linux-gnueabihf/release/vortex-init
FRESHFB=$REPO/os/target/armv7-unknown-linux-gnueabihf/release/vortex-fb
CHK=$(mktemp -d)
( cd "$CHK" && cpio -idm --quiet < "$RD" ) || { echo "ramdisk will not extract" >&2; rm -rf "$CHK"; exit 1; }
cmp -s "$CHK/init" "$FRESH" || { echo "STALE RAMDISK: init differs (run tools/build-ramdisk.sh)" >&2; rm -rf "$CHK"; exit 1; }
cmp -s "$CHK/vortex" "$FRESHFB" || { echo "STALE RAMDISK: vortex differs" >&2; rm -rf "$CHK"; exit 1; }
rm -rf "$CHK"
echo "ramdisk: carries the current init ($(stat -c%s "$FRESH") bytes)"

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
want = 25165824          # the size v218 flashed successfully; keep it identical
if len(d) < want:
    d += b'\0' * (want - len(d))
    open(p, 'wb').write(d)
print("padded to", len(d), "bytes")
PY
md5sum "$OUT"
stat -c%s "$OUT"
