#!/usr/bin/env bash
# Two-way config diff: enabled only in ours, and same symbol with different values.
S=$(mktemp); O=$(mktemp)
zcat /mnt/c/Users/edu09/Documents/VortexOS/device-dump/kernel/config-stock.gz | grep -E '^CONFIG_' | sort > $S
grep -E '^CONFIG_' /root/vortexos/kernel/out/.config.base | sort > $O
echo "=== value differs (stock | ours) ==="
join -t= -j1 <(sed 's/=/=/' $S) <(sed 's/=/=/' $O) 2>/dev/null | awk -F= '$2 != $3 {print $1": "$2"  |  "$3}'
echo
echo "=== set in ours, absent/unset in stock ==="
comm -13 <(cut -d= -f1 $S) <(cut -d= -f1 $O) | head -80
echo "(total: $(comm -13 <(cut -d= -f1 $S) <(cut -d= -f1 $O) | wc -l))"
rm -f $S $O
grep -rn 'config.base' /mnt/c/Users/edu09/Documents/VortexOS/tools/*.sh 2>/dev/null | head -5
