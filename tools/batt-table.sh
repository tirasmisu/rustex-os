#!/usr/bin/env bash
# Entry point for regenerating the Rust OCV table.
#
# Unpacks the boot image, pulls the FDT out of the dtb payload (the payload has
# a 64-byte MTK header before the magic), decompiles it, and emits the table
# from `battery0_profile_t2` -- the vendor's own characterisation of this cell.
# Paste the output over the `OCV` const in os/src/init.rs and os/src/main.rs.
#
# Usage: tools/batt-table.sh [boot_A image]   (default: build/boot_A.v133.img)
set -eu
cd /mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
IMG=${1:-build/boot_A.v133.img}
W=/tmp/bd
rm -rf "$W"; mkdir -p "$W/out"
python3 "$MK/unpack_bootimg.py" --boot_img "$IMG" --out "$W/out" >/dev/null

python3 - "$W/out/dtb" "$W/r.dtb" <<'PY'
import sys
d = open(sys.argv[1], 'rb').read()
i = d.find(b'\xd0\x0d\xfe\xed')
if i < 0:
    sys.exit("no FDT magic in the dtb payload")
open(sys.argv[2], 'wb').write(d[i:])
PY

dtc -I dtb -O dts -o "$W/b.dts" "$W/r.dtb" 2>/dev/null
python3 tools/batt-table-rs.py "$W/b.dts"
