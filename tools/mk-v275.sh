#!/usr/bin/env bash
# v275: request the IMS bearer when the modem can actually accept it.
#
# v274's `imsact` answered the question it was built for, and answered it with a
# bug in the question. Run live on the handset:
#
#   imsact: stood down rild (8)
#   imsact: atci1 held, transcript /tmp/imsact.log
#   > AT+EAPNSET="ims",1,"",""        < +CME ERROR: 5841
#   > AT+EAPNACT=1,"ims","ims",0      < +CME ERROR: 5841
#
# 5841 on every write, where the boot sequence gets OK for the same strings. The
# boot sequence sends `AT+EAPNLOCK=1` first and unlocks afterwards; a hand-issued
# write did not, and this firmware refuses APN edits on an unlocked table. With
# the lock added by hand:
#
#   at AT+EAPNLOCK=1                  -> (no reply, rild's warning)
#   at AT+EAPNSET="ims",1,"",""       -> OK
#   at AT+EAPNACT=1,"ims","ims",0     -> +CME ERROR: 5873
#
# 5873 again on `AT+CGACT=1,0`, in a session where every context read `+CGACT: *,0`
# and `+CGATT: 1`. So 5873 is the packet domain refusing activation, and the one
# state that changed between "it worked in v228" and now is attach: v228 had
# `+CGATT: 1` with a live context, this boot had a killed rild and no context at
# all. Attach is a NAS procedure -- it lands when the network says so, not when a
# command is sent.
#
# That reframes the remaining gate. `ims_bringup` activates the `ims` PDN exactly
# once, at round 2 of the radio poll (t+30 s), and at that moment attach is
# usually not up yet, so the activation fails, the context stays inactive, and
# IMCB asks for that same PDN forever:
#
#   [D] IMCB -> IMSM : [0] PDN_ACT_IND
#   [D] M: send MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_REJ_RSP, cause = 31   (pdn_count=0)
#
# 48 of those in one v273 session. It is not a protocol problem and it is not a
# client problem: IMCB is asking correctly for a bearer that was never created.
#
# So this image adds `ims_ensure`, and calls it on the radio poll's timer instead
# of once. It reads `+CGATT?` and `+CGACT?` first and does nothing unless both say
# the activation can work; then it takes the APN lock, writes the credential and
# attribute halves through the existing bisector, sends `EAPNACT`, confirms 1.5 s
# later (stock's window, 13.14), unlocks, and *verifies* the context instead of
# trusting `OK`. It is idempotent, so calling it every round costs two AT reads
# once the bearer is up.
#
# `imsact` now calls the same helper, so what the console command measures is what
# the boot actually does -- the earlier copy is exactly how the missing EAPNLOCK
# went unnoticed.
#
# Also carried from v274, both found after an overnight idle session rather than
# from any crash: every sysfs-class node is chmod'd 0666 (the umask was turning
# `/dev/ccci_imsc` into 0644 for a uid-1000 daemon with an empty group list,
# which closed IMCB's modem channel and made `grep PDN_ACT` empty for the entire
# project), and the gadget console retries forever at a slow rate instead of
# stopping after 240 attempts -- that hard stop is why the phone came back from
# overnight with a working UI and no COM port at all.
#
set -e

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v196.img
DTB=$REPO/build/dtb.v221.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v275.img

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
for lit in EIMSRCS EIMSGEO resellermht "pull: size=" "IMS daemons started before rild" ptytest "rdwr|noctty|nonblock" "holding /dev/radio/pttyims open" boot-steps muxd-alive imcb-alive "mux channels are up" "binder probe" "stat: " "usage: stat /path" "imsact" "/tmp/imsact.log" "ims activate: accepted=" "ims_ctx_up="; do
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
