#!/usr/bin/env bash
# Build the control ("no DBI") kernel image.
#
# This is the same tree with the ddp_info DBI driver pointer put back to NULL -
# i.e. exactly the state stock ships. Booting it isolates one variable:
#   boots  -> the ported DBI engine is what hangs the kernel
#   dead   -> our kernel has an unrelated bring-up problem
#
# The tree is restored to the registered state on exit either way.
set -u
export HOME=/root
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
K=/root/vortexos/kernel/astro
OUT=/root/vortexos/kernel/out
M=$K/drivers/misc/mediatek/video/mt6739/dispsys
WS=/mnt/c/Users/edu09/Documents/VortexOS

C=$M/ddp_info.c
cp "$C" /tmp/ddp_info.c.keep
restore() { cp /tmp/ddp_info.c.keep "$C"; echo "== restored ddp_info.c"; }
trap restore EXIT

python3 - "$C" <<'PY'
import sys
p = sys.argv[1]
s = open(p).read()
if "&ddp_driver_dbi" not in s:
    sys.exit("DBI registration not found")
s = s.replace("\t &ddp_driver_dbi,\n", "\t NULL,\t/*control build*/\n", 1)
open(p, "w").write(s)
print("== DBI slot set to NULL for the control build")
PY

bash "$WS/tools/kbuild.sh" zImage 2>&1 | tail -4 || exit 1

cp "$OUT/arch/arm/boot/zImage" "$WS/build/zImage.nodbi"
python3 "$WS/tools/repack-boot.py" \
  --stock "$WS/device-dump/boot_a.live.bin" \
  --kernel "$WS/build/zImage.nodbi" \
  --out "$WS/build/boot_a.nodbi.img" 2>&1 | tail -8
