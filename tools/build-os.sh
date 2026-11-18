#!/usr/bin/env bash
# Build the Rust OS probe for 32-bit ARM.
set -e
export CARGO_HOME=/root/.cargo RUSTUP_HOME=/root/.rustup
export PATH=/root/.cargo/bin:$PATH
cd /mnt/c/Users/edu09/Documents/VortexOS/os
cargo build --release 2>&1 | tail -20
BIN=target/armv7-unknown-linux-gnueabihf/release/vortex-fb
ls -l $BIN
file $BIN 2>/dev/null | cut -c1-120
arm-linux-gnueabi-nm -u $BIN | head -5
