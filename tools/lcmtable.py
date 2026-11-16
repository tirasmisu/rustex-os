#!/usr/bin/env python3
"""
lcmtable.py -- recover MTK LCM init sequences from a kernel image.

Background
----------
`st7789p3_dbi_4wire` and `gc9305_dbi_c_4wire` have no public source, so a port
has to reimplement the panel init. The vendor kernel already contains working
tables, and they are recoverable because of their layout:

    typedef struct {
        unsigned int cmd;
        unsigned int count;
        unsigned int para_list[32];
    } lcm_setting_table_t;

Stored little-endian, that means three of every four bytes are zero, and a table
decodes cleanly as `cmd, count, count*params` repeated until the run ends. That
structural check -- "can this run be consumed exactly as
(cmd,count,params) tuples?" -- is what makes a candidate trustworthy rather
than a lucky stretch of zeros.

    python tools/lcmtable.py vmlinux.bin
    python tools/lcmtable.py vmlinux.bin --min-words 16 --verbose
"""

from __future__ import annotations

import argparse
import struct
import sys

MAX_PARAMS = 32

# DCS/DBI commands commonly seen in a panel power-on sequence. Used only to
# rank candidates, never to accept one on its own.
KNOWN_DCS = {
    0x01, 0x10, 0x11, 0x13, 0x20, 0x21, 0x22, 0x28, 0x29, 0x2A, 0x2B, 0x2C,
    0x30, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x3C, 0x44, 0x51,
    0x53, 0x55, 0x5A, 0xB0, 0xB1, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8,
    0xB9, 0xBA, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xC0, 0xC1, 0xC2, 0xC3, 0xC4,
    0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xCB, 0xCC, 0xD0, 0xD1, 0xD2, 0xD3,
    0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA, 0xDB, 0xDC, 0xDD, 0xDE, 0xDF,
    0xE0, 0xE1, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA, 0xEB,
    0xEC, 0xED, 0xEE, 0xEF, 0xF0, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7,
    0xF8, 0xF9, 0xFA, 0xFB, 0xFC, 0xFD, 0xFE, 0xFF,
}


def u32(d: bytes, off: int) -> int:
    return struct.unpack_from("<I", d, off)[0]


def is_small_word(d: bytes, off: int) -> bool:
    """A table word is a command byte or a small parameter."""
    w = u32(d, off)
    if w > 0xFFFF:
        return False
    zero_bytes = sum(1 for b in d[off:off + 4] if b == 0)
    return zero_bytes >= 2


def decode_table(d: bytes, start: int, nwords: int):
    """Try to consume the run as (cmd,count,params) tuples. Return entries or None."""
    entries = []
    i = 0
    while i < nwords:
        if i + 2 > nwords:
            return None
        cmd = u32(d, start + i * 4)
        count = u32(d, start + (i + 1) * 4)
        if cmd > 0xFF or count > MAX_PARAMS:
            return None
        i += 2
        if i + count > nwords:
            return None
        params = [u32(d, start + (i + k) * 4) for k in range(count)]
        i += count
        entries.append((cmd, count, params))

    # Reject degenerate decodes: a real sequence has several entries and at
    # least two recognised panel commands.
    if len(entries) < 4:
        return None
    known = sum(1 for c, _, _ in entries if c in KNOWN_DCS)
    if known < 2:
        return None
    return entries


def scan(d: bytes, min_words: int):
    n = len(d)
    found = []
    off = 0
    while off < n - 8:
        if not is_small_word(d, off):
            off += 4
            continue
        # measure the run
        run = 0
        p = off
        while p < n - 4 and is_small_word(d, p):
            run += 1
            p += 4
        if run >= min_words:
            entries = decode_table(d, off, run)
            if entries:
                found.append((off, run, entries))
        off = p if run else off + 4
    return found


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("image")
    ap.add_argument("--min-words", type=int, default=12)
    ap.add_argument("--verbose", action="store_true")
    args = ap.parse_args(argv)

    with open(args.image, "rb") as f:
        d = f.read()
    print(f"{args.image}: {len(d):,} bytes\n")

    hits = scan(d, args.min_words)
    print(f"{len(hits)} structurally valid LCM table(s)\n")

    for off, words, entries in hits:
        known = sum(1 for c, _, _ in entries if c in KNOWN_DCS)
        print(f"@{off:#010x}  {len(entries)} entries, {words} words, "
              f"{known} known DCS cmd(s)")
        if args.verbose or len(hits) <= 4:
            for cmd, count, params in entries:
                p = " ".join(f"{v:02X}" for v in params)
                mark = "" if cmd in KNOWN_DCS else "   ?"
                print(f"    {cmd:02X}  [{count}]  {p}{mark}")
            print()

    return 0 if hits else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
