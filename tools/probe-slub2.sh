#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro
echo "===== tail of setup_slub_debug ====="
sed -n '1300,1360p' "$K/mm/slub.c"
echo
echo "===== page_owner boot param ====="
grep -n '__setup' "$K/mm/page_owner.c"
grep -n -A22 'static int __init.*page_owner' "$K/mm/page_owner.c" | head -40
