#!/usr/bin/env bash
# v383: one flap, one player. The double close and the crackle are the same bug.
#
# THE REPORT: "it makes a double close sound, and then it opens just fine, but it
# is still crackling audio."
#
# The double is the clue that explains the crackle, which has survived three
# earlier attempts. Both come from the same place: more than one player can own
# the PCM at once.
#
# WHERE THE SECOND TRIGGER COMES FROM. The chain starts at the driver, and it is
# dual-edge with a 25 ms settle:
#
#     lid_irq_thread():  msleep(25); level = lid_level(); report if changed
#
# A magnet crossing a hall sensor does not produce one clean edge. If the pad
# oscillates 0 -> 1 -> 0 while the magnet settles, the driver faithfully reports
# shut, open, shut. Userspace cannot safely drop those: a real flip must never be
# missed, and "opened it and the display won't wake" is the worst bug this phone
# has had. Measured evidence for the double is the sound itself -- one gesture
# cannot produce two chimes any other way, because both userspace hinge paths
# (the /dev/mem pad poll and the HALL input node) act only on a real change of
# `shut`, and the pad poll stands down entirely once a HALL event has been seen.
#
# WHY THAT ALSO CRACKLES. Two `vxplay` processes on one PCM device is not a mix:
# the driver hands each period to the DMA in turn, so two writers interleave
# their periods. That is heard as crackle -- and only on a flap, which is exactly
# the report. Nothing prevented it: `flap()` forked a player and kept no pid, and
# its `reap()` only collects whatever has already exited.
#
# THE FIX, in `chime::flap`:
#   1. The flap's pid is remembered, and liveness is checked with
#      wait4(pid, WNOHANG) -- which also reaps it, so no zombie and no wasted
#      120 ms grace period on the UI thread.
#   2. A repeat inside FLAP_MIN_GAP_MS (400 ms) is dropped. That is below the
#      quickest deliberate flip a hand can make and far above a settling magnet,
#      so a real close-then-open still sounds and hinge chatter does not.
#   3. A *real* second flap while the first is still sounding now ends the old
#      player with SIGTERM (its own handler ramps the last period down) instead
#      of letting two players share the device.
#
# WHY 400 ms AND NOT A STATE DWELL IN THE UI. Rejecting a hinge *transition*
# would have been the other way to fix this, and it is the dangerous one: if the
# rejected transition is the OPEN, the panel stays dark and the phone looks dead.
# The audio is allowed to coalesce; the hinge state is not.
#
# WHAT TO WATCH:
#   close the lid once      -> exactly one close sound
#   open it                 -> one open sound, clean
#   close and open quickly  -> both sounds, still no crackle
#   close/open a few times  -> no "double close", no crackle on any of them
#
# IF A DOUBLE IS STILL AUDIBLE, the next step is the driver: require the level to
# agree across two reads and refuse a reversal within ~150 ms of the last report,
# so the chatter never reaches userspace at all. That needs a kernel rebuild, so
# it is not in this image.

set -e

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v378.img
DTB=$REPO/build/dtb.v221.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v383.img

for f in "$KERNEL" "$DTB" "$RD"; do
	[ -f "$f" ] || { echo "missing $f" >&2; exit 1; }
done

k=$(md5sum "$KERNEL" | cut -d' ' -f1)
echo "kernel: $k $(stat -c%s "$KERNEL") bytes"
if [ "$k" != "f14e2c4b19382d5aab38e4e9e64477c2" ]; then
	echo "UNEXPECTED kernel (want f14e2c4b...)" >&2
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

if [ ! -x "$CHK/vxsuper" ]; then
	echo "RAMDISK MISSING /vxsuper: super will not map, /system and /vendor will be empty" >&2
	rm -rf "$CHK"
	exit 1
fi

# The display binary changes on purpose in this build: it is where the flap guard
# lives. v382's pin was 3c84526a5e22f1970b7d888b482bba7d.
WANT_FB=2e8c662d40a268c5a568eb17bd769f6f
got=$(md5sum "$CHK/vortex" | cut -d' ' -f1)
echo "display: /vortex $got"
if [ "$got" != "$WANT_FB" ]; then
	echo "DISPLAY CHANGED: /vortex is $got, want $WANT_FB" >&2
	rm -rf "$CHK"
	exit 1
fi

WANT_VXPLAY=f2c76d5a4196fa59ceb74924c437adbf
got=$(md5sum "$CHK/chime/vxplay" | cut -d' ' -f1)
echo "chime player: /chime/vxplay $got"
if [ "$got" != "$WANT_VXPLAY" ]; then
	echo "PLAYER CHANGED: /chime/vxplay is $got, want $WANT_VXPLAY" >&2
	rm -rf "$CHK"
	exit 1
fi

# The flap guard is control flow, not a string, so WANT_FB is the pin that proves
# it shipped. What can be checked is that the ramp-down path the guard relies on
# to end an overlapping player is still present in the same binary.
if ! grep -aq -- "flip_close" "$CHK/vortex"; then
	echo "the display has no flip_close reference -- the chime path is gone" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- still-required history pins, carried forward ----------------------------

for lit in \
	"idle auto armed" \
	"lid wake: yes" \
	"lid wake: NO" \
	"suspend refused" \
	"woken early, nap "
do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- standby is not in it" >&2
		rm -rf "$CHK"
		exit 1
	fi
done

for lit in "kept across reboots" "no writable nvdata" "/mnt/vendor/nvdata/vortex/idle-auto"; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- the nvdata marker is not in it" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
if grep -aq -- "no /data to keep it in" "$FRESH"; then
	echo "REGRESSION: the init still claims /data can hold the marker" >&2
	rm -rf "$CHK"
	exit 1
fi

if ! grep -aq -- "speech-param" "$FRESH" && ! grep -aq -- "loudspeaker" "$FRESH"; then
	echo "the init in the ramdisk has no parameter-unit path" >&2
	rm -rf "$CHK"
	exit 1
fi

for lit in "INCOMING CALL" "MISSED CALL" "END CALL" "/chime/ring.wav" "/tmp/call-state"; do
	if ! grep -aq -- "$lit" "$CHK/vortex"; then
		echo "the display in the ramdisk has no '$lit'" >&2
		rm -rf "$CHK"
		exit 1
	fi
done

for lit in "SETTINGS" "BRIGHTNESS" "RINGTONE" "/chime/ringtones" "/data/local/tmp/vx-ringtone"; do
	if ! grep -aq -- "$lit" "$CHK/vortex"; then
		echo "the display in the ramdisk has no '$lit'" >&2
		rm -rf "$CHK"
		exit 1
	fi
done

for tone in continental bell marimba granvals beep; do
	if ! grep -aq "chime/ringtones/$tone.wav" "$RD"; then
		echo "the ramdisk has no $tone.wav" >&2
		rm -rf "$CHK"
		exit 1
	fi
done

for tone in flip_open:8e93cde96751ffc3005205c43ec2ac6c flip_close:aa641974d1841310a475fcb05e9a36e6; do
	f=${tone%%:*}
	want=${tone##*:}
	got=$(md5sum "$CHK/chime/$f.wav" 2>/dev/null | cut -d' ' -f1)
	if [ "$got" != "$want" ]; then
		echo "the ramdisk carries the wrong $f.wav ($got)" >&2
		rm -rf "$CHK"
		exit 1
	fi
done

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
want = 25165824
if len(d) < want:
    d += b'\0' * (want - len(d))
    open(p, 'wb').write(d)
    print("padded to", len(d), "bytes")
PY
md5sum "$OUT"
stat -c%s "$OUT"
