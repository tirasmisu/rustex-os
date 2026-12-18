#!/usr/bin/env bash
# Build the full OS ramdisk: PID 1, the UI, the chime WAVs (including the
# synthesised ringtone), and vxplay.
#
# Previously this archive was assembled by hand, which is how a stale one got
# flashed at one point. Every input is named here and every input is checked, so
# "did the ramdisk actually change?" is answerable by rerunning this script.
set -uo pipefail

cd "$(dirname "$0")/.." || exit 1

T=os/target/armv7-unknown-linux-gnueabihf/release
INIT=${INIT:-$T/vortex-init}
UI=${UI:-$T/vortex-fb}
PLAYER=${PLAYER:-build/vxplay}
CAP=${CAP:-build/vxcap}
ROUTE=${ROUTE:-build/vxroute}
MIX=${MIX:-build/vxmix}
SUPER=${SUPER:-build/vxsuper}
OUT=${OUT:-build/ramdisk-v3.cpio}

for f in "$INIT" "$UI" "$PLAYER" "$CAP" "$ROUTE" "$MIX" "$SUPER"; do
	[ -f "$f" ] || { echo "missing $f -- run tools/build-os.sh" >&2; exit 1; }
done

python3 tools/make-ringtones.py || exit 1

python3 tools/mk-init-ramdisk.py \
	--init "$INIT" \
	--ui "$UI" \
	--chime build/chime \
	--player "$PLAYER" \
	--cap "$CAP" \
	--route "$ROUTE" \
	--mix "$MIX" \
	--vxsuper "$SUPER" \
	--out "$OUT" \
	--ramdisk-name init || exit 1

echo
echo "== contents"
if command -v cpio >/dev/null 2>&1; then
	cpio -itv < "$OUT" 2>/dev/null | sed 's/^/  /'
else
	echo "  (cpio not installed; archive written regardless)"
fi
