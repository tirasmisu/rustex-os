#!/usr/bin/env bash
# Build just vortex-init and show the compiler's own diagnostics verbatim.
set -o pipefail
export CARGO_HOME=/root/.cargo
export RUSTUP_HOME=/root/.rustup
export PATH=/root/.cargo/bin:$PATH
cd /mnt/c/Users/edu09/Documents/VortexOS/os || exit 1
cargo build --release --bin vortex-init "$@" 2>&1 | tail -60
