#!/usr/bin/env bash
set -u
CFG=/root/vortexos/kernel/out/.config
STOCK=/tmp/config-stock
zcat /mnt/c/Users/edu09/Documents/VortexOS/device-dump/kernel/config-stock.gz > "$STOCK" 2>/dev/null || true

echo "===== heavy debug knobs: ours vs stock ====="
for k in SLUB_DEBUG SLUB_DEBUG_ON PAGE_OWNER DEBUG_VM PROVE_LOCKING LOCKDEP DEBUG_ATOMIC_SLEEP \
         DEBUG_SPINLOCK DEBUG_MUTEXES DEBUG_LIST DEBUG_OBJECTS DEBUG_PAGEALLOC DEBUG_SLAB \
         KASAN KMEMLEAK DEBUG_INFO FTRACE FUNCTION_TRACER STACKTRACE TRACEPOINTS \
         MTK_AEE_FENCE MTK_AEE_IPANIC DEBUG_KERNEL SCHED_DEBUG FTRACE_SYSCALLS \
         KALLSYMS_ALL PRINTK_TIME PROVE_RCU DEBUG_PREEMPT; do
  o=$(grep -E "^(# )?CONFIG_${k}(=| is not set)" "$CFG" 2>/dev/null | head -1)
  s=$(grep -E "^(# )?CONFIG_${k}(=| is not set)" "$STOCK" 2>/dev/null | head -1)
  printf '%-22s ours=%-40s stock=%s\n' "$k" "${o:-<absent>}" "${s:-<absent>}"
done
