#!/usr/bin/env python3
"""Find the real code that references a string in a position-independent LK image.

lkrefs.py scans every 4-byte word as a possible PC-relative delta, which is why it
reports hits inside font/data blobs that only look like deltas. This tool is
stricter: a candidate is only accepted when

  1. an actual `ldr rX, [pc, #imm]` instruction resolves to that literal word,
  2. the word, read as a signed displacement from the loading instruction's PC,
     lands exactly on the target, and
  3. the surrounding bytes form a run of valid Thumb instructions, so we are
     looking at code and not at a coincidence in data.

That last check is the one that matters: it is what separates a real call site
from a font bitmap.

    python tools/lk-xref.py "Orange State"
    python tools/lk-xref.py --all --image device-dump/lk_a.stock.bin
"""

from __future__ import annotations

import argparse
import os
import sys

try:
    import capstone
except ImportError:
    sys.exit("capstone missing:  python -m pip install capstone")

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DEFAULT_IMAGE = os.path.join(ROOT, "device-dump", "lk_a.stock.bin")
PAYLOAD_OFFSET = 512  # MTK image header precedes the actual lk payload


def load(path):
    with open(path, "rb") as f:
        return f.read()


def find_strings(data, needles):
    out = []
    for needle in needles:
        start = 0
        while True:
            i = data.find(needle, start)
            if i < 0:
                break
            out.append((i, needle))
            start = i + 1
    return sorted(out)


def code_runs(data, min_insns=6):
    """
    Map which address ranges decode as plausible Thumb code.

    A linear sweep alone is not enough (data decodes as garbage instructions), so
    a byte is only "code" if it falls inside a run of at least `min_insns`
    consecutive instructions with no skipdata gap.
    """
    md = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_THUMB | capstone.CS_MODE_MCLASS)
    md.skipdata = True
    good = bytearray(len(data))
    run_start = None
    run_len = 0
    last_addr = -1

    def flush():
        if run_start is not None and run_len >= min_insns and not any(
                data[run_start:run_start + run_len]):
            pass

    for insn in md.disasm(data, 0):
        # A gap means the previous run ended.
        if last_addr >= 0 and insn.address != last_addr:
            if run_start is not None and run_len >= min_insns:
                good[run_start:last_addr] = b"\x01" * (last_addr - run_start)
            run_start = None
            run_len = 0
        if run_start is None:
            run_start = insn.address
            run_len = 0
        run_len += 1
        last_addr = insn.address + insn.size

    if run_start is not None and run_len >= min_insns:
        good[run_start:last_addr] = b"\x01" * (last_addr - run_start)
    return good


def is_code(good, addr, span=16):
    if addr < 0 or addr + span > len(good):
        return False
    return sum(good[addr:addr + span]) >= span * 0.75


def literal_loads(data, good):
    """
    Yield (insn_addr, literal_addr, base_reg_or_None) for every PC-relative load
    of a literal word. Only instruction addresses inside code runs are kept.
    """
    md = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_THUMB | capstone.CS_MODE_MCLASS)
    md.skipdata = True
    out = []
    for insn in md.disasm(data, 0):
        if not good[insn.address]:
            continue
        if insn.mnemonic in ("ldr", "ldr.w") and insn.op_str.startswith("r") and "[pc, #" in insn.op_str:
            try:
                imm = int(insn.op_str.split("[pc, #")[1].rstrip("]"), 0)
            except ValueError:
                continue
            # Thumb reads the literal at align(pc,4) where pc = insn + 4.
            lit = ((insn.address + 4) & ~0x3) + imm
            if 0 <= lit <= len(data) - 4:
                out.append((insn.address, lit))
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("needle", nargs="?", default=None)
    ap.add_argument("--image", default=DEFAULT_IMAGE)
    ap.add_argument("--all", action="store_true", help="report all boot-state strings")
    ap.add_argument("--context", type=int, default=0, metavar="N",
                    help="disassemble N bytes after each hit")
    args = ap.parse_args()

    needles = [b"Orange State"] if not args.all else [
        b"Orange State",
        b"unlocked and can't be trusted",
        b"will boot in 5 seconds",
        b"boot state: orange",
        b"verifiedbootstate",
    ]
    if args.needle:
        needles = [args.needle.encode()]

    data = load(args.image)
    print(f"image {args.image}  ({len(data)} bytes)")

    hits = find_strings(data, needles)
    if not hits:
        print("no matching strings")
        return 1
    for off, needle in hits:
        print(f"\nstring @{off:06x}  {needle.decode(errors='replace')!r}")

    print("\nbuilding code map (this takes a few seconds)...")
    good = code_runs(data)
    loads = literal_loads(data, good)
    print(f"  {sum(1 for i in loads if i[1] < len(data))} PC-relative literal loads in code")

    any_found = False
    for off, needle in hits:
        found = []
        for insn_addr, lit in loads:
            delta = int.from_bytes(data[lit:lit + 4], "little", signed=True)
            # pc for the add is the address of the loading instruction + 4
            for pc in (insn_addr + 4, (insn_addr + 4) & ~0x3):
                if pc + delta == off:
                    found.append((insn_addr, lit, delta, "ldr+add"))
                    break
            else:
                # some code loads an absolute address into the literal
                absv = int.from_bytes(data[lit:lit + 4], "little")
                if absv == off:
                    found.append((insn_addr, lit, absv, "absolute"))
        if not found:
            print(f"  @{off:06x}: no code-level reference found")
            continue
        any_found = True
        for insn_addr, lit, delta, how in found:
            print(f"  @{off:06x} <- insn {insn_addr:06x} via literal {lit:06x} "
                  f"({how}, delta {delta:+d})")
            if args.context:
                md = capstone.Cs(capstone.CS_ARCH_ARM,
                                 capstone.CS_MODE_THUMB | capstone.CS_MODE_MCLASS)
                md.skipdata = True
                start = max(0, insn_addr - args.context)
                for insn in md.disasm(data[start:insn_addr + args.context], start):
                    mark = " <== ref" if insn.address == insn_addr else ""
                    print(f"      {insn.address:06x}  {insn.mnemonic:<8} {insn.op_str}{mark}")

    return 0 if any_found else 1


if __name__ == "__main__":
    sys.exit(main())
