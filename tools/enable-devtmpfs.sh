#!/usr/bin/env bash
# Enable devtmpfs in the kernel config and rebuild.
#
# Without devtmpfs there is no /dev before userspace mounts anything, which
# means no device nodes and therefore no adb. It is a stock kernel option with
# no interaction with the vendor code, so enabling it is safe.
set -u
export HOME=/root
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
CFG=/root/vortexos/kernel/out/.config

echo "== before:"
grep -E 'DEVTMPFS' "$CFG"

for opt in CONFIG_DEVTMPFS CONFIG_DEVTMPFS_MOUNT; do
  if grep -q "^# $opt is not set" "$CFG"; then
    sed -i "s|^# $opt is not set|$opt=y|" "$CFG"
  elif ! grep -q "^$opt=" "$CFG"; then
    printf '%s=y\n' "$opt" >> "$CFG"
  fi
done

echo "== after:"
grep -E 'DEVTMPFS' "$CFG"

echo
echo "== rebuilding zImage"
bash /mnt/c/Users/edu09/Documents/VortexOS/tools/kbuild.sh zImage 2>&1 | tail -6
