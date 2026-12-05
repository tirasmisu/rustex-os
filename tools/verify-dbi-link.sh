#!/usr/bin/env bash
set -u
export HOME=/root
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
OUT=/root/vortexos/kernel/out

echo "== LCM selection in the built config"
grep -E '^CONFIG_(CUSTOM_KERNEL_LCM|MTK_LCM|MTK_FB)=' "$OUT/.config"

echo
echo "== panel driver linked?"
arm-linux-gnueabi-nm "$OUT/vmlinux" | grep -E 'st7789p3_dbi_4wire_lcm_drv$'

echo
echo "== is it the selected entry in lcm_driver_list?"
arm-linux-gnueabi-nm "$OUT/vmlinux" | grep -E ' lcm_driver_list$| lcm_name_list$'
