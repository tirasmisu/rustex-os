#!/usr/bin/env bash
set -u
cd /mnt/c/Users/edu09/Documents/VortexOS
ELF=build/stock.elf
arm-linux-gnueabihf-objdump -d --start-address=0xc082fad4 --stop-address=0xc082fbf4 "$ELF" > build/dis-gpio-bit.txt 2>&1 || \
arm-linux-gnueabi-objdump -d --start-address=0xc082fad4 --stop-address=0xc082fbf4 "$ELF" > build/dis-gpio-bit.txt 2>&1
tail -n +7 build/dis-gpio-bit.txt | head -80
