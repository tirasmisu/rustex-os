#!/usr/bin/env bash
set -u
V=/mnt/c/Users/edu09/Documents/VortexOS/device-dump/kernel/vmlinux.bin
echo "########## LED strings present in the stock kernel ##########"
for s in 'get dts fail' 'brightness_set_cust' 'go GPIO mode' 'backlight hw mode' \
         'backlight control by LCM' 'the %s.s led mode is' ; do
  printf '%-32s %s\n' "$s" "$(grep -a -c "$s" "$V")"
done

echo
echo "########## stock dmesg: LED probe banner ##########"
grep -a -i 'backlight hw mode\|go GPIO\|Probe exit\|get dts fail' \
  /mnt/c/Users/edu09/Documents/VortexOS/firmware/dmesg-stock.txt | head
