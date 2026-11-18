#!/usr/bin/env bash
set -u
cd /mnt/c/Users/edu09/Documents/VortexOS
ELF=build/stock.elf
echo "=== sub-lcm symbols"
nm "$ELF" 2>/dev/null | grep -i 'sublcm\|sub_lcm' | sort | head -30
echo
echo "=== other lcm_spi symbols"
nm "$ELF" 2>/dev/null | grep -i 'lcm_spi\|serial_lcm' | sort | head -30
