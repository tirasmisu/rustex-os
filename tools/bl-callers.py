#!/usr/bin/env python3
"""List ARM BL/B call sites to given VAs in a raw kernel image, and print strings.

    python tools/bl-callers.py vmlinux.bin --to c082f754 --str c10bab5b
"""
import argparse
import struct

BASE = 0xC0008000

ap = argparse.ArgumentParser()
ap.add_argument("image")
ap.add_argument("--to", nargs="*", default=[])
ap.add_argument("--str", nargs="*", default=[])
ap.add_argument("--word", nargs="*", default=[])
a = ap.parse_args()
d = open(a.image, "rb").read()

targets = {int(t, 16) for t in a.to}
if targets:
    words = struct.unpack_from(f"<{len(d) // 4}I", d)
    for i, w in enumerate(words):
        if (w & 0x0E000000) != 0x0A000000 or (w >> 28) == 0xF:
            continue
        imm = w & 0x00FFFFFF
        if imm & 0x800000:
            imm -= 1 << 24
        pc = BASE + 4 * i
        dst = pc + 8 + (imm << 2)
        if dst in targets:
            kind = "bl" if w & 0x01000000 else "b"
            print(f"{pc:#x}: {kind} {dst:#x}")

for s in a.word:
    off = int(s, 16) - BASE
    if 0 <= off < len(d):
        print(f"{s}: {struct.unpack_from('<I', d, off)[0]:#x}")
    else:
        print(f"{s}: beyond image end {BASE + len(d):#x} (bss)")

for s in a.str:
    off = int(s, 16) - BASE
    end = d.find(b"\0", off)
    print(f"{s}: {d[off:end].decode(errors='replace')!r}")
