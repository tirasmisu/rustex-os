#!/usr/bin/env python3
"""Inspect the region appended after the ramdisk in the stock boot image.

The v2 header claims a 73,227-byte dtb at 0x44000000, but the bytes where it
should start are not an FDT magic, so this reports what is actually there
instead of trusting the header.
"""
import struct
import sys

path = sys.argv[1] if len(sys.argv) > 1 else r"device-dump\boot_a.live.bin"
d = open(path, "rb").read()
base = 0x0101c800
print("first 64 bytes at the claimed dtb offset:")
chunk = d[base:base + 64]
for i in range(0, len(chunk), 16):
    row = chunk[i:i + 16]
    print(f"  {base + i:#010x}  {row.hex(' '):<47}  "
          + "".join(chr(c) if 32 <= c < 127 else "." for c in row))

# Where is a real FDT, if anywhere?
magic_be = b"\xd0\x0d\xfe\xed"
hits = []
start = 0
while True:
    i = d.find(magic_be, start)
    if i == -1:
        break
    (totalsize,) = struct.unpack_from(">I", d, i + 4)
    hits.append((i, totalsize))
    start = i + 1
print(f"\nFDT magic occurrences: {len(hits)}")
for off, tot in hits[:8]:
    print(f"  {off:#010x}  totalsize={tot:,}")

# Characterise the padding tail.
tail = d[base + 73227:]
print(f"\nafter dtb ({base + 73227:#010x}), {len(tail):,} bytes to EOF")
uniq = sorted(set(tail))
print(f"  distinct byte values: {len(uniq)} -> {uniq[:8]}{' ...' if len(uniq) > 8 else ''}")
