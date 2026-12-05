#!/usr/bin/env bash
# v280: write the APN profiles before the mux, because the mux cannot carry them.
#
# v279's transcript, per-command opens, after rild stood down:
#
#   > AT+CGATT?                                    < +CGATT: 1  OK
#   > AT+EAPNLOCK=1                                < OK
#   > AT+EAPNSET="ims",1,"",""                     < OK
#   > AT+EAPNSET="ims",2,"type=ims;protocol=IPV4V6;roaming_protocol=..."   < (silent)
#   > AT+EAPNLOCK=0                                < OK
#   > AT+EAPNACT=1,"ims","ims",0                   < +CME ERROR: 5841
#
# Every short command answered and the one long command vanished. Padding a
# harmless `AT` with spaces finds the cliff precisely:
#
#   2, 22, 62, 92, 112, 122 bytes -> OK
#   137, 144, 152, 157 bytes      -> silent
#
# That is a GSM 07.10 frame limit (N1 ~= 128 bytes), not a modem refusal: this mux
# drops a write longer than one frame instead of fragmenting it, so the modem never
# sees the command and never answers. Stock's `ims` attribute string is 183 bytes
# and can never traverse atci1.
#
# This retroactively corrects the APN bisect in 13.4: `eapnset_profile` kept "the
# longest form the firmware accepts", which ends at ...;max_conns=0 -- ~110 bytes,
# just under the frame limit. It was finding the frame size, not a refused key. So
# EAPNACT was asked to activate a profile whose attributes had never been stored,
# and answered 5841 for exactly that reason.
#
# The fix is to write them where there is no framing: /dev/ttyC0, opened directly
# before spawn_early_mux claims it. `apn_profiles_direct` probes AT until the modem
# answers, locks the table, writes both halves of `ims` (183 bytes, fits here),
# re-writes `ereseller`, unlocks and closes. Profiles are persistent flash state, so
# every later session reads the same table and the post-mux activation only needs
# the short EAPNACT.
#
# ims_ensure no longer sends the over-length attribute string through the mux at
# all -- it would cost three seconds and log a misleading "refused".
#
# Carried: the channel-ready wait (2 s/5 s beats, AT must answer OK), EAPNLOCK
# ordering, per-command opens, ims_ensure on the poll timer, `+CGEV: ME PDN ACT 2`,
# 0666 on sysfs-class nodes, and the console retry that never stops.
#
set -e

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v196.img
DTB=$REPO/build/dtb.v221.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v280.img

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

# /vxsuper is what maps the `super` partition through dm-linear, and /system and
# /vendor only exist once it has run. A ramdisk built with `--init`/`--ui` and
# without `--vxsuper` boots fine, shows a working UI, and has no modem at all:
# /dev/radio stays empty, ccci_mdinit never runs, and the failure looks exactly
# like the intermittent mux fault. It cost a flash and a reboot cycle to find, so
# it is a hard failure here.
if [ ! -x "$CHK/vxsuper" ]; then
	echo "RAMDISK MISSING /vxsuper: super will not map, /system and /vendor will be empty" >&2
	rm -rf "$CHK"
	exit 1
fi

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
# And the v263 announcement window, so an un-rebuilt init cannot ship under the
# label "the EIMSRCS build". These three literals exist only in the new code.
for lit in EIMSRCS EIMSGEO resellermht "pull: size=" "IMS daemons started before rild" ptytest "rdwr|noctty|nonblock" "holding /dev/radio/pttyims open" boot-steps muxd-alive imcb-alive "mux channels are up" "binder probe" "stat: " "usage: stat /path" "imsact" "/tmp/imsact.log" "ims_ctx_up=" "ims_ctx_up=" "apn: ims attribute string"; do
	if ! grep -aq "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no $lit -- v263's changes are not in it" >&2
		exit 1
	fi
done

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
