#!/usr/bin/env python3
"""
lkrefs.py -- locate code in a MediaTek LK image that references given strings.

The LK is stripped and position-independent, so there are no absolute string
pointers. Code reaches a string with either

    add rX, pc, #imm          (PC-relative, T2 encoding)
    ldr rX, [pc, #imm]        (literal pool holding a delta, then add rX, pc)

This finds both. Because the image is position-independent, distances between
code and string are identical in file-offset space and in RAM, so no load
address is needed.

    python tools/lkrefs.py "Orange State"
    python tools/lkrefs.py --list            # every printable string
    python tools/lkrefs.py "Orange State" --around 0x120
"""

from __future__ import annotations

import argparse
import os
import re
import sys

try:
    import capstone
except ImportError:
    sys.exit("capstone missing:  python -m pip install capstone")

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FALLBACK = os.path.expanduser(r"~\Downloads\vortexv3dump\lk_a.bin")


def find_image() -> str:
    local = os.path.join(ROOT, "firmware", "lk_a.bin")
    if os.path.exists(local):
        return local
    if os.path.exists(FALLBACK):
        return FALLBACK
    sys.exit("no lk_a.bin found (looked in firmware/ and the dump folder)")


def strings_in(data: bytes, min_len: int = 4) -> list[tuple[int, str]]:
    out = []
    cur = bytearray()
    start = 0
    for i, b in enumerate(data):
        if 32 <= b < 127:
            if not cur:
                start = i
            cur.append(b)
        else:
            if len(cur) >= min_len:
                out.append((start, cur.decode("ascii")))
            cur = bytearray()
    if len(cur) >= min_len:
        out.append((start, cur.decode("ascii")))
    return out


def decode_aligned(addr: int) -> int:
    """Thumb PC for a PC-relative operand is (instr + 4) with bits[1:0] clear."""
    return (addr + 4) & ~0x3


def refs_to(data: bytes, target: int) -> list[tuple[int, str]]:
    md = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_THUMB | capstone.CS_MODE_MCLASS)
    md.detail = False
    md.skipdata = True
    hits: list[tuple[int, str]] = []

    for insn in md.disasm(data, 0):
        # direct PC-relative immediate: add/adr rX, pc, #imm
        if insn.mnemonic in ("add", "add.w", "adr", "adr.w") and "pc" in insn.op_str:
            m = re.search(r"#(0x[0-9a-fA-F]+|\d+)", insn.op_str)
            if m:
                imm = int(m.group(1), 0)
                for base in (decode_aligned(insn.address), (insn.address + 4) & ~0x1):
                    if base + imm == target:
                        hits.append((insn.address, f"{insn.mnemonic} {insn.op_str}"))
                        break

    # literal pool: scan every 4-byte word as a signed delta
    for a in range(0, len(data) - 4, 4):
        delta = int.from_bytes(data[a:a + 4], "little", signed=True)
        if delta == 0:
            continue
        for adj in (0, 4, -4, 8, -8, 2, 6):
            if (a + adj) + delta == target:
                hits.append((a, f"pool delta {delta:+d}"))
                break

    return hits


def disasm(data: bytes, start: int, length: int) -> None:
    md = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_THUMB | capstone.CS_MODE_MCLASS)
    md.skipdata = True
    for insn in md.disasm(data[start:start + length], start):
        print(f"{insn.address:06x}  {insn.mnemonic:<8} {insn.op_str}")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("needle", nargs="?")
    ap.add_argument("--image", default=None)
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--around", type=lambda s: int(s, 0), default=None,
                    help="disassemble N bytes around each hit")
    args = ap.parse_args()

    path = args.image or find_image()
    with open(path, "rb") as f:
        data = f.read()
    print(f"image: {path}  ({len(data)} bytes)\n")

    pool = strings_in(data)

    if args.list:
        for off, s in pool:
            print(f"{off:06x}  {s!r}")
        return 0

    if not args.needle:
        return print("give a string to search for, or --list") or 1

    matches = [(off, s) for off, s in pool if args.needle.lower() in s.lower()]
    if not matches:
        return print(f"no string containing {args.needle!r}") or 1

    for off, s in matches:
        print(f"string @{off:06x}: {s!r}")
        hits = refs_to(data, off)
        if not hits:
            print("  no references found")
        for addr, how in hits:
            print(f"  ref @{addr:06x}  ({how})")
        if args.around:
            for addr, _ in hits:
                start = max(0, addr - args.around)
                print(f"\n  --- disassembly around {addr:06x} ---")
                disasm(data, start, args.around * 2)
        print()
    return 0


if __name__ == "__main__":
    sys.exit(main())
