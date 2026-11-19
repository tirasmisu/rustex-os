#!/usr/bin/env bash
# Build the Android-free charging stub: vortex-init -> cpio.gz -> boot image.
#
# Run under WSL from the repo root, because the ARM cross linker
# (arm-linux-gnueabi-gcc) only exists there:
#
#   wsl -e bash -lc 'cd /mnt/c/Users/edu09/Documents/VortexOS && bash tools/build-stub.sh'
#
# Base image choice matters: the stub is built ON TOP of boot_a.usb1500.img so the
# charger-current DTB patches survive. Building it from the stock image instead
# would produce a stub that charges at the vendor's 70 mA unconfigured limit.
set -eu
export PATH=$HOME/.cargo/bin:$PATH

REPO=/mnt/c/Users/edu09/Documents/VortexOS
cd "$REPO"

BASE=${BASE:-build/boot_a.usb1500.img}
OUT=${OUT:-build/boot_a.stub.img}

echo "== building vortex-init =="
# pipefail matters: `| tail -3` returns tail's status, so a cargo failure used to
# be swallowed and the script happily packed the *previous* binary into the
# image and then declared "validation complete". That shipped a stale stub once.
( cd os && set -o pipefail && cargo build --release --bin vortex-init 2>&1 | tail -3 )

BIN=os/target/armv7-unknown-linux-gnueabihf/release/vortex-init
[ -f "$BIN" ] || { echo "missing $BIN"; exit 1; }

echo
echo "== packing ramdisk =="
python3 tools/mk-init-ramdisk.py --init "$BIN" --out build/ramdisk-init.cpio.gz

echo
echo "== repacking boot image =="
python3 tools/repack-ramdisk.py --stock "$BASE" \
        --ramdisk build/ramdisk-init.cpio.gz --out "$OUT"

echo
echo "== validating =="
bash tools/verify-stub-image.sh
