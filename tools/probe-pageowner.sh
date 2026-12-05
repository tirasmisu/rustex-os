#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro
echo "===== page_owner boot parameter ====="
grep -n "page_owner" "$K/mm/page_owner.c" | grep -iE "setup|param|enabled" | head -20
echo
echo "===== relevant config ====="
grep -E "^CONFIG_(PAGE_OWNER|DEBUG_VM|SLUB_DEBUG|SLUB_DEBUG_ON|SLUB_CPU_PARTIAL|INIT_ON_ALLOC|INIT_ON_FREE|DEBUG_PAGEALLOC|DEBUG_OBJECTS)" /root/vortexos/kernel/out/.config
echo
echo "===== setup_page_owner body ====="
grep -n -A30 "setup_page_owner" "$K/mm/page_owner.c" | head -45
