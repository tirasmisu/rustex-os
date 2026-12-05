#!/usr/bin/env bash
# Dump the DTB's pmic/pwrap/mmc nodes so we can compare DT against driver bindings.
set -e
REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
W=$REPO/build/parts_v15
cd "$REPO"
if [ ! -f "$W/dtb" ]; then
	rm -rf "$W" && mkdir -p "$W"
	python3 "$MK/unpack_bootimg.py" --boot_img build/boot_A.v15.trim.img --out "$W" >/dev/null
fi
echo "== dtb: $W/dtb"
python3 tools/fdt.py nodes "$W/dtb" 2>&1 | grep -iE 'pwrap|pmic|msdc|regulator' | cut -c1-300
