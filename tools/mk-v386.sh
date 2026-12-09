#!/usr/bin/env bash
# v386: arm the wake alarm after the display is down, and time the power-down.
#
# THE MEASUREMENT that sent this build out. On v385, with the display pair wired
# into the nap, `idle 20` produced:
#
#     suspend: ok=0 fail=1 early=0 naps=0 last=alarmtimer
#
# The phone survived and the display came back, so the freeze is fixed, but it
# never actually slept. `last_failed_dev` names the device whose suspend failed,
# and the reason is in kernel/time/alarmtimer.c:
#
#     if (ktime_to_ns(min) < 2 * NSEC_PER_SEC) {
#             __pm_wakeup_event(ws, 2 * MSEC_PER_SEC);
#             return -EBUSY;
#     }
#
# The alarmtimer device aborts the suspend when the soonest alarm is under two
# seconds away -- and it is reached late in device suspend. v385 armed the RTC
# alarm *before* starting that sequence, so by the time the alarmtimer device was
# reached, most of the twenty seconds were already gone and the remaining two
# tripped the abort. Nothing was wrong with the display, the wake sources or the
# RTC; the countdown was simply started too early.
#
# The fix is ordering: power the display down first, arm the alarm from a clock
# read *after* that, then write "freeze". The nap length now measures the part
# that is actually spent asleep instead of including the setup.
#
# This build also times the display power-down and prints a line when it costs
# more than half a second. That one number matters: an 18 s stall before every
# nap would be 6 % of a five-minute cycle spent awake at over a hundred
# milliamps, which is enough on its own to make "days off one charge" false even
# though every counter says suspend is working. If the line never appears, the
# setup is effectively free and the nap is the only cost.
#
# ---------------------------------------------------------------------------
# v385: v384's display pair, plus the console bug that hid it.
#
# v384 went onto the handset and `dispoff` answered with nothing. The phone was
# fine (`stat` and `power` both replied) but the two display commands were silent,
# which initially looked like the ioctl wedging the console. It was not the
# driver at all: the branch compared the command with `==`, and the line arrives
# with its trailing CR still attached. `cmd_is` exists for exactly that reason --
# it accepts ' ', '\t', '\n', '\r' or NUL as the word boundary -- and every other
# command in the dispatcher uses it. The exact compare therefore never matched,
# fell through to the unknown-command case, which prints nothing by design, and
# the test result was indistinguishable from a hang.
#
# Fix: `cmd_is(cmd, b"dispoff")` / `cmd_is(cmd, b"dispon")`. Both are now also in
# `help`, so the next person can see they exist instead of guessing.
#
# Nothing about the suspend path changed from v384 -- that part never ran, so it
# is still untested on hardware. The v384 notes below are still the reason this
# version exists.
#
# ---------------------------------------------------------------------------
# v384: the display has to be told to sleep, and told to wake up.
#
# THE REPORT: "after sleep wake, its stuck and frozen on the display, wont do
# anything so im rebooting". The same failure had already shown up once as a dead
# console after `idle 60`, and it was written off as a USB problem at the time.
# It is not USB. Both are one bug in this kernel's display resume.
#
# THE ROOT CAUSE, from the kernel source (video/mt6739/videox/mtkfb.c):
#
#     static int mtkfb_suspend(struct device *pdev, pm_message_t mesg)
#     {
#             ovl2mem_wait_done();          /* wait for a writeback */
#             return 0;
#     }
#
#     static int mtkfb_resume(struct device *pdev)
#     {
#             MTKFB_LOG("[FB Driver] mtkfb_resume()\n");
#             return 0;                     /* and that is all */
#     }
#
# So the system-PM resume for the display is a log line. The DSI link, the OVL
# and the panel are never re-initialised -- the code that does that work lives in
# primary_display_resume(), reached only from mtkfb_blank(FB_BLANK_UNBLANK) or
# from the private MTKFB_POWERON ioctl. Nothing in this OS ever called either, so
# every suspend left the display engine stalled on the buffer it was holding when
# the SoC went down, and the glass kept that frame. That is "frozen".
#
# docs/POWER.md has said for weeks that writing 4 to /sys/class/graphics/fb0/blank
# REBOOTS this kernel, which is why nothing here used the blank path. That
# measurement is real but it is not the only door:
#
#     #define MTKFB_POWERON   MTK_IO(12)      ->  _IO('O', 12)  = 0x4F0C
#     #define MTKFB_POWEROFF  MTK_IO(13)      ->  _IO('O', 13)  = 0x4F0D
#
# These are the pair Android's display HAL uses to blank and unblank the panel,
# and they call primary_display_suspend()/resume() directly -- not through
# fb_blank, and without mtkfb_early_suspend(). Both handlers are guarded
# ("already sleep, skip" / "still in POWERON"), so neither is harmful twice.
#
# WHAT THIS BUILD DOES:
#   1. `suspend_for()` powers the display down before writing "freeze" and back up
#      after the resume, so a nap is a real display suspend rather than half of
#      one. A failure logs one line naming which half failed.
#   2. `dispoff` and `dispon` on the console test the same pair with NO suspend
#      involved, so the ioctl can be proven safe while the phone is awake and the
#      console is right there. Test this first: `dispoff` should blank the panel,
#      `dispon` should bring the same frame back.
#   3. The chime guard from v383 is included: one flap owns the PCM, and a repeat
#      inside 400 ms is hinge chatter, not a hand. That is the double close, and
#      two writers on one PCM is also the crackle.
#
# THE BATTERY CONSEQUENCE, which is not a side effect but the point: the largest
# remaining standby drain in docs/POWER.md was the DSI scanning a 307 KB
# framebuffer ~60 times a second with the glass dark, all night. A powered-down
# panel stops it. The freeze fix and the last big saving are the same change.
#
# WHAT TO WATCH, IN THIS ORDER:
#   1. `dispoff`            -> panel goes dark, phone stays alive
#      `dispon`             -> the same frame comes back, no reboot
#   2. `idle 20`            -> after ~20 s the display is BACK, not frozen; the
#                              console answers, and suspend_stats/success is +1
#   3. `idle auto`          -> "kept across reboots", then a real close/open cycle
#   4. a nap that was cut short must still come back, display included
#
# IF `dispoff` REBOOTS THE PHONE, then fb_blank's failure lives in this path too.
# Do not arm `idle auto` in that case; the display cannot be suspended on this
# kernel without a kernel patch, and that is the next job -- not another layer of
# userspace guesses.

set -e

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v378.img
DTB=$REPO/build/dtb.v221.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v386.img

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

# Both binaries are pinned. /vortex carries v386's resume fix (the backlight is
# re-asserted and the front page is forgotten after the display is re-initialised)
# on top of v383's flap guard (one PCM owner).
WANT_FB=11bc9d391ee2548d1cef495028fc17a7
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

# --- v386: the display pair must actually be in the shipped init -------------
#
# These strings are the only proof from here that the suspend path calls the
# display ioctls at all. Without them an image still suspends exactly the way
# v381 did, and the phone freezes again -- which is the bug this version exists
# to fix, so it must not be possible to ship a build that lacks them.
for lit in \
	"display did not power down for the nap" \
	"display POWERON failed after the nap" \
	"display off (MTKFB_POWEROFF accepted)" \
	"display on (MTKFB_POWERON accepted)"
do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v386's display pair is not in it" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# The two ioctl numbers are `_IO('O', 12)` and `_IO('O', 13)`, which the compiler
# folds into immediate stores, so they cannot be grepped. The messages above are
# what prove the code path; the numbers are checked at the source level instead.
if ! grep -q 'MTKFB_POWERON: usize = 0x4F0C' "$REPO/os/src/init.rs"; then
	echo "init.rs has lost MTKFB_POWERON = 0x4F0C" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'MTKFB_POWEROFF: usize = 0x4F0D' "$REPO/os/src/init.rs"; then
	echo "init.rs has lost MTKFB_POWEROFF = 0x4F0D" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v386: the nap must arm its alarm AFTER the display is down --------------
#
# The v385 failure was an ordering bug that no counter could distinguish from a
# wakeup-source problem: the alarm was armed before device suspend started, so
# the alarmtimer device saw under two seconds left and returned -EBUSY. These two
# checks are the only evidence in a built image that the reordering is present.
if ! grep -aq -- "display power-down took " "$FRESH"; then
	echo "the init in the ramdisk cannot report a slow display power-down -- v386's timing is missing" >&2
	rm -rf "$CHK"
	exit 1
fi
# Compare line numbers rather than trusting a reader: the alarm write must come
# after the display power-down in the source, or the -EBUSY abort comes back.
disp_ln=$(grep -n 'let disp = display_power(false)' "$REPO/os/src/init.rs" | head -1 | cut -d: -f1)
arm_ln=$(grep -n 'let wake_at = now + secs' "$REPO/os/src/init.rs" | head -1 | cut -d: -f1)
if [ -z "$disp_ln" ] || [ -z "$arm_ln" ]; then
	echo "cannot locate the nap ordering in init.rs (disp=$disp_ln arm=$arm_ln)" >&2
	rm -rf "$CHK"
	exit 1
fi
if [ "$arm_ln" -lt "$disp_ln" ]; then
	echo "REGRESSION: the wake alarm is armed before the display is powered down (arm line $arm_ln < disp line $disp_ln)" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v385: both commands must actually dispatch ------------------------------
#
# v384 shipped these strings and they never printed, because the dispatch used
# `==` against a line that still carried its CR. The unmistakable proof that the
# fix is in this init is the help line, which only lists them if they exist:
# if the branch or the help entry regresses, this fails at packaging time rather
# than as another silent console test on the handset.
if ! grep -aq -- "dispoff, dispon" "$FRESH"; then
	echo "the init in the ramdisk does not list dispoff/dispon in help -- v386's dispatch fix is missing" >&2
	rm -rf "$CHK"
	exit 1
fi
# The bug was an exact compare; make sure the fixed form is what the source says.
if ! grep -q 'cmd_is(cmd, b"dispoff") || cmd_is(cmd, b"dispon")' "$REPO/os/src/init.rs"; then
	echo "init.rs has lost the cmd_is() dispatch for dispoff/dispon" >&2
	rm -rf "$CHK"
	exit 1
fi
if grep -q 'cmd == b"dispoff"' "$REPO/os/src/init.rs"; then
	echo "REGRESSION: dispoff is compared with == again, so the trailing CR will not match" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- carried-forward pins ---------------------------------------------------

for lit in "idle auto armed" "lid wake: yes" "lid wake: NO" "suspend refused"; do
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
