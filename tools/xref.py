#!/usr/bin/env python3
"""
xref.py -- resolve pointers inside a raw kernel Image.

A flat ARM Image has no symbol table, but it is position-dependent: the code
contains absolute pointers into itself. So a string's address can be found by
searching for `base + file_offset`. Once one base validates, everything else
(and every code/data pointer) becomes resolvable.

    python tools/xref.py vmlinux.bin --addr 0xfefec1
    python tools/xref.py vmlinux.bin --addr 0xfefec1 --word-dump 0x40
    python tools/xref.py vmlinux.bin --addr 0xec6198 --only-hit
"""

from __future__ import annotations

import argparse
import struct
import sys

# Common 32-bit ARM kernel link bases. The first one that produces hits wins.
BASES = (0xC0008000, 0xC0000000, 0x40008000, 0x80008000, 0x80000000, 0x00008000)


def u32(d: bytes, off: int) -> int:
    return struct.unpack_from("<I", d, off)[0]


def find_pointer(d: bytes, value: int) -> list[int]:
    pat = struct.pack("<I", value)
    out = []
    start = 0
    while True:
        i = d.find(pat, start)
        if i < 0:
            break
        out.append(i)
        start = i + 1
    return out


def word_dump(d: bytes, off: int, count: int) -> None:
    for i in range(count):
        o = off + i * 4
        if o + 4 > len(d):
            break
        w = u32(d, o)
        ascii_part = "".join(chr(b) if 32 <= b < 127 else "." for b in d[o:o + 4])
        print(f"  +{i * 4:03x}  {o:#010x}  {w:#010x}  {ascii_part}")


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("image")
    ap.add_argument("--addr", required=True,
                    help="file offset to find pointers to (0x..)")
    ap.add_argument("--base", help="force a base instead of probing")
    ap.add_argument("--word-dump", type=int, default=0, metavar="N",
                    help="dump N words at each hit")
    ap.add_argument("--only-hit", action="store_true",
                    help="print nothing if there are no hits")
    args = ap.parse_args(argv)

    with open(args.image, "rb") as f:
        d = f.read()
    target = int(args.addr, 0)

    bases = [int(args.base, 0)] if args.base else list(BASES)
    chosen = None
    hits = []
    for base in bases:
        h = find_pointer(d, base + target)
        if h:
            chosen, hits = base, h
            break

    if not hits:
        if not args.only_hit:
            print(f"no pointer to {target:#x} found for any known base")
        return 1

    print(f"base     : {chosen:#x}")
    print(f"target VA: {chosen + target:#x}  (file {target:#x})")
    print(f"{len(hits)} reference(s):")

    for h in hits[:32]:
        print(f"  at {h:#010x}"
              + ("  <- points at itself?" if h == target else ""))
        if args.word_dump:
            word_dump(d, h, args.word_dump)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
