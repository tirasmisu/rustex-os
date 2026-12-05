#!/usr/bin/env bash
# Catch the stale-ramdisk mistake before it reaches the phone.
#
# `tools/_mk_v*.sh` packs build/ramdisk-v3.cpio, not the cargo output. If the
# ramdisk was not regenerated after the last build, the image quietly carries the
# previous `init` -- which has happened twice here (once historically, and once
# during the v131/v132 audit, where the pack produced an image byte-identical to
# the previous one).
#
#   tools/check-ramdisk-fresh.sh                 ramdisk vs the built binaries
#   tools/check-ramdisk-fresh.sh build/x.img     image vs the built binaries
set -uo pipefail

cd "$(dirname "$0")/.." || exit 1

T=os/target/armv7-unknown-linux-gnueabihf/release
# Absolute, because the extraction below runs inside a different directory.
RD=$PWD/build/ramdisk-v3.cpio
MK=/root/aosp11/system/tools/mkbootimg
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT

bad=0

check_one() { # <name> <file-in-ramdisk> <built-path>
	local name=$1 inrd=$2 built=$3
	local a b
	a=$(md5sum "$inrd" | cut -d' ' -f1)
	b=$(md5sum "$built" | cut -d' ' -f1)
	if [ "$a" = "$b" ]; then
		printf '  ok       %-10s %s\n' "$name" "$a"
	else
		printf '  STALE    %-10s ramdisk %s != built %s\n' "$name" "$a" "$b"
		bad=$((bad + 1))
	fi
}

if [ $# -eq 0 ]; then
	[ -f "$RD" ] || { echo "missing $RD; run tools/build-ramdisk.sh" >&2; exit 1; }
	mkdir -p "$W/rd"
	( cd "$W/rd" && cpio -idm --quiet < "$RD" 2>/dev/null )
	echo "== $RD against the current build"
	check_one init "$W/rd/init" "$T/vortex-init"
	check_one vortex "$W/rd/vortex" "$T/vortex-fb"
else
	IMG=$1
	[ -f "$IMG" ] || { echo "missing $IMG" >&2; exit 1; }
	python3 "$MK/unpack_bootimg.py" --boot_img "$IMG" --out "$W/out" >/dev/null || exit 1
	mkdir -p "$W/rd"
	( cd "$W/rd" && cpio -idm --quiet < "$W/out/ramdisk" 2>/dev/null )
	echo "== $IMG against the current build"
	check_one init "$W/rd/init" "$T/vortex-init"
	check_one vortex "$W/rd/vortex" "$T/vortex-fb"
fi

[ "$bad" -eq 0 ] || { echo; echo "$bad stale file(s): rerun tools/build-ramdisk.sh and repack" >&2; exit 1; }
