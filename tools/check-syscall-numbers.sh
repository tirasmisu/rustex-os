#!/usr/bin/env bash
# Verify every hardcoded ARM EABI syscall number in the OS against the kernel's
# own table.
#
# There is no compile-time check for these: a wrong number is a perfectly valid
# call to a *different* syscall, so it fails at runtime in whichever way that
# other syscall fails. That is how `unlinkat = 332` (readlinkat) removed nothing
# for months while every caller ignored the return value, and how
# `init_module = 105` (getitimer) made insmod look like a broken driver.
#
# Run from anywhere. Exit status is 1 if any constant disagrees with the table.
set -uo pipefail

cd "$(dirname "$0")/.." || exit 1

TBL=${TBL:-/root/vortexos/kernel/astro/arch/arm/tools/syscall.tbl}
[ -f "$TBL" ] || { echo "missing $TBL (this is the ground truth)" >&2; exit 1; }

bad=0
checked=0
for f in os/src/*.rs; do
	[ -f "$f" ] || continue
	# const SYS_X: usize = 123;
	while read -r name value; do
		[ -n "${name:-}" ] || continue
		case "$name" in
		SYSLOG_ACTION_*|SIGKILL) continue ;;
		esac
		# SYS_OPENAT -> openat, SYS_INIT_MODULE -> init_module
		want=$(printf '%s' "${name#SYS_}" | tr 'A-Z' 'a-z')
		have=$(awk -v N="$value" '$1 == N {print $3; exit}' "$TBL")
		checked=$((checked + 1))
		if [ "$have" != "$want" ]; then
			printf 'MISMATCH  %-24s = %-4s  but %s is %s\n' \
				"$name" "$value" "$value" "${have:-<absent>}"
			bad=$((bad + 1))
		fi
	done < <(sed -n 's/^[[:space:]]*const \(SYS_[A-Z0-9_]*\): usize = \([0-9][0-9]*\);.*$/\1 \2/p' "$f")
done

printf '%d syscall constants checked, %d wrong\n' "$checked" "$bad"
[ "$bad" -eq 0 ]
