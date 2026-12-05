#!/usr/bin/env bash
# v272: the first line of the IRadio client -- prove the binder transport.
#
# v271 left exactly one gate: `+CIREG: 2,0,0` with `grep PDN_ACT` empty says IMCB
# is waiting for the IMS PDN *request* to travel over the TTY that now exists, so
# a client has to send it. That client is binder/HIDL, and this tree contains no
# binder code at all (verified: BC_TRANSACTION and binder_write_read appear
# nowhere outside device dumps), so it is built bottom-up.
#
# The bottom is the part worth disproving early: open /dev/hwbinder, read the
# protocol version, and enter the looper. `bndprobe` does exactly that and prints
# both return values. Version must read 8 on this kernel; a 0 from enter-looper
# means the driver accepted a real command through the same write buffer that the
# getService transaction will use. Every layer above it -- BC_TRANSACTION to
# hwservicemanager, the HIDL parcel, the IRadio method code -- is worthless if
# this half is wrong, and this half is 60 lines.
#
# No behaviour changes: same modem sequence, same breadcrumbs, same kernel/DTB.
#
# v271: retry the modem stage from the main loop instead of blocking the boot.
#
# v270's breadcrumbs answered it in one boot, without a console session:
#
#   android-services
#   start-modem
#   mux-wait-fail
#
# The mux gate itself was the blocker, and not because the mux was broken: it
# cannot publish /dev/radio/atci1 until the modem has finished booting, which is
# tens of seconds later than start_modem's in-line wait may block. v269 had
# already stretched that wait to 20 s, which is both still too short *and* too
# long to spend before charging setup and the UI start.
#
# So the gate now waits 3 s, returns false instead of giving up for the boot, and
# the PID 1 loop retries the stage whenever the channels are up. The breadcrumb
# file records which attempt succeeded (mux-wait-ok) plus muxd-alive/dead,
# imcb-alive/dead, hold-ok/fail and rild-ok/fail, so the next boot still explains
# itself. `modem_started` is only set when the stage actually ran, which is the
# part that used to be a plain `true` and hid the failure.
#
# v270: breadcrumbs, because the next guess would have been the fifth flash.
#
# v269 fixed the two things the previous section proved (the IMS pty is deleted by
# IMCB's own EIO re-init loop; start_modem sampled the mux once and skipped the
# whole IMS/rild stage) and booted into a state it still cannot explain:
# /vendor is mounted, thirteen mux channels exist, but `gsm0710muxd` is gone (its
# log ends at "watchdog(): muxd switch to user radio:"), `volte_imcb` never ran
# (`grep ims_hif` = 0 hits) and nothing wrote `/dev/radio/pttyims`.
#
# So this build stops guessing and records. Every stage appends one line to
# /tmp/boot-steps -- android-services, start-modem, mux-wait-ok/fail, at-stable,
# muxd-alive/dead, ims-start, imcb-alive/dead, hold-ok/fail, rild-ok/fail -- and
# one `cat /tmp/boot-steps` says exactly which stage stopped, on one boot, without
# a console session during the interesting seconds. The muxd liveness record is
# deliberate: symlinks can outlive the daemon that serves them, so "channels
# exist" is not the same as "the AT path works".
#
# Nothing else changes: same kernel, same DTB, same /vortex, and the v265-v269
# fixes are all re-verified by the guards below.
#
# v268: hold the IMS TTY's slave end open, which is the whole of rild's ENOENT.
#
# v267's `ptytest` answered the question the log could not. Measured on v267:
# with `volte_imcb` started by hand, /dev/radio/pttyims -> /dev/pts/13 exists and
# *all six* open attempts succeed as root, blocking ones included. Start rild
# against that same live node and it still logs
#
#   [W] lMgr: IMS TTY channel doesn't exist! No such file or directory
#
# and seconds later `ls -lL /dev/radio/pttyims` reports "cannot open". The node
# is not missing at boot and not unreadable; it is being deleted underneath rild,
# and /tmp/logd.log names the author:
#
#   [ims_hif:0] init success, fd: 15
#   [ims_hif:0] read 15 error ret = -1, error=I/O error
#   register ims_hif for vt
#   [ims_hif:0] init success, fd: 15      (new pty, symlink re-made)
#
# A pty *master* read returns EIO exactly when no slave is open. IMCB treats that
# as fatal, tears the hif down and builds a new one -- and every tear-down removes
# /dev/radio/pttyims. rild's RfxChannelMgr probes that path once and retries twice,
# so it lands in the hole. Stock never sees the loop because rild is the client
# from the first second and holds the slave open forever.
#
# This image holds it instead: PID 1 forks a keeper that opens the slave, never
# reads (rild's messages must not be stolen), and uses TIOCGPTN to notice when
# IMCB has re-created the pty so it can re-open the new node. `start_rild` runs
# only after the keeper reports the node is held.
#
# v267: the same `ptytest`, made safe -- v266's version wedged PID 1.
#
# v266's first attempt was `open("/dev/radio/pttyims", O_RDONLY)` straight from
# init's console loop. Opening a pty slave whose master is gone blocks, so PID 1
# stopped there and the console went dead until a power cycle. The probe now
# always runs in a child, puts all four O_NONBLOCK variants first, attempts the
# two blocking forms last, and kills the child if it stops answering -- so the
# answer to "does this node block?" is reported instead of being paid for with a
# wedged init. Nothing else differs from v266.
#
# v266: `ptytest`, because rild's ENOENT is now the only thing between A and a call.
#
# v265 fixed the three bugs that were hiding each other (/dev/ptmx 0600,
# /dev/radio 0755, rild started before the IMS daemons) and IMCB now publishes
# /dev/radio/pttyims -> /dev/pts/13 on every boot, exactly as stock does. rild
# still logs
#
#   RfxChannelMgr: IMS TTY channel doesn't exist! No such file or directory
#
# and every explanation that can be checked from a shell has been ruled out:
# `stat -L` resolves it, `stat -L /proc/<rild>/root/...` resolves it from inside
# rild's own root, /proc/<rild>/mounts shows the same devpts mount, and chmod
# 666 on the slaves plus a fresh rild changes nothing. Stock, at 15.690 s, says
# "/dev/radio/pttyims TTY channel exists!". /vendor/bin has no strace, so this
# image ships the syscall instead: `ptytest [uid] [path]` prints the link
# target, rild's pid and uid out of /proc, and then opens the path with six
# flag combinations, each printing its own errno. Given a uid it setuid()s in a
# child first, so "the inode is wrong" and "this uid may not open it" stop
# looking identical.
#
# Nothing else changes: same kernel, same DTB, same /vortex. The v265 fixes are
# re-verified by the guards below so the IMS chain cannot silently regress.
#
# v265: the three permission/ordering bugs that kept the vendor IMS chain dead.
#
# Measured on v263 with the console, not guessed:
#   [ims_hif:0] posix_openpt error=Permission denied   -> /dev/ptmx was 0600
#   [ims_hif:0] symlink error=Permission denied ...    -> /dev/radio was 0755
#   RfxChannelMgr: IMS TTY channel doesn't exist!     -> rild started first
#
# mknod()/mkdir() modes are masked by umask, so both nodes came out narrower
# than the literals in the source. chmod is not masked. And rild checks for
# /dev/radio/pttyims while starting, retrying twice, so the IMS daemons that
# create it now start before rild instead of after.
#
# v264: adds the console ``pull`` command so vendor blobs can leave the phone.
#
# Why: finishing the vendor-IMS path needs the AP<->IMSM message framing, and
# the only copy of it is a stripped ARM library inside /vendor. There is no
# cat and no adb here, so `pull` reads a file out as offset-prefixed hex with
# an FNV-1a checksum, which makes a dropped or duplicated line detectable
# instead of silent.
#
# Nothing else changes: same kernel, same DTB, same /vortex, same init logic
# other than the new command.
#
# v263: the announcement window, in stock's order -- and `EIMSRCS` at last.
#
# Everything here comes from one measured fact: stock's own transcript shows
#
#   [37.452]C:176,12(1213) W: 15>AT+EIMSRCS=0,0
#   [37.469]C:176,12(1216) W: 23>AT+EIMSCFG=1,0,0,0,1,1
#   [37.476]C:176,10(1,756,0) R: 18< +EIMS: 1
#   [37.509]C:176,10(0,760,0) R: 50< +EIWLPL: "notify", ...
#
# and this OS had never sent `AT+EIMSRCS`. Replayed live on pttynoti it answers
# OK and provokes `+EIMS: 1` by itself. `AT+EIWLPLEN =1` was already sent (that is
# what makes `+EIWLPL` reportable at all), so the missing piece was the RCS switch
# and its position 17 ms before EIMSCFG, not the URC subscription.
#
# The APN transaction is now stock's 14-write block rather than this OS's four:
# the MVNO profile's credential half and both second-SIM slots are added, plus the
# empty-name and `sos` emergency slots and the two `AT+EPDNCFG="eims_mtu",0`
# writes. `ims_mtu` -- which stock never sends -- is gone.
#
# The attribute halves of resellermht/102, ereseller/102, ims/102, ""/2 and sos/2
# are NOT written: their byte counts (191/192/182/182/185) are longer or shorter
# than every literal in libmtk-ril.so, so their extra fields are unknown, and a
# guessed attribute string is exactly what makes EAPNSET say OK while EAPNACT says
# ERROR. Their credential halves are byte-exact, so those are sent.
#
# One measured negative rides along and is recorded rather than re-guessed: on all
# thirteen mux channels `AT+EAPNSET="ims",2,"type=ims;max_conns_time=0"` returns
# ERROR, so the full 183-byte stock attribute string cannot be written on this
# firmware from any port. Stock's RIL almost certainly got the same ERROR and
# ignored it, which means its stored profile is the accepted prefix too -- the
# same profile this OS already writes.
#
# v261: the IMS URCs arrive on /dev/radio/pttynoti, and that is where we now listen.
#
# The measurement this image is built on, taken on the running v259 with no flash:
#
#   ch pttynoti 45   ->  917 bytes
#       +EIMSPDN: "init"
#       +EIWLPL: "notify","default",2,2,2,"cellular"
#       +EIMS: 1
#       +CIREGU: 0
#       +EIWLPL: "notify","ims",2,2,2,"cellular"
#       +PSBEARER: 4096,3,0,0
#
#   ch pttynwurc 45  ->    0 bytes
#   ch atci1 22      ->  only replies to our own commands
#
# Every build since v196 sent AT+EIMSPDN="onoff",1, got OK, and then concluded
# "the modem never announces an IMS session". It was announcing, on a node this
# OS had never opened. Stock says the same thing structurally -- commands out on
# RIL_CMD_DATA2_10, results in on RIL_URC_READER -- and `chat pttynoti AT+CSQ`
# returns `+CSQ: 10, 99`, so the node carries commands as well as results.
#
# Two further measured points ride along:
#   * answer_eimspdis read the discovery requests off the command channel, where
#     they never appear, so P-CSCF discovery could never be answered. It now reads
#     the URC node and answers there.
#   * The `AT+ECFGSET="disable_cs_call","0"` / `..."disable_cs_ss","0"` pair still
#     answers ERROR from this sequence even though the same strings answer OK when
#     sent by hand on a clean channel. That is a state/timing rejection -- stock
#     sends them at t+16.2 s, before CFUN and before registration -- and it is
#     recorded here rather than "fixed" by changing the quoting, because the
#     unquoted form was measured ERROR on the handset too.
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
OUT=$REPO/build/boot_A.v272.img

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
for lit in EIMSRCS EIMSGEO resellermht "pull: size=" "IMS daemons started before rild" ptytest "rdwr|noctty|nonblock" "holding /dev/radio/pttyims open" boot-steps muxd-alive imcb-alive "mux channels are up" "binder probe"; do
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
