# v382: the setting now lives somewhere that survives a reboot.
#
# This is the correction of v380/v381, and the mistake is worth stating plainly
# because it is easy to repeat: v380 wrote `idle auto`'s marker to
# /data/vendor/vortex/idle-auto, on the assumption that /data is persistent. It is
# not, and it never has been on this phone.
#
#   tmpfs /tmp   tmpfs rw,size=969584k
#   tmpfs /data  tmpfs rw,size=969584k
#
# The real `userdata` partition (12 GB, mmcblk0p45) is dm-default-key encrypted
# and its key is unwrapped through keymaster, which this OS does not implement. So
# init mounts a tmpfs over /data and never touches the encrypted volume. Measured
# on the handset: after a restart /data held one entry, `local` -- and `idle auto`
# had said "this boot only (no /data to keep it in)", which was true and useless.
#
# THE MARKER NOW LIVES ON nvdata.
#
#   /mnt/vendor/nvdata/vortex/idle-auto
#
# /mnt/vendor/nvdata is a real ext4 partition, mounted rw by mount_android, and it
# is where MTK keeps the modem's NVRAM. A small file in its own subdirectory does
# not touch any NVRAM entry; it is the only writable persistent filesystem this OS
# mounts. `idle off` removes it, so the way out is one command and also sticky.
#
# TWO THINGS MEASURED ON THE HAND SET WITH v381, which is why this is worth doing
# rather than abandoning standby:
#
#   1. SUSPEND WORKS. `cat /sys/power/suspend_stats/success` went 0 -> 1 across
#      `idle 20`, and the phone resumed by itself. That was the largest unknown in
#      the whole battery exercise -- docs/POWER.md warned suspend might hang this
#      SoC -- and it does not. The nap path is sound.
#
#   2. A NAP COSTS THE MODEM ITS REGISTRATION, briefly. The transcript after the
#      first resume shows the modem re-running its SIM init (`+ESIMS`, `+ICCID`,
#      `+CPMS`, `+CSCA`) and reporting `+EOPS: 0,2,"000000"` before returning to
#      310410. Note that `suspend_for` does no modem work at all -- it only arms
#      the RTC and writes `freeze` -- so this is the baseband reacting to AP
#      suspend, not something we asked for. It matters: a window where the modem
#      is not registered is a window where the network cannot page it, so an
#      incoming call during a nap may not ring. That is now an open question and
#      it needs a real call, not another guess.
#
# ALSO PORTED FROM THE v381 WORK: `mkdir` is a single-level syscall, so
# `mkdir("/data/vendor/vortex")` was failing with ENOENT because `/data/vendor`
# did not exist. `mkdir_data_vendor()` creates both levels. That also repairs
# rild's `/data/vendor/radio` and the console-wedge counter's directory, both of
# which had been silently missing.
#
# WHAT TO WATCH:
#   `idle auto`              -> "kept across reboots"
#   reboot                   -> `ls /mnt/vendor/nvdata/vortex` lists idle-auto
#   `idle off`, reboot       -> stays off
#   `idle 20`                -> suspend_stats/success +1, phone resumes
#
# STILL OPEN, AND IT NEEDS THE HANDSET: after `idle 60` the console went silent
# while USB stayed enumerated. The console child does self-heal a dead tty (it
# reopens /dev/ttyGS0 on ENODEV/EIO), so the missing half is the USB endpoint
# itself across a resume. Not addressed here -- it needs a live phone to diagnose,
# and guessing at it would be the third unverified change in a row.

set -e

REPO=/mnt/c/Users/edu09/Documents/VortexOS
OUT=$REPO/build/boot_A.v382.img

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v378.img
DTB=$REPO/build/dtb.v221.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v382.img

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

# The guarantee the user asked for: the display binary does not change by
# accident. v371 changes it on purpose -- the call screen, the incoming screen,
# the red-key hangup and the 256 volume-down key; v370's pin was
# 86eb8b4a6578d6492d92bcbe5f2d9565, v373's was d652fe70f7d49deac5ac051e94de756e.
WANT_FB=3c84526a5e22f1970b7d888b482bba7d
got=$(md5sum "$CHK/vortex" | cut -d' ' -f1)
echo "display: /vortex $got"
if [ "$got" != "$WANT_FB" ]; then
	echo "DISPLAY CHANGED: /vortex is $got, want $WANT_FB" >&2
	rm -rf "$CHK"
	exit 1
fi

# The chime player ships in the ramdisk and the whole call alerting depends on
# it, so pin it too. `--probe` is new in this build: it asks each playback PCM
# what it accepts, which is the only way to find out why `pcmC0D0p` answers
# EINVAL to every format.
WANT_VXPLAY=f2c76d5a4196fa59ceb74924c437adbf
got=$(md5sum "$CHK/chime/vxplay" | cut -d' ' -f1)
echo "chime player: /chime/vxplay $got"
if [ "$got" != "$WANT_VXPLAY" ]; then
	echo "PLAYER CHANGED: /chime/vxplay is $got, want $WANT_VXPLAY" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -aq -- "--probe" "$CHK/chime/vxplay"; then
	echo "the chime player has no --probe mode -- the PCM diagnosis build is not in it" >&2
	rm -rf "$CHK"
	exit 1
fi
# v374: the flip-sound asset itself. A ramdisk that still carries the old
# recording is the crackle, so pin the two files that go out: normalised to 0.30
# peak with 10 ms fades (tools/make-chime.py).
for tone in flip_open:8e93cde96751ffc3005205c43ec2ac6c flip_close:aa641974d1841310a475fcb05e9a36e6
do
	f=${tone%%:*}
	want=${tone##*:}
	got=$(md5sum "$CHK/chime/$f.wav" 2>/dev/null | cut -d' ' -f1)
	if [ "$got" != "$want" ]; then
		echo "the ramdisk carries the wrong $f.wav ($got) -- v374's level fix is not in it" >&2
		rm -rf "$CHK"
		exit 1
	fi
done

# --- v378: armed standby, and a hinge that can wake the SoC --------------------
#
# Everything below is new behaviour in shipped code, and each has a string that
# only exists in the new build. The point of pinning them is that this image's
# whole purpose is "the phone can sleep and still be woken by the lid"; a stale
# binary missing either half would look like the hardware refusing to wake.
# v379: the loop no longer spends ten seconds awake between naps. The proof is
# in the log line it prints when a nap runs to its alarm, because that is the
# path that now hands straight back to the next suspend.
if ! grep -aq -- "s of " "$FRESH"; then
	echo "the init in the ramdisk has no nap length line -- v379's loop is not in it" >&2
	exit 1
fi
for lit in \
	"idle auto armed" \
	"lid wake: yes" \
	"lid wake: NO" \
	"suspend refused" \
	"woken early, nap "
do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v378's standby is not in it" >&2
		exit 1
	fi
done

# The resume repaint is control flow, not a string, so WANT_FB covers it.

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
for lit in EIMSRCS EIMSGEO resellermht "pull: size=" "IMS daemons started before rild" ptytest "rdwr|noctty|nonblock" "holding /dev/radio/pttyims open" boot-steps muxd-alive imcb-alive "mux channels are up" "binder probe" "stat: " "usage: stat /path" "imsact" "/tmp/imsact.log" "ims_ctx_up=" "mux attempt " "cycling it back on" "ims EAPNACT: " "refused, trying CGDCONT/CGACT" "radio sequence owns the modem" "pcs: tcp " "default PDN activated with CGACT=1,0" "ttyGS0 not ready, retrying" "reg: REGISTER to " "--- response ---" "reg: no IMSI" "Security-Client: ipsec-3gpp" "reg: bind " "raw: verdict=" "gadget bind failed; serving ttyGS0 anyway"; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no $lit -- v263's changes are not in it" >&2
		exit 1
	fi
done

# v332's bearer fix: the "leave a healthy bearer alone" guard and the cid-2-only
# clear have to be in the shipped init, or this image cannot answer the question it
# exists for ("does the IMS bearer survive a whole boot?").
for lit in "up from our own activation, leaving it alone" "cleared pre-existing cid 2"; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v332's bearer fix is not in it" >&2
		exit 1
	fi
done

# v332's only new command is the ICMPv6 echo, which is what separates "the P-CSCF
# refused" from "this bearer answers nothing". If the literal is missing, this
# image cannot answer the question it was built for.
if ! grep -aq -- "ping6: target " "$FRESH"; then
	echo "the init in the ramdisk has no ping6 -- v332's probe is not in it" >&2
	exit 1
fi

# v332's fix is that provisioning is one-shot and the keeper repairs attach. Both
# are new behaviour in the shipped init, and a build that silently lacks them would
# look like the fix failed on the handset.

# v332's changes are all in the IMS provisioning path, and each has a literal.
# A build missing any of them would look like the fix failed on the handset.
for lit in \
	"profile written as the vendor literal (IPV4V6)" \
	"ims: context defined at cid 2 (v356 baseline)" \
	"confirmed the modem's proposal, aid=" \
	"modem made no PDN proposal" \
	"reported up; sending ipupdate" \
	"eif: ipupdate shape " \
	"usage: atraw <hex bytes>"
do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v332's IMS fix is not in it" >&2
		exit 1
	fi
done

# The regression guard. `-m advanced` cost a boot; if the literal reappears in the
# shipped init, the mux will die again before it publishes a channel.
if grep -aq 'advanced' "$FRESH"; then
	echo "REGRESSION: the init still passes 'advanced' to the mux -- v283's bug is back" >&2
	exit 1
fi
if ! grep -aq 'basic' "$FRESH"; then
	echo "the init has no basic mux mode" >&2
	exit 1
fi

# v342: the borrowed-prefix fallback for the IMS bearer. Without both literals the
# image cannot answer the question it exists for -- whether an address on ccmni2 is
# what the vendor chain is waiting for.
for lit in "address borrowed from the default bearer's prefix" "no Router Advertisement in 12 s after "; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v342's borrowed-prefix fix is not in it" >&2
		exit 1
	fi
done
# v363: the post-handover IMS keeper. Each literal is new code, so an image that
# lacks it would look like "the keeper ran and did nothing" on the handset.
#
# Only literals that survive constant folding belong here. With
# `IMS_AP_SIDE_ACTIVATION = true` and `IMS_PIN_CID = false`, the compiler drops
# the flag-off arms, so "ims activation: left to IMCB" and
# "ims keep: IMS context down, left to IMCB (activation off)" are NOT in the
# binary -- verified with grep against the built init, which is why they are
# absent from this list rather than being a silent skip.
for lit in \
	"ims: context defined at cid 2 (v356 baseline)" \
	"ims keep: staged " \
	"ims keep: +CGACT? gave no verdict, bearer untouched"
do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v363's IMS keeper is not in it" >&2
		exit 1
	fi
done
# v363: the keeper's descriptor and round order. If the init in the ramdisk still
# opens a blocking pty or still services cid 2 last, this image would reproduce
# v343's silent hang and look like "nothing changed".
for lit in "keeper.log" "ims keep: staged " "ims keep: +CGACT? gave no verdict"; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v363's keeper fix is not in it" >&2
		exit 1
	fi
done
# v363: the keeper must not sit on rild's own channel. Without this literal the
# image still binds pttycmd11 (= rild's RIL_CMD_IMS) and can only ever report
# "gave no verdict".
for lit in "pttynwcmd"; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v363's channel choice is not in it" >&2
		exit 1
	fi
done
# v363: the self-healing radio, and the guard that proves it shipped.
#
# Measured on the handset 2026-12-07: rild drives the baseband to `+CFUN: 4` after
# its own init completes, ~2 min into the boot. At CFUN 4 every symptom looks like
# a modem fault (+CREG 0,4 / +CSQ 99,99 / +CGATT 0 / CGATT=1 -> ERROR) and none of
# it can be repaired with attach commands. With rild stopped the same modem held
# CFUN 1 / CREG 0,1 / CGATT 1 / CSQ 9 for four minutes. The literal below is the
# keeper's new radio-first repair; an image without it can only loop on the old
# attach path.
if ! grep -aq -- "radio was off (CFUN " "$FRESH"; then
	echo "the init in the ramdisk has no radio-off repair -- v363's fix is not in it" >&2
	exit 1
fi
# v363: the two corrections. Without "cfun unknown" the keeper still treats a
# silent read as RF-off and cycles the radio every round -- measured on v349 as
# `cfun=-1 / cfun_ok=-1` followed by `+CGEV: ME DETACH`.
if ! grep -aq -- "cfun unknown" "$FRESH"; then
	echo "the init has no 'cfun unknown' arm -- v363's silent-read fix is not in it" >&2
	exit 1
fi
# The removed theory must not reappear in the keeper: `AT+EIAAPN` in a *recovery*
# path was measured answering OK twenty times while CGATT=1 answered ERROR twenty
# times, and the modem attached on its own once RF was restored. The boot sequence
# still sends it because stock does; the keeper must not.
if grep -aq -- "eiaapn " "$FRESH"; then
	echo "REGRESSION: the keeper still logs an eiaapn result -- v363 dropped it" >&2
	exit 1
fi

# v364: the bring-up runs after rild's radio cycle. Without these literals the
# image still provisions before rild and reproduces v363's teardown.
for lit in "rild radio: cfun_ok=" "rild radio: no radio-off within 120 s" "ims-bringup" "IMS bring-up skipped"; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v364's post-rild bring-up is not in it" >&2
		exit 1
	fi
done
# v365: the log-driven wait. `> AT+EFUN=1` is the needle it searches logd.log for;
# without these the image still repairs CFUN on top of rild's own power-on.
for lit in "rild radio: EFUN=0 seen, pos=" "rild radio: back on by itself, cfun=" "/tmp/logd.log" "> AT+EFUN=1" "cycled by rild, cfun="; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v365's rild-radio wait is not in it" >&2
		exit 1
	fi
done
# v370: call audio. Without these the image still only sets mixer controls.
for lit in /dev/ccci_raw_audio /dev/ccci_aud /dev/snd/pcmC0D2c /dev/snd/pcmC0D2p "modem acked SPH_ON" "init: speech <- " Speech_MD_Status; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v370's call audio is not in it" >&2
		exit 1
	fi
done
# v369: the display must not reference rild's relay at all, and must read init's
# marker instead.
if grep -aq -- "rild-atci" "$FRESHFB"; then
	echo "the display in the ramdisk still references rild-atci -- the freeze is back" >&2
	exit 1
fi
if ! grep -aq -- "<> CLOCK" "$FRESHFB"; then
	echo "the display in the ramdisk has no '<> CLOCK' hint -- v377's pages are not in it" >&2
	exit 1
fi
if ! grep -aq -- "local/tmp" "$FRESH"; then
	echo "the init in the ramdisk has no /data/local/tmp mkdir -- settings will not persist" >&2
	exit 1
fi
if ! grep -aq -- "/tmp/rild-owns-at" "$FRESHFB"; then
	echo "the display in the ramdisk has no /tmp/rild-owns-at -- v369's UI is not in it" >&2
	exit 1
fi
# v377: the awake marker, in both halves. The UI publishes it while the main
# panel is lit; the bearer keeper reads it to back off from 15 s to 60 s rounds.
# A build with only one half either never backs off (no publisher) or backs off
# with the screen on (no reader), and both look identical from the outside.
for f in "$FRESH" "$FRESHFB"; do
	if ! grep -aq -- "vx-awake" "$f"; then
		echo "$(basename "$f") has no /tmp/vx-awake -- v377's idle backoff is not in it" >&2
		exit 1
	fi
done
# And the boot-time audio power-down. The log line is the only grep-able proof:
# the control names themselves are strings too, but they are shared with the
# call path, so their presence says nothing about whether `audio_idle` ever runs.
for lit in "audio path powering down" "Voice_Amp_Switch" "AUD_CLK_BUF_Switch"; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v377's audio idle is not in it" >&2
		exit 1
	fi
done
# And armed standby, which is the whole "days off one charge" mechanism. Both
# halves of the affordance have to be present: the marker and the console word
# that arms it. A build with the sleep path but no way to arm it cannot be tested
# from the console, which is the only way into this phone.
for lit in "idle auto armed" "/tmp/idle_auto" "idle <secs>|auto|off"; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v377's armed standby is not in it" >&2
		exit 1
	fi
done
# The resume repaint lives in the display binary as control flow, not as a
# string, so there is nothing to grep for -- it is covered by the WANT_FB pin
# above, which fails the build if /vortex is not the binary that was compiled
# with it.
# v368: the publisher's rild-log path, and the UI's label for it.
# Not "mMdEreg "/"mMdEgreg ": `find_bytes` is inlined there and the needles become
# immediate compares, so they never appear as strings.
for lit in "/tmp/modem-trace.new" "< +ECSQ:" "stat="; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v368's rild-log publisher is not in it" >&2
		exit 1
	fi
done
if ! grep -aq -- "AT: RILD LOG" "$FRESHFB"; then
	echo "the display in the ramdisk has no 'AT: RILD LOG' label" >&2
	exit 1
fi
# v367: the ringer, in the display binary.
for lit in "/data/local/tmp/vx-ringer" "/sys/class/leds/vibrator/activate" "RINGER" "VIBRATE"; do
	if ! grep -aq -- "$lit" "$FRESHFB"; then
		echo "the display in the ramdisk has no '$lit' -- v367's ringer is not in it" >&2
		exit 1
	fi
done
# v366: the rild-aware call path. Without these the image still polls CLCC on
# rild's channel and a call stays silent.
for lit in "call state from rild's trace" "init: call progress ECPI " "modem speech on (ESPEECH 1)" "the network never rang the far end"; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v366's call follower is not in it" >&2
		exit 1
	fi
done

# v371: the calling features. Each literal is new code, so an image that lacks
# one would look like "the feature ran and did nothing" on the handset. The two
# AT command strings are folded into immediate stores by the compiler and never
# appear as literals; the log lines around them do, which is what is checked.
for lit in \
	"incoming call from " \
	"approving it: " \
	"init: answering (ATA)" \
	"init: dtmf " \
	"/tmp/call-state" \
	"/tmp/call-ctl" \
	"call audio on the loudspeaker" \
	"modem acked the route" \
	"microphone muted" \
	"call volume "
do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v371's call features are not in it" >&2
		exit 1
	fi
done
if ! grep -aq -- "speech-param" "$FRESH" && ! grep -aq -- "loudspeaker" "$FRESH"; then
	echo "the init in the ramdisk has no parameter-unit path -- v371's tuning is not in it" >&2
	exit 1
fi
# And the display half: the call screen, the ring, and the volume-down key.
for lit in "INCOMING CALL" "MISSED CALL" "END CALL" "SPEAKER ON" "/chime/ring.wav" "/tmp/call-state"
do
	if ! grep -aq -- "$lit" "$FRESHFB"; then
		echo "the display in the ramdisk has no '$lit' -- v371's call UI is not in it" >&2
		exit 1
	fi
done

# v373: the pages, the SETTINGS list, and the ringtone picker. These are the
# literals the display and chime.rs must carry for any of it to exist at all.
for lit in "SETTINGS" "BRIGHTNESS" "RINGTONE" "/chime/ringtones" "/data/local/tmp/vx-ringtone"
do
	if ! grep -aq -- "$lit" "$FRESHFB"; then
		echo "the display in the ramdisk has no '$lit' -- v373's settings page is not in it" >&2
		exit 1
	fi
done
# And the tones themselves. The picker lists the directory rather than naming the
# files, so an image that ships an empty directory has a picker with one entry.
for tone in continental bell marimba granvals beep
do
	if ! grep -aq "chime/ringtones/$tone.wav" "$RD"; then
		echo "the ramdisk has no $tone.wav -- v373's ringtone set is not in it" >&2
		exit 1
	fi
done

# --- v380: the mode has to survive a restart --------------------------------
#
# This image's entire purpose is a decision that outlives a reboot, so the two
# halves of it are pinned: the /data path the gate reads, and the two lines that
# tell the user whether it stuck. A build with the file written but never read
# would arm nothing after a restart and look identical from the outside -- which
# is exactly the bug this version exists to fix, so it must not be possible to
# ship one.
for lit in "idle-auto" "kept across reboots" "this boot only"; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v380's persisted standby is not in it" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# And `idle off` must clear it, or the off switch is undone by every restart.
if ! grep -aq -- "suspend disabled until reboot" "$FRESH"; then
	echo "the init has no idle-off path" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v382: the marker must be written outside tmpfs --------------------------
#
# The failure being fixed is that v380/v381 wrote a persistence marker to a tmpfs.
# Two literals prove the new home and the new failure message: an init that still
# says "no /data to keep it in" is the old build, and one that has no nvdata path
# at all cannot outlive a reboot.
for lit in "kept across reboots" "no writable nvdata" "/mnt/vendor/nvdata/vortex/idle-auto"; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v382's nvdata marker is not in it" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# And the wrong one must be gone, or this image would keep pretending /data is
# persistent and report the old, misleading reason.
if grep -aq -- "no /data to keep it in" "$FRESH"; then
	echo "REGRESSION: the init still claims /data can hold the marker -- v382 reverted" >&2
	rm -rf "$CHK"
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
