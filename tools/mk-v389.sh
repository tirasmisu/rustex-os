#!/usr/bin/env bash
# v389: the grey screen, the crackle, and the sliding pages.
#
# ===========================================================================
# THE GREY SCREEN. Reported: "when i opened it, the display turned grey and wont
# change".
#
# This is the DISP-01 change from v387, and it is now DISABLED. The lid cycle is
# the failing path: closing the lid took the backlight to 0, so the UI issued
# MTKFB_POWEROFF, and opening it issued POWERON to bring the panel back. POWERON
# runs primary_display_resume(), which tears the panel down and rebuilds it, and
# the rebuilt display has to be re-aimed the way boot aims it -- through
# MTKFB_META_RESTORE_SCREEN. That call only exists in the `!flip_ok` branch, and
# this handset has the flip ioctl, so after a resume nothing ever re-aimed the
# panel: it came back lit, scanning a buffer nobody had aimed it at, and no
# repaint reached it. Hence grey and frozen rather than dark.
#
# The nap path does not have this problem -- PID 1 brackets the whole device
# suspend and the UI rebuilds from the >1500 ms gap -- so the standby win is
# kept and only the awake-with-glass-dark case is given up. Both blocks are left
# in the source behind `if false &&`, so reviving it is a one-line change once
# the re-aim is added and a lid cycle is actually tested.
#
# ===========================================================================
# THE CRACKLE, and the missing ringtone. Reported: "the chimes are still
# crackling audio" and "can we add the call ringing sound to phone calls".
#
# One cause for both, found on the handset: `vxplay` never exits. It opens the
# playback PCM and blocks in write() waiting for the DMA to consume a period; if
# the audio path is not running, nothing consumes, and the process sits there.
#
#     ps -> vxplay (still alive minutes later, holding the PCM)
#     kill -9 580 -> "killed 0"  (a D-state task cannot be signalled at all)
#
# That is why no timeout inside the player could have saved it: a process in
# uninterruptible sleep does not run handlers. The fix is to not block -- the
# PCM is now opened O_NONBLOCK, and a full buffer waits in a bounded 400 ms poll
# before the player gives up and releases the device. DRAIN is retried (it
# answers EAGAIN on a non-blocking fd) so the tail is not clipped, and a SIGALRM
# deadline remains as a backstop for the ioctls.
#
# The audible consequence was that every flap or ring pass left a wedged player
# behind. The next one then either shared the PCM with it -- two writers
# interleaving periods is exactly the crackle -- or had to SIGKILL the previous
# one mid-waveform. The ringtone fell back to the motor because a stuck player
# never reported itself as failed. All of that follows from the hang.
#
# ===========================================================================
# SLIDING PAGES, and up/down no longer paging.
#
# Left/right on the clock page now slides horizontally in the direction pressed
# (220 ms, eased). The page being left is frozen out of FRAME -- the buffer the
# last painted frame was built in, so it is the exact image on the glass -- and
# the page being entered is drawn normally. Each transition frame is therefore
# one draw plus one band copy of the outgoing image, not two draws: two full
# draws would be ~38 ms and could not hold 33 ms.
#
# Up/down no longer open or leave the page. On the clock page they now do
# nothing at all; paging is left/right only. The capability is untouched -- OK
# still opens the menu from the clock page, BACK still returns, and the menu
# list still uses up/down.
#
# ===========================================================================
# Carried forward from v388: the orbit speed is a property of the clock
# (DRIFT_STEPS_PER_SEC) with the travel per step scaled by ORBIT_NUM/ORBIT_DEN,
# so smoothness and speed are tuned separately, and the paint rates are 33 ms
# fast / 50 ms throttled with the throttle skipped while charging.
#
# WHAT TO CHECK ON THE HANDED-ON PHONE, in order:
#   1. Open and close the lid several times: the screen must come back every
#      time, with the clock and orbs, never grey.  <-- the regression
#   2. Close and open the lid: the flap chime should be clean, with no crackle
#      and no double sound.
#   3. `ps` after a few flaps: no `vxplay` left running.
#   4. Ring the phone from another handset: it should ring through the
#      loudspeaker, not just vibrate. Test with ringer set to Sound.
#   5. Left/right on the clock page: a smooth slide, correct direction both ways,
#      and no slide when pressing up/down.
#
# ===========================================================================
# v388: the orb motion is a clock, not a frame count.
#
# WHAT THE HANDED-ON PHONE REPORTED, twice:
#
#   on v387: "the orbs are smooth and fast but too fast, but then it starts lagging"
#   on that: "i liked how smooth the orbs were moving though, but it was too fast"
#
# Both halves are one design mistake seen from two sides. The drift speed was
# expressed in *painted frames* -- one step per frame in the fast mode, three in the
# throttled one -- so it only stayed constant while both modes hit their nominal
# rate, and v387 is the first build where they do. That raised the drift speed by
# the same factor it raised the frame rate:
#
#   TOO FAST. The fast mode now really runs 30 steps a second instead of the ~20 the
#   handset had always managed, because "30 fps with one step" was never reached
#   before. The orbs did not become faster; they finally became as fast as the code
#   had always asked for.
#
#   THEN LAGGING. After three seconds the throttle drops to 100 ms, i.e. 10 distinct
#   positions a second. Nothing had ever actually run at that rate, and 10 fps is
#   below where slow drift reads as motion.
#
# The two are separable, and this build separates them. The step *rate* is now
# derived from elapsed milliseconds (DRIFT_STEPS_PER_SEC), so it is a property of
# the clock, not of the paint rate. That leaves speed and smoothness on separate
# knobs:
#
#   SMOOTHNESS = how many distinct positions a second the eye is given = 30/s,
#   unchanged from v387, because that is the part that was liked.
#
#   SPEED = step rate x step size, and the step size is now ORBIT_NUM/ORBIT_DEN
#   (2/3) of what it was, in ui.rs. Two thirds of the travel per step puts the
#   drift back at the pace it had before v387, which is the pace that was fine.
#
# The paint rates are set for smoothness alone: 33 ms (30 fps) fast, one drift step
# per pass, and 50 ms (20 fps) throttled -- still a third fewer paints than the fast
# mode, but on the smooth side of the edge 10 fps fell off. Because the accumulator
# carries the remainder, a 20 fps pass steps once or twice and the *speed* is
# identical in both modes.
#
# The throttle is also skipped entirely while charging: a phone on a cable is not
# paying for those frames out of a 2946 mAh pack, so there is nothing to buy by
# making the screen worse.
#
# Net battery effect is still a saving. The animated backdrop is ~18.9 ms of work
# per frame (POWER.md measures 56.6 % of a core at 33 fps), so 30 fps is ~57 % of a
# core (unchanged from v387) and 20 fps is ~38 %, and the previous padding that made
# the rates unreachable was buying neither smoothness nor power.
#
# Still worth checking on the handset, in order:
#   1. Motion should be as smooth as v387 and back to the slower, calmer pace.
#   2. Unplug it and leave the screen idle: after 3 s it drops to 20 fps with the
#      same speed -- a little less fluid, never stuttery.
#   3. Screen off, then a key: panel comes back, no black screen.
#   4. `idle 20` then `power`: ok= still climbs.
#
# ===========================================================================
# v387: the battery-efficiency pass, from the audit in build/power-audit.md.
#
# Two agents worked this in parallel on disjoint files, plus the orb-stutter bug
# report. Everything below is a userspace change only -- kernel and DTB are
# byte-identical to v386.
#
# THE v387 BUG REPORT: "the display screen with the moving orbs is lagging upon boot
# until you make a menu change".
#
# Not one bug but two, and neither was a missing warm-up cache:
#
#   1. The three-second fast window was being spent before the first frame. It was
#      anchored to process start, and /vortex is forked at the very end of bring-up
#      to compete with the eight-exec audio teardown, so the first frame a person
#      saw was already the throttled one. A key press re-anchored it, which is
#      exactly the reported "fixes itself when you change a menu setting".
#   2. The throttled path never reached the 10 fps it claimed. POWER.md measures
#      the animated backdrop at 56.6 % of a core at 33 fps, i.e. ~18.9 ms of work
#      per frame, and the loop added a fixed 100 ms sleep on top and then gated the
#      paint on a 100 ms bucket. Periods of 100 ms and ~119 ms differ by a few
#      percent, so jitter pushed two passes into one bucket, that pass dropped its
#      paint and the gap became two periods. The real rate was ~8 fps and uneven,
#      which is what "lagging" is. The fast path hid the same defect because its
#      sleep (30 ms) was shorter than its bucket (33 ms), so it never skipped.
#
# Fixed by anchoring the fast window to the first painted frame (and restarting it
# after a stall), sleeping until the next frame boundary instead of for a fixed
# interval, and not gating paints while animating. The 30 -> 10 fps throttle --
# which is the measured battery win -- is untouched and now actually achieved.
#
# ===========================================================================
# DISP-01, the largest remaining standby drain in the audit.
#
# The v384-v386 display power pair was wired only inside a hardware nap. So the
# DSI went on scanning 307 KB at ~60 Hz behind a dark LED whenever the AP was
# awake: on a charger, during a call, before the first nap, and always on a build
# with `idle auto` unarmed -- which is the default. The UI now issues POWEROFF on
# the backlight-0 edge and POWERON before the backlight write on the way back (the
# order matters: primary_display_resume() re-makes the panel, so a level written
# first is lost). Both ioctls are idempotent, so this composes with PID 1's nap
# path without either side knowing what the other did.
#
# ===========================================================================
# PID 1: one write per line, and the boot-only diagnostics stop repeating.
#
# `emit()` wrote every fragment to two sinks and mirrored it to /dev/kmsg, so a
# status line made of ~25 number fragments cost 60-80 write(2) plus a printk
# record per fragment. Lines are now assembled in a 1024-byte static buffer and
# written once per sink. `logd_emit` did 5-7 writes per vendor log line and an
# 11-probe substring scan; it now does one write from a 2 KB stack buffer and a
# first-byte dispatch. `status_emit` re-walked /sys/class/block, /sys/class/mmc_host
# and /dev/block with getdents64 every 10 s to print whether storage came up, which
# cannot change after boot; the walk is cached and only a failure is re-probed.
#
# Voltage and current now sample at 60 s instead of 10 s (three PMIC ADC channels,
# the most expensive reads in the pass); capacity and status stay at 10 s. The
# duplicate `battery/temp` read in the thermal guard is gone -- it is passed in.
#
# ===========================================================================
# Unbounded tmpfs logs, which were a leak as much as a drain.
#
# /tmp/logd.log was opened O_APPEND once and never capped. rild's signal-strength
# lines alone are ~17 MB/day of RAM that cannot be reclaimed. All three logs are
# now capped by one helper (logd 2 MB, boot log 2 MB, keeper 256 KB) which
# truncates and writes a marker. logd.log is only truncated when no call is live
# and nothing is ringing, because call detection reads that file and a truncation
# mid-call could drop an incoming-call record. Every offset reader resets when the
# file is shorter than its offset; the UI's read_log already re-opens and seeks
# from SEEK_END, so it was safe without a change.
#
# ===========================================================================
# The codec is no longer left powered after a chime or a call.
#
# `audio_idle` ran exactly once at boot. A flap or call whose teardown was missed
# left an amplifier switch on for the rest of the uptime. It is now re-asserted
# every 60 s when no call is live and nothing is ringing, in a forked child so the
# eight mixer controls with their 3 s ceilings cannot stall PID 1.
#
# ===========================================================================
# Also in this build
#
# RUST-01: the hand-written memcpy/memset/bcmp were byte-at-a-time and they are the
# crate-wide symbols, so every slice copy in the UI process paid for it. They now
# have an aligned word body (destination-aligned head, read_unaligned body, byte
# tail). Verified in the disassembly that LLVM did not turn the body back into a
# self-call to memcpy, which would be infinite recursion at boot.
#
# WAKE-06: a live call used to refresh last_key_ms on every pass, which pinned the
# UI at 25 Hz and a full repaint for the whole call. Calls no longer count as user
# activity; the call screen gets a 250 ms poll and a 1 Hz frame tick so its MM:SS
# still advances.
#
# WAKE-02/05: the dark idle poll is 5 s instead of 1 s (input and hinge are event
# fds, so nothing needed the 1 Hz wake), and the chime/ringer state is refreshed on
# the key event that can change it instead of by 7,200 opens an hour.
#
# WHAT TO CHECK ON THE HANDED-ON PHONE, in order:
#   1. Boot: the orbs run smoothly from the first frame, with no key needed.
#   2. After ~3 s untouched they settle to a calmer rate. That is deliberate; the
#      motion speed is preserved by stepping three times per painted frame.
#   3. Screen off, then a key: the display comes back, backlight lit, no black
#      screen. This is the POWERON-before-backlight ordering.
#   4. `log` on the console: still readable, and no `--- truncated ---` at boot.
#   5. `idle 20`, then `power`: ok= must still climb, as in v386.
#   6. Close and open the lid: chime still plays, no crackle, no double sound.
#   7. A call still rings, answers and hangs up (AUDIO-03 must not cut its audio).
#
# ===========================================================================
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
OUT=$REPO/build/boot_A.v389.img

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

# Both binaries are pinned. /vortex carries v389's UI work (display power on the
# backlight edge, the orb frame pacing, word-width memcpy) on top of v384's resume
# fix and v383's flap guard; /init carries the logging and sampling work.
WANT_FB=07db7ff42df662e4f0c94184f7bf2d49
got=$(md5sum "$CHK/vortex" | cut -d' ' -f1)
echo "display: /vortex $got"
if [ "$got" != "$WANT_FB" ]; then
	echo "DISPLAY CHANGED: /vortex is $got, want $WANT_FB" >&2
	rm -rf "$CHK"
	exit 1
fi

WANT_VXPLAY=4653fb48742a3f58b8d5dc6437503902
got=$(md5sum "$CHK/chime/vxplay" | cut -d' ' -f1)
echo "chime player: /chime/vxplay $got"
if [ "$got" != "$WANT_VXPLAY" ]; then
	echo "PLAYER CHANGED: /chime/vxplay is $got, want $WANT_VXPLAY" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v389: the display pair must actually be in the shipped init -------------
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
		echo "the init in the ramdisk has no '$lit' -- v389's display pair is not in it" >&2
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

# --- v389: the nap must arm its alarm AFTER the display is down --------------
#
# The v385 failure was an ordering bug that no counter could distinguish from a
# wakeup-source problem: the alarm was armed before device suspend started, so
# the alarmtimer device saw under two seconds left and returned -EBUSY. These two
# checks are the only evidence in a built image that the reordering is present.
if ! grep -aq -- "display power-down took " "$FRESH"; then
	echo "the init in the ramdisk cannot report a slow display power-down -- v389's timing is missing" >&2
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
	echo "the init in the ramdisk does not list dispoff/dispon in help -- v389's dispatch fix is missing" >&2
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

# --- v389: the regression guards -------------------------------------------
#
# v387 wired the panel power pair into the UI's backlight block. That is what
# produced the grey, frozen screen on lid open, so v389 leaves both blocks in the
# source but unreachable. These assertions fail if it is switched back on without
# the re-aim being fixed first -- which is precisely the mistake that shipped.
if ! grep -q 'if false && want != 0 && (panel_powered_down || panel_reassert)' "$REPO/os/src/main.rs"; then
	echo "REGRESSION: the UI powers the panel back on again -- lid open goes grey" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'if false && want == 0 && (!panel_powered_down || panel_reassert)' "$REPO/os/src/main.rs"; then
	echo "REGRESSION: the UI powers the panel down again -- lid close leaves a grey screen" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- the audio hang --------------------------------------------------------
#
# The crackle was a wedged vxplay holding the PCM, and it was wedged because the
# descriptor blocked. A blocking open here is the whole bug, so guard it in the
# source and in the binary that actually went into the ramdisk.
if grep -q 'fd = open(dev, O_WRONLY | O_CLOEXEC);' "$REPO/tools/vxplay.c"; then
	# Three remain, all in the diagnostic modes (--probe and friends), which
	# open a device only to ask it about itself and never stream a sound. The
	# playback path must be non-blocking, so the count is pinned: a fourth
	# means a streaming path was made blocking again.
	n=$(grep -c 'open(dev, O_WRONLY | O_CLOEXEC)' "$REPO/tools/vxplay.c")
	if [ "$n" -ne 3 ]; then
		echo "REGRESSION: $n blocking PCM opens (want 3 diagnostics), so a player can wedge in write()" >&2
		rm -rf "$CHK"
		exit 1
	fi
fi
for sym in 'O_NONBLOCK' 'bounded_drain' 'POLL_MS' 'on_alarm'; do
	if ! grep -q "$sym" "$REPO/tools/vxplay.c"; then
		echo "vxplay.c has lost $sym -- the player can wedge again" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# And the source must differ from what v388 shipped, or the ramdisk is stale.
if [ "$WANT_VXPLAY" = "f2c76d5a4196fa59ceb74924c437adbf" ]; then
	echo "the pinned vxplay is v388's, which still blocks" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- the sliding pages -----------------------------------------------------
#
# The snapshot buffer and the eased progress are the two halves of the slide; a
# build with only one of them draws a tear instead of a transition.
for sym in 'SLIDE_A' 'SLIDE_MS' 'slide_active' 'slide_dir'; do
	if ! grep -q "$sym" "$REPO/os/src/main.rs"; then
		echo "main.rs has lost $sym -- the page slide is missing" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# Up/down must not page any more. This is the exact behaviour the request was
# to stop using -- not to delete, which is why hpage still exists and OK/BACK
# still move it.
if ! grep -q 'PAGE-UP-DOWN-DISABLED' "$REPO/os/src/main.rs"; then
	echo "main.rs: the up/down paging removal is gone, so check the gesture" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- carried forward from v387/v388 ---------------------------------------

# The log cap: the marker literal only exists if cap_log() is compiled in.
if ! grep -aq -- "--- truncated ---" "$FRESH"; then
	echo "the init in the ramdisk cannot truncate a log -- MEM-01's cap is missing" >&2
	rm -rf "$CHK"
	exit 1
fi
# The line buffer: the boot log line is now assembled and written once. There is
# no literal to grep, so check the source for the buffer and its flush.
if ! grep -q 'static mut LINE: \[u8; 1024\]' "$REPO/os/src/init.rs"; then
	echo "init.rs has lost the one-write line buffer -- the syscall cut is missing" >&2
	rm -rf "$CHK"
	exit 1
fi
# The audio re-assert: a 60 s deadline that did not exist before v389.
if ! grep -q 'next_audio_idle' "$REPO/os/src/init.rs"; then
	echo "init.rs has lost next_audio_idle -- the codec is left powered" >&2
	rm -rf "$CHK"
	exit 1
fi
# The frame pacing: the fast window is anchored to a painted frame, not process
# start, and the loop sleeps to a boundary. Both names are new in v389.
for sym in 'anim_from_ms' 'IDLE_STALL_MS' 'last_paint_ms' 'DRIFT_STEPS_PER_SEC' 'drift_acc'; do
	if ! grep -q "$sym" "$REPO/os/src/main.rs"; then
		echo "main.rs has lost $sym -- the orb frame pacing fix is missing" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# The drift must not be a per-frame count again: one step per painted frame is
# what made the orbit speed follow the throttle.
if grep -q 'anim_div' "$REPO/os/src/main.rs"; then
	echo "REGRESSION: anim_div is back, so the orbit speed follows the paint rate again" >&2
	rm -rf "$CHK"
	exit 1
fi
# The speed reduction has to live in ui.rs, where the orbit phase is computed. If
# ORBIT_NUM/ORBIT_DEN is gone the drift is back to v387's "too fast".
for sym in 'ORBIT_NUM' 'ORBIT_DEN'; do
	if ! grep -q "$sym" "$REPO/os/src/ui.rs"; then
		echo "ui.rs has lost $sym -- the orb travel per step is not scaled" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# And the two paint rates must stay the ones that were chosen for smoothness.
if ! grep -q 'let anim_period: i64 = if anim_slow && !slide_active { 50 } else { 33 };' "$REPO/os/src/main.rs"; then
	echo "the animated paint periods are not the reviewed 33/50 ms" >&2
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
