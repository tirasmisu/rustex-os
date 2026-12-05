#!/usr/bin/env bash
# Set kernel options in the staged .config and normalise it.
#
# Every edit here is a delta against the stock config captured from the phone,
# not a guess: a storage/USB/battery failure in our OS is only interesting if it
# corresponds to a real difference from the build that boots Android.
set -uo pipefail
export HOME=/root
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
export LC_ALL=C

K=${K:-/root/vortexos/kernel/astro}
OUT=${OUT:-/root/vortexos/kernel/out}
CFG="$OUT/.config"
CFGTOOL="$K/scripts/config"

[ -f "$CFG" ] || { echo "no $CFG" >&2; exit 1; }

echo "== before"
grep -E 'CONFIG_USB_MTK_OTG|CONFIG_USB_MTK_HDRC|CONFIG_DEBUG_FS=|CONFIG_MTK_SMART_BATTERY' "$CFG" || true

# 1. USB_MTK_OTG: host-mode OTG detection (IDDIG cable detect + DRVVBUS host
#    powering). Stock has this OFF and only USB_MTK_HDRC on. With it ON the
#    controller services OTG/host roles, and the gadget side never enumerated --
#    no UDC appeared, configfs bind failed, no COM port, ever. Off == permanent
#    device mode, which is what a phone needs.
"$CFGTOOL" --file "$CFG" --disable USB_MTK_OTG

# 2. DEBUG_FS: stock has it on. Without it there is no
#    /sys/kernel/debug/devices_deferred, which is the kernel's own list of
#    devices stuck in -EPROBE_DEFER and naming the missing supplier. That is
#    exactly the question "why did msdc never bind" asks.
"$CFGTOOL" --file "$CFG" --enable DEBUG_FS
"$CFGTOOL" --file "$CFG" --enable BLK_DEBUG_FS

# 3. MTK_SMART_BATTERY: stock has it on, we did not. It is the piece that turns
#    the fuel gauge into a capacity percentage; without it the UI reads 0 while
#    the phone is plainly powered.
"$CFGTOOL" --file "$CFG" --enable MTK_SMART_BATTERY

echo "== after"
grep -E 'CONFIG_USB_MTK_OTG|CONFIG_USB_MTK_HDRC|CONFIG_DEBUG_FS=|CONFIG_MTK_SMART_BATTERY' "$CFG" || true
