#!/usr/bin/env python3
"""Probe the stock vmlinux for the DBI display path.

Answers one question: does the shipped mt6739 kernel contain a DBI display
engine, or is the panel driven some other way? The astro reference tree has
DISP_MODULE_DBI in its topology tables but no ddp_dbi.c, so this decides
whether porting the panel is an LCM-driver job or a whole-display-path job.
"""
import re
import sys

path = sys.argv[1] if len(sys.argv) > 1 else r"device-dump\kernel\vmlinux.bin"
d = open(path, "rb").read()
print(f"image: {len(d):,} bytes\n")

pats = [
    b"dbi0", b"ddp_dbi", b"DBI_SEL", b"dbi_config", b"disp_dbi",
    b"mediatek,dbi", b"lcm_params-dbi", b"DBI0", b"SERIAL_DBI",
    b"DISP_T_DBI", b"dbi_", b"DBICON", b"DBI_CON",
]
for p in pats:
    hits = [m.start() for m in re.finditer(re.escape(p), d)]
    print(f"{p.decode():18} {len(hits):5}  first={[hex(h) for h in hits[:4]]}")

print("\n--- contexts ---")
seen = set()
for p in [b"ddp_dbi", b"dbi_config", b"dbi0", b"lcm_params-dbi"]:
    for i in [m.start() for m in re.finditer(re.escape(p), d)][:6]:
        ctx = d[max(0, i - 48):i + 80]
        if ctx in seen:
            continue
        seen.add(ctx)
        print(f"{hex(i)}: {ctx!r}")
