#!/usr/bin/env python3
"""Show what our kernel actually logged, from the expdb ram_console region."""
import re
import sys

d = open(sys.argv[1] if len(sys.argv) > 1 else r"device-dump\expdb.bin", "rb").read()

# Recover the printable log regions and stitch the widest one.
runs = [(m.start(), m.group().decode("ascii", "replace"))
        for m in re.finditer(rb"[ -~\t\r\n]{2000,}", d)]
runs.sort(key=lambda r: -len(r[1]))
print("region sizes:", [f"{o:#x}:{len(t):,}" for o, t in runs[:4]])

text = runs[0][1]
lines = text.splitlines()
print(f"\nregion {runs[0][0]:#x}: {len(lines):,} lines")
print("\n===== first 25 lines =====")
for l in lines[:25]:
    print("  ", l[:200])

print("\n===== lines mentioning st7789p3 =====")
hits = [i for i, l in enumerate(lines) if "st7789p3" in l]
print(f"  {len(hits)} lines")
for i in hits[:25]:
    print(f"  [{i}] {lines[i][:200]}")

print("\n===== lines mentioning panic/error/mount =====")
pat = re.compile(r"panic|Oops|Internal error|Unable to mount|VFS:|not syncing|"
                 r"Call trace|BUG:|Unable to handle|Kernel Offset", re.I)
for i, l in enumerate(lines):
    if pat.search(l):
        print(f"  [{i}] {l[:200]}")

print("\n===== last 30 lines =====")
for l in lines[-30:]:
    print("  ", l[:200])
