#!/usr/bin/env bash
# Xref several LK strings in one go (bash so we avoid PowerShell quoting).
set -u
cd /mnt/c/Users/edu09/Documents/VortexOS
IMG=build/lk_a.no-orange.img
for off in 0x7a968 0x7a984 0x7a9e4 0x7aa14 0x7aa34 0x7a8d8 0x7a91c; do
  echo "== $off =="
  python tools/lk-find-str.py "$off" --image "$IMG" 2>&1 | grep -E 'ldr @|no code|string @' || echo "(parse failed)"
done
