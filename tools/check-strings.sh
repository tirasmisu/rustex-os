#!/usr/bin/env bash
cd /mnt/c/Users/edu09/Documents/VortexOS/os || exit 1
B=target/armv7-unknown-linux-gnueabihf/release/vortex-init
for s in "cgatt1 " "eiaapn " "detached" "no-final" "pttynwcmd"; do
	printf '%s => ' "$s"
	grep -ac "$s" "$B"
done