#!/usr/bin/env bash
# v518: Deep-standby zero-waste pass & active-efficiency optimizations on v517.
#   - init.rs:
#     * Skip dark-on-battery take_sample/report, gadget_warden, and dark
#       publish_modem_state forks in gadget_child(); refresh immediately on wake.
#     * Extend dark data_keep() to 300 s and dark rild /proc check to 300 s.
#     * Raise dark-on-battery console poll() tick from 60 s to 90 s (still
#       safely below CONSOLE_BEAT_STALE_MS = 150 s).
#     * Fast-path dark_early_wake in PID 1 to reap_all() + sleep 1 s.
#     * Slow dark quiet next_audio_idle check to 60 s and skip tty report while
#       dark on battery.
#     * Add live `cpu: online=... cur=...MHz max=...MHz` line to `power`.
#   - main.rs:
#     * read_status(detailed: bool): read battery/status once, skip voltage_now/
#       temp/current_now PMIC ADC reads outside the SYSTEM screen.
#     * Allow CpuProfile::Dim (416 MHz) when calm_motion is enabled and idle >= 1.5 s.
# Kernel: build/kernel.v516.img (11eeaf79e96ed6205098c898b6bcb01e).
# Base: v517 (dtb.v221.img). Does NOT flash.
set -euo pipefail

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v516.img
DTB=$REPO/build/dtb.v221.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v518.img
FRESH=$REPO/os/target/armv7-unknown-linux-gnueabihf/release/vortex-init
FRESHFB=$REPO/os/target/armv7-unknown-linux-gnueabihf/release/vortex-fb

for f in "$KERNEL" "$DTB" "$RD" "$FRESH" "$FRESHFB"; do
	[ -f "$f" ] || { echo "missing $f" >&2; exit 1; }
done

k=$(md5sum "$KERNEL" | cut -d' ' -f1)
if [ "$k" != "11eeaf79e96ed6205098c898b6bcb01e" ]; then
	echo "UNEXPECTED kernel: $KERNEL is $k" >&2
	exit 1
fi

# v510 regression guards
grep -q 'mod recents' "$REPO/os/src/main.rs" || { echo "main.rs: mod recents missing" >&2; exit 1; }
grep -q 'cap_log_fd' "$REPO/os/src/main.rs" || { echo "main.rs: cap_log_fd missing" >&2; exit 1; }
grep -q 'pub struct BssCell' "$REPO/os/src/main.rs" || { echo "main.rs: BssCell missing" >&2; exit 1; }
grep -q 'pub fn wait4_pid(' "$REPO/os/src/main.rs" || { echo "main.rs: wait4_pid missing" >&2; exit 1; }
grep -q 'matches_t9' "$REPO/os/src/contacts.rs" || { echo "contacts.rs: matches_t9 missing" >&2; exit 1; }
grep -q 'draw_flashlight' "$REPO/os/src/ui.rs" || { echo "ui.rs: draw_flashlight missing" >&2; exit 1; }
grep -q 'RFX_MSG_URC_RESPONSE_NEW_SMS_ON_SIM' "$REPO/os/src/init.rs" || { echo "init.rs: RFX_MSG_URC_RESPONSE_NEW_SMS_ON_SIM missing" >&2; exit 1; }
grep -q 'EIMSCMT' "$REPO/os/src/init.rs" || { echo "init.rs: EIMSCMT missing" >&2; exit 1; }
grep -q '\[EMOJI\]' "$REPO/os/src/init.rs" || { echo "init.rs: [EMOJI] tag missing" >&2; exit 1; }
grep -q 'fn is_mounted' "$REPO/os/src/init.rs" || { echo "init.rs: is_mounted missing" >&2; exit 1; }
grep -q 'fn wait_sms_idle' "$REPO/os/src/init.rs" || { echo "init.rs: wait_sms_idle missing" >&2; exit 1; }
grep -q 'fn repair_sd_vfat_if_ro' "$REPO/os/src/init.rs" || { echo "init.rs: repair_sd_vfat_if_ro missing" >&2; exit 1; }
grep -q 'fn close_fd' "$REPO/os/src/init.rs" || { echo "init.rs: close_fd missing" >&2; exit 1; }
grep -q 'fn poll_one' "$REPO/os/src/init.rs" || { echo "init.rs: poll_one missing" >&2; exit 1; }
grep -q 'struct BssCell' "$REPO/os/src/init.rs" || { echo "init.rs: BssCell missing" >&2; exit 1; }
grep -q 'fn ringback_route' "$REPO/os/src/init.rs" || { echo "init.rs: ringback_route missing" >&2; exit 1; }
grep -q 'pub fn sms_start' "$REPO/os/src/chime.rs" || { echo "chime.rs: sms_start missing" >&2; exit 1; }
grep -q 'spawn_exec_wait(' "$REPO/os/src/video_play.rs" || { echo "video_play.rs: spawn_exec_wait missing" >&2; exit 1; }
grep -q 'pub fn with_preview' "$REPO/os/src/cam_ui.rs" || { echo "cam_ui.rs: with_preview missing" >&2; exit 1; }
grep -q 'struct MmioRegion' "$REPO/os/src/cam_ui.rs" || { echo "cam_ui.rs: MmioRegion missing" >&2; exit 1; }
grep -q 'struct MmioRegion' "$REPO/os/src/camera.rs" || { echo "camera.rs: MmioRegion missing" >&2; exit 1; }

# v511-v513 guards
grep -q 'IDLE_MEM_ONCE' "$REPO/os/src/init.rs" || { echo "init.rs: IDLE_MEM_ONCE missing" >&2; exit 1; }
grep -q 'WAKE_UNLOCK' "$REPO/os/src/init.rs" || { echo "init.rs: WAKE_UNLOCK missing" >&2; exit 1; }
grep -q 'PICKUP_WINDOW_SECS: i64 = 20' "$REPO/os/src/main.rs" || { echo "main.rs: PICKUP_WINDOW_SECS=20 missing" >&2; exit 1; }
grep -q 'CONSOLE_BEAT_STALE_MS: i64 = 150_000' "$REPO/os/src/init.rs" || { echo "init.rs: CONSOLE_BEAT_STALE_MS=150000 missing" >&2; exit 1; }
grep -q 'let step = if lit { 1_000 } else { 30_000 };' "$REPO/os/src/init.rs" || { echo "init.rs: pdn_keeper 30s dark step missing" >&2; exit 1; }
grep -q 'else if anim_slow && !slide_active && !quick_moving' "$REPO/os/src/main.rs" || { echo "main.rs: 20fps anim_slow missing" >&2; exit 1; }

# v517 guards
grep -q 'fn radio_urc_filter' "$REPO/os/src/init.rs" || { echo "init.rs: fn radio_urc_filter missing" >&2; exit 1; }
grep -q '900_000' "$REPO/os/src/init.rs" || { echo "init.rs: 900_000 backoff missing" >&2; exit 1; }

# v518 guards
grep -q 'let dark_batt = dark && cable_present() == Some(false);' "$REPO/os/src/init.rs" || { echo "init.rs: dark_batt missing" >&2; exit 1; }
grep -q 'fn read_status(detailed: bool)' "$REPO/os/src/main.rs" || { echo "main.rs: read_status(detailed: bool) missing" >&2; exit 1; }
grep -q '(!animating || calm_motion) && idle_for >= 1_500' "$REPO/os/src/main.rs" || { echo "main.rs: calm_motion CpuProfile::Dim missing" >&2; exit 1; }

# v516 negative guards: ensure buggy runtime SET_HZ ioctl is completely gone
if grep -q 'MTKFB_VORTEX_SET_HZ' "$REPO/os/src/main.rs"; then
	echo "main.rs: MTKFB_VORTEX_SET_HZ must be removed" >&2
	exit 1
fi
if grep -q 'MTKFB_VORTEX_SET_HZ' "$REPO/os/src/init.rs"; then
	echo "init.rs: MTKFB_VORTEX_SET_HZ must be removed" >&2
	exit 1
fi

for m in chime compose_ime contacts font font_soft messaging modem motion photos_ui recents ringer sipaka sub ui video_play; do
	grep -q '^#!\[forbid(unsafe_code)\]' "$REPO/os/src/$m.rs" || { echo "$m.rs: missing #![forbid(unsafe_code)]" >&2; exit 1; }
done

CHK=$(mktemp -d)
( cd "$CHK" && cpio -idm --quiet < "$RD" ) || { echo "ramdisk will not extract" >&2; rm -rf "$CHK"; exit 1; }
cmp -s "$CHK/init" "$FRESH" || { echo "STALE RAMDISK: init differs (run tools/build-ramdisk.sh)" >&2; rm -rf "$CHK"; exit 1; }
cmp -s "$CHK/vortex" "$FRESHFB" || { echo "STALE RAMDISK: vortex differs (run tools/build-ramdisk.sh)" >&2; rm -rf "$CHK"; exit 1; }
[ -f "$CHK/chime/sms.wav" ] || { echo "RAMDISK MISSING /chime/sms.wav" >&2; rm -rf "$CHK"; exit 1; }
[ -f "$CHK/chime/ringback.wav" ] || { echo "RAMDISK MISSING /chime/ringback.wav" >&2; rm -rf "$CHK"; exit 1; }
file "$RD" | grep -q 'SVR4 with no CRC' || { echo "ramdisk is not newc (SVR4 no CRC)" >&2; rm -rf "$CHK"; exit 1; }
if [ ! -x "$CHK/vxsuper" ]; then
	echo "RAMDISK MISSING /vxsuper" >&2
	rm -rf "$CHK"
	exit 1
fi
rm -rf "$CHK"

echo "ramdisk: $RD $(stat -c%s "$RD") bytes (init $(stat -c%s "$FRESH"), vortex $(stat -c%s "$FRESHFB"))"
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
b = open(sys.argv[1], "rb").read()
pad = 25165824
if len(b) > pad:
	raise SystemExit(f"too big: {len(b)} > {pad}")
b += b"\x00" * (pad - len(b))
open(sys.argv[1], "wb").write(b)
print(f"padded to {len(b)} bytes")
PY
md5sum "$OUT"
stat -c%s "$OUT"
