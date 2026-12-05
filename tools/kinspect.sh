#!/usr/bin/env bash
# Inspect the two build failures.
set -u
K=/root/vortexos/kernel/astro

echo "=== proc-v7.S around 639 ==="
sed -n '625,650p' "$K/arch/arm/mm/proc-v7.S"

echo
echo "=== keyslot-manager.h around 95-105 ==="
sed -n '88,108p' "$K/include/linux/keyslot-manager.h"
