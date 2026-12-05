#!/usr/bin/env bash
set -u
f=/root/vortexos/kernel/astro/drivers/tty/vt/selection.c
echo "=== definitions ==="
grep -n 'int set_selection' "$f"
echo
echo "=== guard test (count) ==="
grep -c '^int set_selection(const struct tiocl_selection __user \*v,$' "$f" || true
echo
echo "=== raw bytes of both signature lines ==="
grep -n 'int set_selection(const' "$f" | while IFS=: read -r ln rest; do
  echo "line $ln:"
  sed -n "${ln}p" "$f" | cat -A
done
echo
echo "=== python3 present? ==="
command -v python3 || echo "NO python3"
