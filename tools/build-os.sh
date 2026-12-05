#!/usr/bin/env bash
# Build the Rust OS probe for 32-bit ARM.
#
# pipefail matters here: `cargo build | tail` returns tail's status, so a compile
# error in one binary looked like success and an old binary silently shipped.
set -eo pipefail
export CARGO_HOME=/root/.cargo RUSTUP_HOME=/root/.rustup
export PATH=/root/.cargo/bin:$PATH
cd /mnt/c/Users/edu09/Documents/VortexOS/os

# Build both binaries explicitly. They are separate crate roots, and it is far
# too easy for one of them to be stale on the image while the other is fine.
cargo build --release --bin vortex-fb --bin vortex-init 2>&1 | tail -25

for bin in vortex-fb vortex-init; do
	BIN=target/armv7-unknown-linux-gnueabihf/release/$bin
	[ -x "$BIN" ] || { echo "missing $BIN" >&2; exit 1; }
	ls -l "$BIN"
done
file target/armv7-unknown-linux-gnueabihf/release/vortex-fb 2>/dev/null | cut -c1-120
arm-linux-gnueabi-nm -u target/armv7-unknown-linux-gnueabihf/release/vortex-fb | head -5
