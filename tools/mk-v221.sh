#!/usr/bin/env bash
# v221: v220 exactly, except the device tree names a charging algorithm the
# running kernel actually implements.
#
# The defect being fixed (proven on the handset, not inferred):
#   DTB /charger/algorithm_name = "LinearCharging"
#   mtk_charger.o compares only against "SwitchCharging" / "SwitchCharging2"
#   => mtk_linear_charging_init() is never called
#   => info->do_algorithm stays NULL
#   => the charger thread's `if (info->do_algorithm)` never fires
#   => nothing calls charger_dev_kick_wdt()
#   => MT6357's 32 s charger watchdog expires and the PMIC stops charging
#
# Evidence, at uptime 43 s after a clean boot:
#   grep algorithm /dev/kmsg -> 'algorithm name:LinearCharging'
#   grep mtk_linear  /dev/kmsg -> 0 hits   (mtk_linear_charging_run never runs)
#   grep setting:    /dev/kmsg -> 0 hits   (current selection never runs)
#   grep CHRWDT      /dev/kmsg -> 'mt6357 CHRWDT IRQ'
#   current_now = -70 mA with VBUS 4.94 V healthy, status "Charging"
#   Stock, same PC port: 'Vbat=3670,Ibat=-6698,I=714' -> ~714 mA at t=270 s,
#   i.e. stock's algorithm keeps kicking the watchdog.
#
# "LinearCharging" and "SwitchCharging" are the same length, so this is a
# 6-byte in-place swap in the DTB (tools/patch-dtb-string.py proves the whole
# blob is otherwise byte-identical). The kernel and ramdisk are v220's.
set -e

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v196.img
DTB=$REPO/build/dtb.v221.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v221.img

for f in "$KERNEL" "$DTB" "$RD"; do
	[ -f "$f" ] || { echo "missing $f" >&2; exit 1; }
done

k=$(md5sum "$KERNEL" | cut -d' ' -f1)
echo "kernel: $k $(stat -c%s "$KERNEL") bytes"
if [ "$k" != "4e791a833d1539de93113f0424b5f524" ]; then
	echo "UNEXPECTED kernel (want 4e791a83...)" >&2
	exit 1
fi

d=$(md5sum "$DTB" | cut -d' ' -f1)
echo "dtb   : $d $(stat -c%s "$DTB") bytes"
if ! grep -aq 'reserve-memory-ccci_md1' "$DTB"; then
	echo "DTB has no ccci reserved-memory node -- the modem will not probe" >&2
	exit 1
fi
# The entire point of v221: the charger node must name a real algorithm.
if grep -aq 'LinearCharging' "$DTB"; then
	echo "DTB still says LinearCharging -- charging will stay dead" >&2
	exit 1
fi
if ! grep -aq 'SwitchCharging' "$DTB"; then
	echo "DTB lost its algorithm_name" >&2
	exit 1
fi

FRESH=$REPO/os/target/armv7-unknown-linux-gnueabihf/release/vortex-init
FRESHFB=$REPO/os/target/armv7-unknown-linux-gnueabihf/release/vortex-fb
CHK=$(mktemp -d)
( cd "$CHK" && cpio -idm --quiet < "$RD" ) || { echo "ramdisk will not extract" >&2; rm -rf "$CHK"; exit 1; }
cmp -s "$CHK/init" "$FRESH" || { echo "STALE RAMDISK: init differs" >&2; rm -rf "$CHK"; exit 1; }
cmp -s "$CHK/vortex" "$FRESHFB" || { echo "STALE RAMDISK: vortex differs" >&2; rm -rf "$CHK"; exit 1; }

# The guarantee the user asked for: the display binary did not change.
WANT_FB=f514945adeb2622c7135d82876236d8d
got=$(md5sum "$CHK/vortex" | cut -d' ' -f1)
echo "display: /vortex $got"
if [ "$got" != "$WANT_FB" ]; then
	echo "DISPLAY CHANGED: /vortex is $got, want $WANT_FB" >&2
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
want = 25165824          # the size v218/v219/v220 flashed successfully
if len(d) < want:
    d += b'\0' * (want - len(d))
    open(p, 'wb').write(d)
    print("padded to", len(d), "bytes")
PY
md5sum "$OUT"
stat -c%s "$OUT"
