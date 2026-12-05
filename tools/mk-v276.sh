#!/usr/bin/env bash
# v276: the bring-up was writing to a channel that never answered.
#
# Three fixes, all measured on the handset in one session (13.23).
#
# 1. `at_open_live`. /tmp/modem-at.log on v274 shows the bring-up's FIRST command
#    -- AT+PSBEARER=1 -- already silent, and 109 silent exchanges after it, while
#    the same descriptor received +ECSQ/+EIWLPL/+CSCON URCs the whole time. The
#    channel opened, carried unsolicited traffic, and never returned a solicited
#    reply. Every gate downstream (attach poll, APN writes, EAPNACT, CIREG) was
#    written into a dead pipe, which is how a boot can log a complete bring-up
#    with no bearer, no registration, and cause = 31 forever. Opening is not
#    evidence: `AT` is sent and its OK must come back, otherwise the descriptor is
#    closed (which makes the mux rebuild the channel) and reopened, six tries.
#
# 2. The IMS activation order. Measured, both directions:
#      table unlocked -> EAPNSET +CME ERROR: 5841, EAPNACT runs
#      table locked   -> EAPNSET OK,               EAPNACT +CME ERROR: 5841
#    so edits need AT+EAPNLOCK=1 and activation needs it RELEASED. v275 locked,
#    wrote, and activated without unlocking -- its own bug. With the unlock in
#    place, on a live default bearer (+CGACT: 0,1), EAPNACT returned
#
#      +CGEV: ME PDN ACT 2
#      OK
#
#    the first IMS bearer this project has ever brought up from the AP side.
#
# 3. `ims_ensure` runs on the radio poll timer instead of once at t+30 s, because
#    activation needs PS attach and attach lands when the network says so. It
#    checks +CGATT? and +CGACT? first, so once the bearer is up it costs two reads.
#    It no longer assumes cid 1: with data on 0 the modem assigned the ims bearer
#    cid 2, and any active cid above 0 is accepted.
#
# What this does NOT fix, and why the flash is still worth it: with the bearer
# live, IMSMMD still reports pdn_count=0 (through trans_id 22), so IMCB still gets
# cause = 31. pdn_count counts interfaces the MODEM's IMS agent created, and the
# modem still never originates +EIMSPDN: "notify" or +EIAREG: ME ATTACH -- both
# absent even after AT+EIMSRCS=0,0 was sent by hand (which did make it announce
# +EIWLPL: "notify","ims",1,1,1). The remaining gate is modem-side IMS
# provisioning, not AP code.
#
# Also carried: every sysfs-class node chmod 0666 (the umask made /dev/ccci_imsc
# 0644 for a uid-1000 daemon with an empty group list, which closed IMCB's modem
# channel entirely), and the gadget console retries forever at a slow rate instead
# of stopping after 240 attempts -- that hard stop is why the phone came back from
# an overnight idle session with a working UI and no COM port at all.
#
set -e

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v196.img
DTB=$REPO/build/dtb.v221.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v276.img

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
