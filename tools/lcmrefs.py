#!/usr/bin/env python3
"""
lcmrefs.py -- diagnostic: who points at each candidate LCM table?

Answers one question per candidate: is its address referenced anywhere in the
image, and if so how far from the driver entry points? Distinguishes three
cases that lead to different next steps:

  * referenced near an entry point  -> attribution is settled
  * referenced somewhere else       -> likely a different driver's table
  * not referenced at all           -> probably not a table (decode was lucky)
"""

from __future__ import annotations

import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lcmtable import scan as scan_tables  # noqa: E402

BASE = 0xC0008000
ANCHORS = {
    "st7789p3": (0x829720, 0x829B14, 0x829B70),
    "gc9305": (0x828F34, 0x8294CC, 0x829518),
}


def find_pointer(d: bytes, value: int, limit: int = 64) -> list[int]:
    pat = struct.pack("<I", value)
    out, start = [], 0
    while len(out) < limit:
        i = d.find(pat, start)
        if i < 0:
            break
        out.append(i)
        start = i + 1
    return out


def main() -> int:
    path = sys.argv[1]
    with open(path, "rb") as f:
        d = f.read()

    tables = scan_tables(d, 12)
    print(f"{len(tables)} candidate table(s); anchors: "
          f"{ {k: hex(v[0]) for k, v in ANCHORS.items()} }\n")
    print(f"{'table':>12} {'VA':>12} {'refs':>5}  nearest")

    for off, words, entries in tables:
        va = BASE + off
        refs = find_pointer(d, va)
        nearest = "-"
        if refs:
            best = None
            for r in refs:
                for name, anchors in ANCHORS.items():
                    for a in anchors:
                        dist = abs(r - a)
                        if best is None or dist < best[0]:
                            best = (dist, name, r)
            dist, name, r = best
            nearest = f"{name} +{-dist:#x}" if r > 0 else name
            nearest = f"{name} ({dist:#x} away, ref @{r:#x})"
        print(f"{off:#12x} {va:#12x} {len(refs):>5}  {nearest}")

    return 0


if __name__ == "__main__":
    sys.exit(main())
