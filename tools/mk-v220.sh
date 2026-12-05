#!/usr/bin/env bash
# v220: v219's kernel and DTB, with the power/charge hardening in PID 1.
#
# Kernel and DTB are byte-identical to v219 (kernel 4e791a83..., DTB fdf55843...).
# That is not laziness: the DTB is the only reason the modem probes, and changing
# the kernel or device tree is how v217 lost the display. Only `init` changes.
#
# The display program (`/vortex`) is proven unchanged, not merely "not edited":
# this script compares its md5 against the copy in the v219 ramdisk and refuses to
# build if they differ. So "the screen cannot have changed" is a fact about the
# bytes in the image, not a promise.
#
# Userspace changes (all in init):
#   1. Fast charge is verified by reading the switch back instead of trusting
#      write(). mtk_chg_current_cmd_write() returns `count` even when it rejects
#      the argument, so the old "usb_unlimited on" line could be printed for a
#      write the kernel threw away.
#   2. Fast charge is re-asserted once a minute. If a charger event ever clears
#      the field, it is restored instead of silently falling back to 500 mA.
#   3. `power` console command: battery, the switch the algorithm actually reads,
#      and per-daemon CPU over a 2 s window (USER_HZ=100, not CONFIG_HZ=300).
#   4. Spin watchdog: an IMS daemon that burns >=50% of a core for three
#      consecutive minutes is named in the log and killed, unless a call is
#      active. volte_ua has already spent a boot in a connect() retry loop.
#   5. Temperature guard: usb_unlimited takes `goto done` in the linear charging
#      current selection, which SKIPS the sw_jeita current clamp. Fast charge
#      therefore ran with no current protection. Above 45.0 C the 500 mA path is
#      restored; at 40.0 C or below it returns.
set -e

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v196.img
DTB=$REPO/build/dtb.v218.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v220.img

for f in "$KERNEL" "$DTB" "$RD"; do
	[ -f "$f" ] || { echo "missing $f" >&2; exit 1; }
done

k=$(md5sum "$KERNEL" | cut -d' ' -f1)
echo "kernel: $k $(stat -c%s "$KERNEL") bytes"
if [ "$k" != "4e791a833d1539de93113f0424b5f524" ]; then
	echo "UNEXPECTED kernel (want v196/v218/v219 4e791a83...)" >&2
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

# The guarantee the user asked for: the display binary did not change.
WANT_FB=f514945adeb2622c7135d82876236d8d
got=$(md5sum "$CHK/vortex" | cut -d' ' -f1)
echo "display: /vortex $got"
if [ "$got" != "$WANT_FB" ]; then
	echo "DISPLAY CHANGED: /vortex is $got, want $WANT_FB (v219's)" >&2
	echo "refusing to build a battery-only image that also moves the display" >&2
	rm -rf "$CHK"
	exit 1
fi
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
want = 25165824          # the size v218/v219 flashed successfully; keep it identical
if len(d) < want:
    d += b'\0' * (want - len(d))
    open(p, 'wb').write(d)
print("padded to", len(d), "bytes")
PY
md5sum "$OUT"
stat -c%s "$OUT"
