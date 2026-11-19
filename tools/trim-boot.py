#!/usr/bin/env python3
"""Trim a boot image to the bytes it actually uses.

Why
---
Our boot_a is a 25 MB partition image, but the stub only occupies about 8 MB of
it: a page of header, then kernel, ramdisk, (second), and -- for header v2 -- the
DTB, each padded to the page size. Everything past that is zero slack.

Cutting it matters because writing 25 MB over BROM on a flat battery is what
drained the phone in the first place. The trimmed image writes in about a third
of the time, so the DA is resident for far less of it.

The DTB is the part that is easy to miss: it lives at offset 1648 in a v2 header,
not with the other sizes, so a naive kernel+ramdisk+second total comes out
73,728 bytes short. This tool was checked against a known-good trim of
boot_a.stub.img (8,034,304 bytes) and reproduces it exactly.

Usage
-----
    python tools\\trim-boot.py build/boot_a.tele.img build/boot_a.tele.trim.img
    python tools\\trim-boot.py --report build/boot_a.stub.img
"""

import argparse
import struct
import sys

MAGIC = b"ANDROID!"


def layout(data):
    """Return (used_bytes, page_size, parts) for a boot image."""
    if data[:8] != MAGIC:
        raise ValueError("not an Android boot image (no ANDROID! magic)")
    ks, ka, rs, ra = struct.unpack("<IIII", data[8:24])
    ss, sa, ta, ps = struct.unpack("<IIII", data[24:40])
    version = struct.unpack("<I", data[40:44])[0]
    if version >= 2 and len(data) >= 1652:
        dtb = struct.unpack("<I", data[1648:1652])[0]
    elif version == 1:
        # v1 keeps the DTB inside the second stage; nothing extra to account for.
        dtb = 0
    else:
        dtb = 0

    def aligned(n):
        return (n + ps - 1) // ps * ps

    used = ps + aligned(ks) + aligned(rs) + aligned(ss) + aligned(dtb)
    parts = [("header", ps), ("kernel", ks), ("ramdisk", rs),
             ("second", ss), ("dtb", dtb)]
    return used, ps, parts


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("src")
    ap.add_argument("dst", nargs="?")
    ap.add_argument("--report", action="store_true",
                    help="only print the layout")
    args = ap.parse_args()

    data = open(args.src, "rb").read()
    used, ps, parts = layout(data)
    print(f"{args.src}: {len(data):,} bytes, page {ps}")
    for name, size in parts:
        print(f"    {name:<8} {size:>12,}")
    print(f"    used     {used:>12,}  ({used / len(data) * 100:.1f}% of the image)")

    if args.report or not args.dst:
        return 0
    if used > len(data):
        print("computed size exceeds the file; refusing to trim", file=sys.stderr)
        return 1

    out = bytearray(data[:used])
    open(args.dst, "wb").write(out)
    print(f"wrote {args.dst}: {len(out):,} bytes "
          f"({len(data) - len(out):,} bytes of slack dropped)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
