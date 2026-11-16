#!/usr/bin/env python3
"""
lcmscan.py -- hunt for display (LCM) code and init sequences inside a binary.

Why this exists
---------------
`gc9305_dbi_c_4wire` and `st7789p3_dbi_4wire` exist in no public source tree, so
the kernel driver that lights this panel has to be written from scratch. But the
vendor shipped a *working* one inside `lk_a.bin` and the boot image. If we can
recover the real init sequence, the hardest unknown in the port disappears.

This scans a flat binary for:

  * LCM / panel related ASCII strings, with file offsets
  * hexadecimal byte dumps around any hit
  * candidate init tables: runs of short, mostly-low bytes, which is what an
    MTK `lcm_init[]` array looks like in a stripped binary

    python tools/lcmscan.py lk_a.bin
    python tools/lcmscan.py lk_a.bin --grep gc9305
    python tools/lcmscan.py lk_a.bin --dump 0x1234 --len 256
"""

from __future__ import annotations

import argparse
import re
import sys

KEYWORDS = (
    "gc9305", "st7789", "lcm", "LCM", "dbi", "DBI", "panel", "PANEL",
    "nt35510", "ili9", "ILI9", "rm671", "jd9", "hx83", "otm", "fl1080",
)

MIN_STR = 4


def ascii_runs(data: bytes):
    """Yield (offset, text) for printable-ASCII runs."""
    for m in re.finditer(rb"[ -~]{%d,}" % MIN_STR, data):
        yield m.start(), m.group().decode("ascii", "replace")


def dump(data: bytes, offset: int, length: int) -> None:
    chunk = data[offset:offset + length]
    for i in range(0, len(chunk), 16):
        row = chunk[i:i + 16]
        hexpart = " ".join(f"{b:02x}" for b in row)
        txt = "".join(chr(b) if 32 <= b < 127 else "." for b in row)
        print(f"  {offset + i:08x}  {hexpart:<47}  {txt}")


def find_tables(data: bytes, start: int, end: int, min_len: int = 20) -> list:
    """
    Heuristic: an LCM init table is a run of words where most values are small
    (< 0x100) and a few are high (command bytes). Look for dense, low-entropy
    runs in the vicinity of a panel string.
    """
    out = []
    run_start = None
    run_len = 0
    for i in range(start, min(end, len(data))):
        b = data[i]
        if b == 0x00:
            # zeros are usually alignment padding, not table data
            if run_len >= min_len:
                out.append((run_start, run_len))
            run_start, run_len = None, 0
            continue
        if run_start is None:
            run_start = i
        run_len += 1
    if run_len >= min_len:
        out.append((run_start, run_len))
    return out


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--grep", help="only show strings containing this (case-insensitive)")
    ap.add_argument("--context", type=int, default=0,
                    help="also dump N bytes around each string hit")
    ap.add_argument("--dump", help="hex dump at this offset (0x.. or decimal)")
    ap.add_argument("--len", type=int, default=256, help="length for --dump")
    ap.add_argument("--tables", action="store_true",
                    help="scan for candidate init tables")
    args = ap.parse_args(argv)

    with open(args.binary, "rb") as f:
        data = f.read()
    print(f"{args.binary}: {len(data):,} bytes\n")

    if args.dump:
        off = int(args.dump, 0)
        dump(data, off, args.len)
        return 0

    hits = []
    seen = set()
    for off, s in ascii_runs(data):
        if not any(k in s for k in KEYWORDS):
            continue
        if args.grep and args.grep.lower() not in s.lower():
            continue
        if (off, s) in seen:
            continue
        seen.add((off, s))
        hits.append((off, s))

    print(f"{len(hits)} panel-related string(s):\n")
    for off, s in hits:
        print(f"  {off:#010x}  {s[:100]}")

    if args.context:
        for off, s in hits:
            lo = max(0, off - args.context)
            print(f"\n--- context around {off:#x} ({s[:40]}) ---")
            dump(data, lo, args.context * 2)

    if args.tables:
        print("\ncandidate init tables near hits:")
        for off, s in hits:
            for tstart, tlen in find_tables(data, off, off + 0x800):
                print(f"  {tstart:#010x}  len {tlen:<5} near {s[:32]}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
