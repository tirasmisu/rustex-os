"""Resolve string references in a position-independent LK image, correctly.

LK is PIC: code builds a string address with

    ldr rX, [pc, #imm]      ; rX = signed displacement, stored in a literal pool
    add rX, pc              ; rX = base + displacement

The base used by `add rX, pc` is the address of the `add` instruction plus 4,
rounded down to a multiple of 4 -- NOT the address of the `ldr`. Using the ldr
as the base silently misses every real reference while still "finding" hits by
coincidence inside fonts and other data, which is how you end up patching a
bitmap.

    python tools/lk-find-str.py "Your device is corrupt"
    python tools/lk-find-str.py 0x8667c
"""

from __future__ import annotations

import argparse
import struct
import sys

try:
    import capstone
except ImportError:
    sys.exit("capstone missing")


def load(path):
    return open(path, "rb").read()


def add_base(addr: int) -> int:
    """PC value used by a Thumb PC-relative ADD at `addr`."""
    return (addr + 4) & ~0x3


def find_refs(data: bytes, target: int) -> list[tuple[int, int, int]]:
    """
    Return (ldr_addr, add_addr, literal_addr) for every `ldr` + `add pc` pair whose
    computed address equals `target`.
    """
    md = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_THUMB | capstone.CS_MODE_MCLASS)
    md.detail = False
    md.skipdata = True

    insns = list(md.disasm(data, 0))
    out = []
    for i, insn in enumerate(insns):
        if insn.mnemonic not in ("ldr", "ldr.w") or "[pc, #" not in insn.op_str:
            continue
        try:
            imm = int(insn.op_str.split("[pc, #")[1].rstrip("]"), 0)
        except ValueError:
            continue
        lit = ((insn.address + 4) & ~0x3) + imm
        if not (0 <= lit <= len(data) - 4):
            continue
        delta = struct.unpack_from("<i", data, lit)[0]
        # Look at the next several instructions for the matching add. The pair is
        # not always adjacent: the compiler sometimes interleaves other work, so
        # a narrow window silently reports "no reference" for real call sites.
        for nxt in insns[i + 1:i + 10]:
            if nxt.mnemonic in ("add", "add.w") and "pc" in nxt.op_str:
                if add_base(nxt.address) + delta == target:
                    out.append((insn.address, nxt.address, lit))
                    break
        else:
            # Absolute literal (rare in PIC, but cheap to check).
            if struct.unpack_from("<I", data, lit)[0] == target:
                out.append((insn.address, -1, lit))
    return out


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("needle", help="substring to search for, or a 0x-prefixed offset")
    ap.add_argument("--image", default="device-dump/lk_a.stock.bin")
    ap.add_argument("--context", type=int, default=0)
    args = ap.parse_args()

    data = load(args.image)
    print(f"image {args.image} ({len(data)} bytes)")

    if args.needle.startswith("0x"):
        targets = [(int(args.needle, 16), "")]
    else:
        needle = args.needle.encode()
        targets = []
        start = 0
        while True:
            i = data.find(needle, start)
            if i < 0:
                break
            end = data.find(b"\0", i)
            targets.append((i, data[i:end].decode("ascii", "replace")))
            start = i + 1
        if not targets:
            print("no such string")
            return 1

    md = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_THUMB | capstone.CS_MODE_MCLASS)
    md.detail = False
    md.skipdata = True

    for off, text in targets:
        print(f"\nstring @0x{off:06x} {text!r}")
        refs = find_refs(data, off)
        if not refs:
            print("  no code reference")
            continue
        for ldr_addr, add_addr, lit in refs:
            print(f"  ldr @0x{ldr_addr:06x}  add @0x{add_addr:06x}  literal @0x{lit:06x}")
            if args.context:
                lo = max(0, ldr_addr - args.context)
                hi = min(len(data), add_addr + args.context)
                for insn in md.disasm(data[lo:hi], lo):
                    mark = "  <== ref" if insn.address == ldr_addr else ""
                    print(f"      {insn.address:06x}  {insn.mnemonic:<8} {insn.op_str}{mark}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
