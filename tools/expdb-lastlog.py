#!/usr/bin/env python3
"""Extract the last kernel log MTK stashed in the `expdb` partition.

expdb holds a ram_console region with the previous boot's log. It is plain text
with NUL padding, so it can be recovered by locating the log markers rather than
by parsing MTK's headers, which vary between releases.

We care about the boot that died: our custom kernel lit the display and then
rebooted before USB came up. The panic lines here say where.
"""
import re
import sys

path = sys.argv[1] if len(sys.argv) > 1 else r"device-dump\expdb.bin"
d = open(path, "rb").read()
print(f"{path}: {len(d):,} bytes\n")

# Report which boots are even present, newest marker first.
for marker in [b"Booting Linux", b"Linux version", b"Kernel panic",
               b"Unable to mount root", b"Internal error: Oops"]:
    n = d.count(marker)
    if n:
        print(f"  {marker.decode():24} x{n}")

# The interesting kernel is ours: it is the one whose banner mentions our panel.
PANEL = b"st7789p3"
DBI = b"DBI"
print(f"\n  panel name mentions      x{d.count(PANEL)}")
print(f"  'DBI' mentions           x{d.count(DBI)}")


def printable_runs(chunk, minlen=40):
    """Yield (offset, text) for long printable spans, which is where logs live."""
    for m in re.finditer(rb"[ -~\t\r\n]{%d,}" % minlen, chunk):
        yield m.start(), m.group().decode("ascii", "replace")


print("\n===== locating log region(s) =====")
regions = []
for off, text in printable_runs(d):
    if "Booting Linux" in text or "Linux version" in text:
        regions.append((off, text))
        print(f"  log starts at {off:#08x} ({len(text):,} printable bytes)")

if not regions:
    print("  no 'Booting Linux' found; dumping the longest printable runs instead")
    runs = sorted(((len(t), o, t) for o, t in printable_runs(d)), reverse=True)[:3]
    for n, o, t in runs:
        print(f"  run at {o:#08x}: {n:,} bytes")

print("\n===== panic / oops / mount context =====")
for off, text in regions:
    lines = text.splitlines()
    for i, line in enumerate(lines):
        if re.search(r"panic|Oops|Internal error|Unable to mount|VFS:|Call trace|"
                     r"Kernel BUG|Unable to handle|not syncing|reboot", line, re.I):
            lo = max(0, i - 2)
            hi = min(len(lines), i + 4)
            print(f"\n--- around line {i} @ {off:#x} ---")
            for l in lines[lo:hi]:
                print("   ", l[:200])

print("\n===== tail of the last log (what it was doing when it died) =====")
if regions:
    off, text = regions[-1]
    for l in text.splitlines()[-40:]:
        print("   ", l[:200])
