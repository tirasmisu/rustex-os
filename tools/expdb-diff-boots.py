#!/usr/bin/env python3
"""Diff the LK boot log of the failed (custom boot) run against a healthy stock run.

Both are taken from the same `expdb` ram_console buffer on the same device, so
the only difference is the boot image. Whatever diverges is what LK choked on.
"""
import difflib
import re
import sys


def log_lines(path):
    d = open(path, "rb").read()
    runs = [(m.start(), m.group().decode("ascii", "replace"))
            for m in re.finditer(rb"[ -~\t\r\n]{2000,}", d)]
    runs.sort(key=lambda r: -len(r[1]))
    if not runs:
        return []
    off, text = runs[0]
    # Normalise the leading "[123] " cycle counter so alignment is textual.
    out = []
    for l in text.splitlines():
        l = re.sub(r"^\[\s*\d+\]\s*", "", l).strip()
        if l:
            out.append(l)
    return out


a = log_lines(sys.argv[1])   # failed custom boot
b = log_lines(sys.argv[2])   # healthy stock boot
print(f"failed run: {len(a)} lines   healthy run: {len(b)} lines\n")

# Find the userland/boot stage boundary and compare from there on.
def tail_from(lines, marker):
    for i, l in enumerate(lines):
        if marker in l:
            return i
    return None


ka, kb = tail_from(a, "initializing target"), tail_from(b, "initializing target")
print("=== where each run reaches 'initializing target' ===")
print(f"  failed : line {ka}")
print(f"  healthy: line {kb}\n")

if ka is not None and kb is not None:
    A, B = a[ka:ka + 60], b[kb:kb + 60]
    print("=== unified diff, 60 lines from 'initializing target' ===")
    for line in difflib.unified_diff(A, B, "failed", "healthy", lineterm="", n=6):
        print(line[:220])

print("\n=== avb / boot-state lines, failed ===")
for l in a:
    if re.search(r"avb|orange|boot state|vfy|verify", l, re.I):
        print("   F:", l[:200])

print("\n=== avb / boot-state lines, healthy ===")
for l in b:
    if re.search(r"avb|orange|boot state|vfy|verify", l, re.I):
        print("   H:", l[:200])
