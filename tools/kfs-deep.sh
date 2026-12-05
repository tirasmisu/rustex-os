#!/usr/bin/env bash
# Deeper look at the unreadable-file situation in the kernel tree.
set -u
K=${K:-/root/vortexos/kernel/astro}

echo "=== dmesg tail (all) ==="
dmesg 2>&1 | tail -25

echo
echo "=== directory listings ==="
ls -ld "$K" "$K/arch" "$K/arch/arm/configs" 2>&1
echo "--- configs dir count ---"
ls "$K/arch/arm/configs" 2>&1 | wc -l

echo
echo "=== stat + dd of a failing file ==="
stat "$K/arch/arm/configs/k39tv1_bsp_1g_defconfig" 2>&1 | head -8
dd if="$K/arch/arm/configs/k39tv1_bsp_1g_defconfig" of=/dev/null bs=4096 2>&1 | tail -3

echo
echo "=== find (errors visible) ==="
find "$K" -maxdepth 1 -type f 2>&1 | head -5
echo "--- exit: $? ---"

echo
echo "=== git status ==="
git -C "$K" status --porcelain 2>&1 | head -10
echo "--- exit: $? ---"

echo
echo "=== filesystem ==="
df -h "$K" | tail -1
mount | grep -E ' / | /root' | head -3
