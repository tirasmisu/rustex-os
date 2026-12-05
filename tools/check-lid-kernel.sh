#!/usr/bin/env bash
# Report which kernel images carry the lid module.
cd /mnt/c/Users/edu09/Documents/VortexOS || exit 1
for f in build/zImage*; do
    n=$(strings -a "$f" | grep -c -i vortex_lid)
    printf '%-28s vortex_lid=%s\n' "$f" "$n"
done
