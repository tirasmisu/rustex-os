#!/usr/bin/env bash
# Restore DEVTMPFS to the stock setting and rebuild.
#
# The live stock kernel (/proc/config.gz) has "# CONFIG_DEVTMPFS is not set",
# so the stock ramdisk does not rely on devtmpfs: MTK's ueventd builds /dev from
# sysfs with a pre-populated set of nodes. Enabling it was my inference from
# "no devtmpfs means no /dev", which stock disproves. Match stock: deviate from a
# known-good kernel only with evidence, never on plausibility.
set -u
export HOME=/root
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
CFG=/root/vortexos/kernel/out/.config

echo "== before:"
grep -E 'DEVTMPFS' "$CFG"

sed -i 's|^CONFIG_DEVTMPFS=y|# CONFIG_DEVTMPFS is not set|' "$CFG"
sed -i '/^CONFIG_DEVTMPFS_MOUNT=y$/d' "$CFG"

echo "== after (should match stock):"
grep -E 'DEVTMPFS' "$CFG"

echo
echo "== rebuilding zImage"
bash /mnt/c/Users/edu09/Documents/VortexOS/tools/kbuild.sh zImage 2>&1 | tail -5
