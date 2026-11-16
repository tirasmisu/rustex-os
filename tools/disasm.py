#!/usr/bin/env python3
"""
disasm.py -- disassemble a region of a raw ARM kernel Image and resolve data.

Symbol-less ARM code reaches static data without absolute pointers, usually via
`add rX, pc, #imm` or `ldr rX, [pc, #imm]`. To find an init table we have to
decode those and compute the real address. This does that and peeks at whatever
each computed address points to, which is how a table becomes identifiable.

    python tools/disasm.py vmlinux.bin --offset 0x829720 --count 120
"""

from __future__ import annotations

import argparse
import sys

try:
    import capstone
    from capstone import arm as cs_arm
except ImportError:
    sys.exit("capstone required:  python -m pip install capstone")

BASE = 0xC0008000


def peek(d: bytes, va: int, n: int = 24) -> str:
    off = va - BASE
    if off < 0 or off >= len(d):
        return "<out of image>"
    chunk = d[off:off + n]
    hexpart = " ".join(f"{b:02x}" for b in chunk)
    return hexpart


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("image")
    ap.add_argument("--offset", required=True, help="file offset (0x..)")
    ap.add_argument("--count", type=int, default=100)
    ap.add_argument("--base", default=hex(BASE))
    args = ap.parse_args(argv)

    base = int(args.base, 0)
    off = int(args.offset, 0)

    with open(args.image, "rb") as f:
        d = f.read()

    md = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_ARM)
    md.detail = True

    va = base + off
    code = d[off:off + args.count * 4]

    for insn in md.disasm(code, va):
        line = f"  {insn.address:#010x}  {insn.mnemonic:<8} {insn.op_str}"

        target = None
        for op in insn.operands:
            if op.type == cs_arm.ARM_OP_MEM and op.mem.base == cs_arm.ARM_REG_PC:
                # ARM mode: PC reads as instruction address + 8
                target = insn.address + 8 + op.mem.disp
            elif op.type == cs_arm.ARM_OP_IMM and insn.mnemonic in ("add", "sub"):
                # add rX, pc, #imm  ->  data address
                regs = [o.reg for o in insn.operands if o.type == cs_arm.ARM_OP_REG]
                if cs_arm.ARM_REG_PC in regs:
                    delta = op.imm if insn.mnemonic == "add" else -op.imm
                    target = insn.address + 8 + delta

        if target is not None:
            line += f"      ; -> {target:#010x}  [{peek(d, target)}]"

        print(line)

    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
