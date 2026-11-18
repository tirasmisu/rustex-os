#!/usr/bin/env bash
set -u
cd /mnt/c/Users/edu09/Documents/VortexOS
echo "=== any 0x2C / 0x2B / 0x2A immediates in the send region"
grep -nE 'mov\s+r0, #(44|42|43|41)\b' build/dis-send.txt | head -10
echo "=== serial_lcm_updata_screen head"
awk '/<serial_lcm_updata_screen>:/{f=1} f{print} f&&/^$/{exit}' build/dis-send.txt | head -40
