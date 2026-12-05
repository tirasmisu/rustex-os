#!/usr/bin/env bash
set -u
V=/root/vortexos/kernel/out/vmlinux
OD=/usr/bin/arm-linux-gnueabi-objdump
NM=/usr/bin/arm-linux-gnueabi-nm

S=$($NM "$V" | grep -E ' [tT] mt_mt65xx_led_set_cust$' | cut -d' ' -f1)
echo "sym = 0x$S"
start=$((16#$S + 0x1a0))
stop=$((16#$S + 0x1dc))
echo "=== ${start}..${stop} (crash at +0x1b4) ==="
$OD -d --start-address=$start --stop-address=$stop "$V" | sed -n '7,60p'
