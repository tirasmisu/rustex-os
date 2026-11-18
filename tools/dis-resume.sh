#!/usr/bin/env bash
set -u
cd /mnt/c/Users/edu09/Documents/VortexOS
ELF=build/stock.elf
arm-linux-gnueabi-objdump -d --start-address=0xc08304f4 --stop-address=0xc0830940 "$ELF" > build/dis-resume.txt 2>&1
wc -l build/dis-resume.txt
grep -nE 'bl\s|movw|movt' build/dis-resume.txt | head -60
