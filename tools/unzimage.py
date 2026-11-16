#!/usr/bin/env python3
"""
unzimage.py -- decompress an ARM zImage payload and report what came out.

Why: the kernel on this device ships as a zImage (`0x016f2818` at offset 0x24)
whose payload is gzip-compressed. Kernel rodata -- and therefore the MTK LCM
driver tables needed for the port -- only becomes searchable once it is
decompressed. A zImage's opening bytes are `mov r0, r0`, which is easy to
mistake for an uncompressed Image; it is not one.

    python tools/unzimage.py kernel.img --out vmlinux.bin
"""

from __future__ import annotations

import argparse
import struct
import sys
import zlib

SIG_GZIP = b"\x1f\x8b\x08"
ZIMAGE_MAGIC = 0x016F2818


def find_payload(d: bytes) -> int:
    """Return the offset of the first gzip member that actually decompresses."""
    start = 0
    while True:
        i = d.find(SIG_GZIP, start)
        if i < 0:
            raise SystemExit("no gzip payload found")
        try:
            zlib.decompressobj(31).decompress(d[i:i + 65536])
            return i
        except zlib.error:
            start = i + 1


def decompress(d: bytes, off: int) -> bytes:
    out = bytearray()
    obj = zlib.decompressobj(31)
    chunk = 1 << 20
    pos = off
    while pos < len(d):
        block = d[pos:pos + chunk]
        if not block:
            break
        try:
            out += obj.decompress(block)
        except zlib.error as e:
            print(f"  stopped at {pos:#x}: {e}", file=sys.stderr)
            break
        pos += chunk
        if obj.eof:
            break
    try:
        out += obj.flush()
    except zlib.error:
        pass
    return bytes(out)


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("image")
    ap.add_argument("--out", default="vmlinux.bin")
    args = ap.parse_args(argv)

    with open(args.image, "rb") as f:
        d = f.read()
    print(f"input: {len(d):,} bytes")

    magic = struct.unpack_from("<I", d, 0x24)[0] if len(d) > 0x28 else 0
    if magic == ZIMAGE_MAGIC:
        print("  zImage magic 0x016f2818 present")
    else:
        print(f"  no zImage magic at 0x24 (found {magic:#x}); trying anyway")

    off = find_payload(d)
    print(f"  gzip payload at {off:#x}")

    out = decompress(d, off)
    print(f"decompressed: {len(out):,} bytes")

    if len(out) < 1 << 20:
        print("  FAIL suspiciously small -- decompression probably failed")
        return 1

    # A real vmlinux carries the version banner in rodata.
    banner = b"Linux version"
    idx = out.find(banner)
    if idx >= 0:
        end = out.find(b"\x00", idx)
        print(f"  banner: {out[idx:end].decode('ascii', 'replace')}")
    else:
        print("  WARN no 'Linux version' banner -- may not be a kernel")

    with open(args.out, "wb") as f:
        f.write(out)
    print(f"\nwrote {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
