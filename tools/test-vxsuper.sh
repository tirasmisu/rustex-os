#!/usr/bin/env bash
# Build the LP-metadata reader for the *host* and run it against the synthetic
# super image, to prove the parser before it runs on the phone.
#
# Only the parse is checked here: the dm ioctls cannot succeed on a PC, and the
# script ignores that. What must match is the metadata offset, the partition
# count, and the extent list of each requested partition.
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
cd "$here/.." || exit 1

K=${K:-/root/vortexos/kernel/astro}
gcc -O1 -Wall -Wextra -o build/vxsuper-host tools/vxsuper.c || exit 1

python3 tools/lp-selftest.py || exit 1
echo
echo "== reader output"
VXSUPER_DEV=build/super.selftest.img ./build/vxsuper-host \
	system_a=/tmp/nowhere vendor_a=/tmp/nowhere product_a=/tmp/nowhere \
	bogus_a=/tmp/nowhere 2>&1
