#!/usr/bin/env bash
set -u
cd /mnt/c/Users/edu09/Documents/VortexOS
ELF=build/stock.elf
OD=arm-linux-gnueabi-objdump
which $OD >/dev/null || OD=arm-none-eabi-objdump
echo "=== dispatcher only"
$OD -d --start-address=0xc08302c8 --stop-address=0xc08304f4 "$ELF" | tail -n +7
