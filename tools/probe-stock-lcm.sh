#!/usr/bin/env bash
set -u
cd /mnt/c/Users/edu09/Documents/VortexOS
echo "=== magic"
head -c 64 device-dump/kernel/vmlinux.bin | xxd | head -4
echo "=== lcm-ish strings"
strings -a device-dump/kernel/vmlinux.bin | grep -i 'lcm' | sort -u | head -60
