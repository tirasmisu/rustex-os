#!/usr/bin/env bash
# Rust toolchain for 32-bit ARM Android. no_std + raw syscalls, so no NDK is
# needed: the binary links with the plain arm cross gcc and uses no libc.
set -e
export CARGO_HOME=/root/.cargo RUSTUP_HOME=/root/.rustup
if [ ! -x /root/.cargo/bin/rustc ]; then
    curl -sSf https://sh.rustup.rs -o /tmp/rustup-init.sh
    sh /tmp/rustup-init.sh -y --profile minimal --default-toolchain stable \
        --no-modify-path 2>&1 | tail -3
fi
/root/.cargo/bin/rustup target add armv7-unknown-linux-gnueabihf 2>&1 | tail -2
/root/.cargo/bin/rustc --version
/root/.cargo/bin/rustc --print target-list | grep -c armv7-
