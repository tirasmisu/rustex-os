#!/usr/bin/env bash
# v274: `imsact` -- retry the IMS activation while IMCB is awake and asking.
#
# v273 turned the IMS chain on for the first time in this project. The console
# evidence, in one boot and with no guessing:
#
#   stat: /dev/ccci_imsc type c mode 0666 uid 0 gid 0
#   [D] IMCB -> IMSM : [0] PDN_ACT_IND
#   [D] M: receive MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_IND, transaction_id = 21
#   [D] M: send MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_REJ_RSP, cause = 31
#
# `grep PDN_ACT /tmp/logd.log` was 0 hits on every previous build because
# `volte_imcb` could never open `/dev/ccci_imsc`: `mknod()`'s 0666 was masked by
# the umask into 0644, and the daemon runs as uid 1000 (`system`) with an EMPTY
# supplementary group list, so the group bits did not help it either. Its modem
# channel has been closed since the IMS stack was first started -- nothing about
# binder, the TTY, or the APN was ever going to fix that.
#
# So the next question is narrower than "build a HIDL client": IMCB is now asking
# for the IMS bearer on its own and the modem is saying no. That refusal (cause
# 31) is the absence of a live `ims` PDN. `ims_bringup` creates one, once, early
# -- before the modem has finished registering -- and nothing retries it when IMCB
# asks again later.
#
# `imsact` is that retry, and it is a measurement rather than a change: it stands
# rild down the way `rildoff` does, takes `atci1`, replays credential-half +
# bisected attribute-half + `EAPNACT` + `EIMSPDN "confirm"` + the discovery
# answer, reads back `+CGACT?`/`+CGATT?`/`+CIREG?`, hands the port back and
# re-arms the supervisor. Every exchange goes to /tmp/imsact.log, so one command
# answers "does a live ims PDN make IMCB's request succeed".
#
# Why it takes atci1 instead of a spare channel: THERE IS NO SPARE CHANNEL, and
# that is measured, not assumed. rild's own log names every node it holds
# (`RIL_CMD_READER_1`, `RIL_CMD_DATA2_10`, `RIL_CMD_SIM2_11`), and a
# `chat pttycmd10 AT+EAPNACT=...` on the live v273 session came back "no reply"
# while rild's log showed `RIL_CMD_DATA2_10` consuming the answer. An earlier
# draft of this command used `pttycmd10` and could never have worked.
#
# The IMS pty survives the rild stand-down because `hold_ims_tty` keeps its slave
# open -- that is precisely why IMCB's `ims_hif` cannot see EIO -- and rild
# reconnects when the supervisor is re-armed at the end of the function.
#
# ---
#
# Also in this image, found by an overnight session's aftermath rather than by
# any crash log: the console can be lost permanently for a boot.
#
# The next morning the phone was on, showing the Vortex UI, and the PC had NO COM
# port at all. The gadget child is forked and PID 1 respawns it, but only while
# `gadget_tries < GADGET_MAX_TRIES` (240); past that it stopped trying for the
# rest of the boot. 240 tries is ~48 minutes, which is exactly the window a
# phone booting on battery needs -- and exactly long enough for an overnight idle
# session to exhaust it. From the host a phone with no gadget is indistinguishable
# from a powered-off phone, and the only recovery is a power cycle.
#
# The budget still exists (the UDC only appears when VBUS does, so a battery boot
# must keep looking), but it no longer reaches zero: past the budget the rate drops
# to one attempt per ~300 loop iterations and continues forever. A dead console is
# never a reason to stop trying to restore it.
#
# The sequence is stock's own (13.14): confirm 340 ms after EAPNACT, not twelve
# seconds later. Replaying it by hand would take five console commands, each
# closing and reopening a mux channel -- the 25-teardown cost at `at_exchange` --
# which is why it is one command holding one descriptor.
#
# Nothing else changes: same kernel, same DTB, same /vortex, same boot sequence.
# The binder constants from v272 are fixed in passing (BC_* are ioctl numbers:
# `BC_ENTER_LOOPER` is 0x0c63, and sending the ordinal 3 returns -EINVAL), but the
# binder client is *not* the next gate any more, so nothing above the transport
# was built.
#
set -e

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v196.img
DTB=$REPO/build/dtb.v221.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v274.img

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
for lit in EIMSRCS EIMSGEO resellermht "pull: size=" "IMS daemons started before rild" ptytest "rdwr|noctty|nonblock" "holding /dev/radio/pttyims open" boot-steps muxd-alive imcb-alive "mux channels are up" "binder probe" "stat: " "usage: stat /path" "imsact" "/tmp/imsact.log"; do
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
