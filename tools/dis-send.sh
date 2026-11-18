#!/usr/bin/env bash
set -u
cd /mnt/c/Users/edu09/Documents/VortexOS
ELF=build/stock.elf
arm-linux-gnueabi-objdump -d --start-address=0xc082f6b4 --stop-address=0xc0830254 "$ELF" > build/dis-send.txt 2>&1
echo "=== calls made in this region"
grep -nE 'bl\s+c[0-9a-f]+ <' build/dis-send.txt | sed 's/.*bl/bl/' | sort | uniq -c | sort -rn | head -25
echo
echo "=== lcm_send_cmd / lcm_send_data bodies"
sed -n '/<lcm_send_cmd>:/,/^$/p' build/dis-send.txt | head -30
sed -n '/<lcm_send_data>:/,/^$/p' build/dis-send.txt | head -30
