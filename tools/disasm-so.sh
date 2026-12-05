#!/usr/bin/env bash
# Disassemble named functions from an Android ARM shared library (Thumb-2).
#   disasm-so.sh lib.so 'RilAtciClient::processCommands' ...
# Prints each function with its string references resolved.
set -u
LIB=$1; shift
OD=arm-linux-gnueabi-objdump
NM=arm-linux-gnueabi-nm
for want in "$@"; do
    line=$($NM -D -C -S "$LIB" | grep -F " $want(" | head -1)
    [ -n "$line" ] || { echo "not found: $want"; continue; }
    addr=$((16#$(echo "$line" | awk '{print $1}')))
    size=$((16#$(echo "$line" | awk '{print $2}')))
    start=$((addr & ~1))
    echo "===== $want  @ $(printf '%#x' $start) size $size"
    $OD -d -M force-thumb --start-address=$start --stop-address=$((start + size)) "$LIB" \
        | sed -n '/^ *[0-9a-f]*:/p'
done
