#!/usr/bin/env bash
set -u
cd /mnt/c/Users/edu09/Documents/VortexOS
for f in device-dump/lk_a.stock.bin device-dump/lk_now.bin; do
  echo "=== $f"
  strings -a "$f" | grep -iE 'sublcm|sub_lcm|serial_lcm|lcm_spi|st7789|gc9305|logo' | sort -u | head -20
done
