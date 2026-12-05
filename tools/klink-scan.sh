#!/usr/bin/env bash
# Track down the three undefined symbols at link time.
set -u
K=/root/vortexos/kernel/astro
O=/root/vortexos/kernel/out

echo "=== CONFIG_AEABI / AEABI-ish ==="
grep -E '^CONFIG_AEABI|^CONFIG_ARM_UNWIND|^CONFIG_THUMB2' "$O/.config" || echo "(none set)"

echo
echo "=== who defines IsAeonHdmi ==="
grep -rn --include=*.c --include=*.h -e 'IsAeonHdmi' "$K" | head -10

echo
echo "=== who defines aeon_usbl_state / aeon_usbr_state ==="
grep -rn --include=*.c --include=*.h -e 'aeon_usbl_state' -e 'aeon_usbr_state' "$K" | head -10

echo
echo "=== net_speed_monitor uldivmod site ==="
sed -n '255,280p' "$K/drivers/misc/mediatek/eccci/hif/net_speed_monitor.c"
