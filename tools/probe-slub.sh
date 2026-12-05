#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro
echo "===== slub: '-' handling ====="
awk '/case .-.:/,/break;/' "$K/mm/slub.c" | head -20
echo
echo "===== slub: setup function head ====="
grep -n -A30 'static int __init setup_slub_debug' "$K/mm/slub.c" | head -50
echo
echo "===== page_owner setup ====="
grep -n -B2 -A20 'page_owner_setup' "$K/mm/page_owner.c" | head -40
