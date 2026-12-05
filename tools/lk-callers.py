"""Find call sites (BL) that target a given Thumb address in an LK image.

Knowing who calls a patched function is the difference between "the function is
display-only" (a guess) and "the caller does X then falls through to Y" (a fact).
Both BL and BLX are handled, plus the T2 encoding's sign-extended offsets.
"""

from __future__ import annotations

import argparse
import struct
import sys

try:
    import capstone
except ImportError:
    sys.exit("capstone missing")


def find_calls(data: bytes, target: int) -> list[tuple[int, str]]:
    md = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_THUMB | capstone.CS_MODE_MCLASS)
    md.detail = False
    md.skipdata = True
    hits = []
    for insn in md.disasm(data, 0):
        if insn.mnemonic not in ("bl", "blx", "b.w", "b"):
            continue
        op = insn.op_str.lstrip("#")
        try:
            dest = int(op, 0)
        except ValueError:
            continue
        if dest == target:
            hits.append((insn.address, f"{insn.mnemonic} 0x{dest:x}"))
    return hits


def disasm_range(data: bytes, start: int, end: int, marks=()) -> None:
    md = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_THUMB | capstone.CS_MODE_MCLASS)
    md.detail = False
    md.skipdata = True
    for insn in md.disasm(data[start:end], start):
        note = ""
        if insn.address in marks:
            note = "   <== here"
        elif insn.mnemonic in ("ldr", "ldr.w") and "[pc, #" in insn.op_str:
            try:
                imm = int(insn.op_str.split("[pc, #")[1].rstrip("]"), 0)
                lit = ((insn.address + 4) & ~3) + imm
                if 0 <= lit <= len(data) - 4:
                    delta = struct.unpack_from("<i", data, lit)[0]
                    s = ((insn.address + 4) & ~3) + delta
                    if 0 <= s < len(data):
                        chunk = data[s:s + 48].split(b"\0")[0]
                        if chunk and all(32 <= c < 127 or c in (9, 10, 13) for c in chunk):
                            note = "   ; " + repr(chunk.decode("ascii", "replace"))
                        else:
                            note = f"   ; lit 0x{struct.unpack_from('<I', data, lit)[0]:08x}"
            except (ValueError, IndexError):
                pass
        print(f"  {insn.address:06x}  {insn.mnemonic:<8} {insn.op_str}{note}")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("target", type=lambda s: int(s, 0))
    ap.add_argument("--image", default="device-dump/lk_a.stock.bin")
    ap.add_argument("--context", type=int, default=0,
                    help="disassemble N bytes around each call site")
    args = ap.parse_args()

    data = open(args.image, "rb").read()
    hits = find_calls(data, args.target)
    print(f"call sites targeting 0x{args.target:x}: {len(hits)}")
    for addr, how in hits:
        print(f"  0x{addr:06x}  {how}")
        if args.context:
            lo = max(0, addr - args.context)
            hi = min(len(data), addr + args.context)
            disasm_range(data, lo, hi, marks={addr})
            print()
    return 0


if __name__ == "__main__":
    sys.exit(main())
