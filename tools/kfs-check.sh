#!/usr/bin/env bash
# Read-test the staged kernel tree and surface any ext4 I/O errors.
set -u
K=${K:-/root/vortexos/kernel/astro}

echo "=== ext4 / storage errors ==="
dmesg 2>/dev/null | grep -i -E 'ext4|i/o error|vhdx|remount' | tail -15
echo "(none above means no kernel-level complaints in this boot)"

echo
echo "=== read test: key files ==="
fail=0
while IFS= read -r f; do
  if head -c 1 "$K/$f" >/dev/null 2>&1; then
    printf 'OK   %s\n' "$f"
  else
    printf 'FAIL %s\n' "$f"
    fail=$((fail+1))
  fi
done <<'EOF'
Makefile
arch/arm/boot/dts/mt6739.dts
arch/arm/configs/k39tv1_bsp_1g_defconfig
drivers/input/keyboard/mediatek/kpd.c
drivers/input/keyboard/mediatek/mt6739/kpd.c
EOF

echo
echo "=== whole-tree read scan (git objects + worktree) ==="
bad=0
total=0
while IFS= read -r -d '' f; do
  total=$((total+1))
  if ! head -c 1 "$f" >/dev/null 2>&1; then
    bad=$((bad+1))
    [ "$bad" -le 10 ] && printf 'FAIL %s\n' "$f"
  fi
done < <(find "$K" -path "$K/.git" -prune -o -type f -print0 2>/dev/null)
echo "scanned=$total unreadable=$bad"
