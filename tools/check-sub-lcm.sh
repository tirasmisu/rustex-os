#!/usr/bin/env bash
# Verify the outer-display driver is actually in the kernel we built.
set -uo pipefail
O=/root/vortexos/kernel/out
K=/root/vortexos/kernel/astro

echo "== object"
ls -l "$O/drivers/misc/vortex_sub_lcm.o" 2>&1

echo "== symbols"
nm "$O/vmlinux" 2>/dev/null | grep -i 'vortex_sub\|sub_init_work' | head -10

echo "== strings in vmlinux"
strings "$O/vmlinux" | grep -E 'vortex_subfb|first frame|transport:' | head -5

echo "== compile line from log"
grep -n 'vortex_sub_lcm' "$O/build.log" | head -5

echo "== Any of the pinctrl state names referenced"
strings "$O/vmlinux" | grep -c 'spi1_mi_clr'
