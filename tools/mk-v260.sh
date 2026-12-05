#!/usr/bin/env bash
# v260: the IMS confirm+discovery answer goes out 340 ms after EAPNACT, where stock sends it.
#
# Why this image exists: the stock transcript (`logs/cccidump-stock-full.txt`)
# settles the ordering, and v259 had it wrong.
#
#   [ 41.948] W: 27>AT+EAPNACT=1,"ims","ims",0
#   [ 42.289] W: 28>AT+EIMSPDN= "confirm", 1, 0
#   [ 42.331] R: +EIMSPDIS:15,...
#
# Stock confirms 340 ms after EAPNACT and is answering discovery 40 ms after that.
# v259 sent the confirm after the eight `AT+EPDN=<cid>,"addr"` staging polls --
# up to twelve seconds later -- by which point the bearer's setup window was gone.
# The result was an IMS PDN that activated and never registered (`+CIREG: 2,0,0`).
#
# Note what this image does NOT do: it keeps `AT+EAPNACT`, because the stock log
# above shows stock sending it. The same log is why the confirm is not dropped,
# only moved.
#
# Why this image exists: v257 held the bearer up (`pdn keep 8: up=1`) and still
# could not move a byte. The measurement that names the cause:
#
#   tx_packets 17 -> 33   (the four SYNs left ccmni0)
#   rx_packets  1 ->  1   (nothing came back)
#   tx_errors 0, tx_dropped 0, carrier=1
#
# so the kernel handed the packets to the driver and the modem dropped them. The
# source address was 172.26.38.2, staged from +CGCONTRDP field 5.
#
# +CGCONTRDP follows 3GPP 27.007 on this firmware -- the same reply ends with
# field 9 = 0 (IM CN flag) and field 11 = 1430 (MTU) -- so field 5 is the PRIMARY
# DNS and the local address is field 3, which is empty on every boot here. v243
# had working data because it asked AT+EPDN=<cid>,"addr" (family 1 = IPv4) and
# got 10.221.1.103; v257 asked the other query and staged a DNS server as the
# interface address. A bearer whose source does not match its own PDP context
# drops everything, which is exactly the counters above.
#
# The v4 staging now also deletes whatever address was there before adding the
# new one: the kernel keeps the first address as the device route's preferred
# source, so without the delete the real address would not change any packet.
#
# Kernel, DTB and the display binary are unchanged; the DTB checks that guard
# v221's SwitchCharging fix are kept so charging cannot silently regress.
set -e

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v196.img
DTB=$REPO/build/dtb.v221.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v260.img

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
if grep -aq 'LinearCharging' "$DTB"; then
	echo "regression: DTB says LinearCharging again, charging would die" >&2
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

# The fixes this image is *for* must actually be in the shipped binary. The
# `AT+EPDN=` literal is not greppable -- LLVM folds it into immediate stores -- so
# the check uses the staging markers instead, which are real string constants.
if ! grep -aq 'stage v4 ' "$FRESH"; then
	echo "the init in the ramdisk has no v4 staging marker -- the address fix is not in it" >&2
	exit 1
fi
if ! grep -aq 'stage v6 ' "$FRESH"; then
	echo "the init in the ramdisk has no v6 staging marker" >&2
	exit 1
fi
# And the v241 modem fix, so a rebuild cannot quietly drop it.
if ! grep -aq 'platform/bootdevice' "$FRESH"; then
	echo "the init in the ramdisk has no platform/bootdevice path -- the modem fix is not in it" >&2
	exit 1
fi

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
want = 25165824          # the size v218-v257 flashed successfully
if len(d) < want:
    d += b'\0' * (want - len(d))
    open(p, 'wb').write(d)
    print("padded to", len(d), "bytes")
PY
md5sum "$OUT"
stat -c%s "$OUT"
