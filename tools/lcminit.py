#!/usr/bin/env python3
"""
lcminit.py -- reconstruct an MTK panel init sequence from disassembly.

The vendor LCM drivers do not store init as a table. They emit commands inline
through a util-function struct held in a register (r4 here, at 0xc1712d68):

    ldr r1, [r4, #0x1c]   ; select util function by struct offset
    mov r0, #<value>      ; argument
    blx r1                ; call it

So the sequence is recoverable by pattern-matching those triples. The slot ->
meaning mapping is inferred from the arguments actually passed, not assumed:

    +0x00  takes only 0/1 ............ reset / gpio level
    +0x14  takes 5,10,20,120(ms) ..... delay
    +0x1c  takes DCS commands ........ write command
    +0x20  takes data bytes .......... write parameter

    python tools/lcminit.py vmlinux.bin --offset 0x829720 --name st7789p3
"""

from __future__ import annotations

import argparse
import os
import sys

try:
    import capstone
    from capstone import arm as cs_arm
except ImportError:
    sys.exit("capstone required:  python -m pip install capstone")

BASE = 0xC0008000

SLOT_RESET = 0x00
SLOT_DELAY = 0x14
SLOT_CMD = 0x1C
SLOT_DATA = 0x20

SLOT_NAMES = {
    SLOT_RESET: "RESET",
    SLOT_DELAY: "DELAY",
    SLOT_CMD: "CMD",
    SLOT_DATA: "DATA",
}


def disassemble_until_return(d: bytes, off: int, max_insns: int = 800):
    md = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_ARM)
    md.detail = True
    va = BASE + off
    code = d[off:off + max_insns * 4]
    out = []
    for insn in md.disasm(code, va):
        out.append(insn)
        # a function returns by popping something containing pc
        if insn.mnemonic in ("pop", "ldm", "ldmia", "bx", "b") and "pc" in insn.op_str:
            break
        if insn.mnemonic == "bx" and "lr" in insn.op_str:
            break
    return out


def find_util_reg(insns):
    """
    Find the register holding the util-function struct.

    It is loaded as a `movw`/`movt` pair forming a kernel pointer, e.g.
        movw r4, #0x2d68 ; movt r4, #0xc171   ->  0xc1712d68

    Identifying it is necessary because the reset slot has displacement 0
    (`ldr r1, [r4]`), so filtering out zero-displacement loads would silently
    drop the reset pulses -- the most timing-critical part of the sequence.
    """
    movw = {}
    for insn in insns:
        if len(insn.operands) < 2:
            continue
        if insn.operands[0].type != cs_arm.ARM_OP_REG:
            continue
        reg = insn.operands[0].reg
        if insn.mnemonic == "movw" and insn.operands[1].type == cs_arm.ARM_OP_IMM:
            movw[reg] = insn.operands[1].imm
        elif insn.mnemonic == "movt" and insn.operands[1].type == cs_arm.ARM_OP_IMM:
            if reg in movw:
                ptr = (insn.operands[1].imm << 16) | movw[reg]
                if ptr >= 0xC0000000:
                    return reg
    return None


def util_slot(insn, util_reg) -> int | None:
    """Return the struct offset if this is a load from the util struct."""
    if util_reg is None or insn.mnemonic != "ldr":
        return None
    for op in insn.operands:
        if op.type == cs_arm.ARM_OP_MEM and op.mem.base == util_reg:
            return op.mem.disp
    return None


def parse_sequence(insns, util_reg):
    """
    Emit an op at each `blx` call site.

    Emitting at the call site (rather than assuming ldr-then-mov order) matters:
    the compiler freely reorders the argument setup. The first reset in this
    driver sets r0 *before* loading the function pointer, so an order-dependent
    parser silently loses the leading reset pulse.
    """
    seq = []
    slot = None
    arg = None
    for insn in insns:
        s = util_slot(insn, util_reg)
        if s is not None:
            slot = s
            continue
        if insn.mnemonic in ("mov", "movs") and len(insn.operands) == 2:
            o0, o1 = insn.operands
            if (o0.type == cs_arm.ARM_OP_REG and o0.reg == cs_arm.ARM_REG_R0
                    and o1.type == cs_arm.ARM_OP_IMM):
                arg = o1.imm
            continue
        if insn.mnemonic == "blx":
            if slot is not None and arg is not None and slot in SLOT_NAMES:
                seq.append((slot, arg, insn.address))
            slot, arg = None, None
            continue
        if insn.mnemonic == "bl":
            slot, arg = None, None
    return seq


def group(seq):
    """Fold DATA runs into their preceding CMD for a driver-friendly form."""
    out = []
    i = 0
    while i < len(seq):
        slot, value, addr = seq[i]
        if slot == SLOT_CMD:
            params = []
            j = i + 1
            while j < len(seq) and seq[j][0] == SLOT_DATA:
                params.append(seq[j][1])
                j += 1
            out.append(("CMD", value, params, addr))
            i = j
        elif slot in (SLOT_DELAY, SLOT_RESET):
            out.append((SLOT_NAMES[slot], value, [], addr))
            i += 1
        elif slot == SLOT_DATA:
            out.append(("DATA", value, [], addr))
            i += 1
        else:
            i += 1
    return out


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("image")
    ap.add_argument("--offset", required=True)
    ap.add_argument("--name", required=True)
    ap.add_argument("--emit", metavar="FILE")
    args = ap.parse_args(argv)

    with open(args.image, "rb") as f:
        d = f.read()
    off = int(args.offset, 0)

    insns = disassemble_until_return(d, off)
    util_reg = find_util_reg(insns)
    print(f"{args.name}: {len(insns)} instructions from {BASE + off:#x}"
          + (", util struct register located" if util_reg
             else ", WARNING util struct register NOT found"))

    seq = parse_sequence(insns, util_reg)
    ops = group(seq)
    print(f"{len(seq)} emitted op(s), {len(ops)} grouped entry(s)\n")

    for kind, value, params, addr in ops:
        if kind == "CMD":
            p = " ".join(f"{v:02X}" for v in params)
            print(f"  {addr:#010x}  cmd  {value:02X}   [{len(params)}]  {p}")
        else:
            print(f"  {addr:#010x}  {kind.lower():<5} {value}")

    if args.emit:
        os.makedirs(os.path.dirname(args.emit) or ".", exist_ok=True)
        with open(args.emit, "w", encoding="utf-8") as f:
            f.write(f"""/* {args.name} panel init sequence.
 *
 * RECOVERED, not vendor source. Reconstructed by disassembling the init
 * function at {BASE + off:#x} in the shipped kernel Image and reading the
 * util-function call pattern. Slot meanings were inferred from the arguments
 * passed:
 *     [util+0x00] reset/gpio level      [util+0x14] delay (ms)
 *     [util+0x1c] write DCS command     [util+0x20] write data byte
 *
 * Order is preserved exactly, including delays. Verify on hardware.
 */

#ifndef {args.name.upper()}_INIT_H
#define {args.name.upper()}_INIT_H

enum lcm_op {{ LCM_RESET, LCM_DELAY, LCM_CMD, LCM_DATA }};

struct lcm_op_entry {{
    unsigned char op;
    unsigned char cmd;
    unsigned char nparams;
    unsigned char params[16];
}};

static const struct lcm_op_entry {args.name}_init_seq[] = {{
""")
            for kind, value, params, addr in ops:
                if kind == "CMD":
                    plist = ", ".join(f"0x{v:02X}" for v in params)
                    f.write(f"    {{ LCM_CMD,   0x{value:02X}, {len(params)}, {{ {plist} }} }},\n")
                elif kind == "DELAY":
                    f.write(f"    {{ LCM_DELAY, {value}, 0, {{ 0 }} }},\n")
                elif kind == "RESET":
                    f.write(f"    {{ LCM_RESET, {value}, 0, {{ 0 }} }},\n")
                else:
                    f.write(f"    {{ LCM_DATA,  0x{value:02X}, 0, {{ 0 }} }},\n")
            f.write(f"}};\n\n#define {args.name.upper()}_INIT_LEN "
                    f"(sizeof({args.name}_init_seq) / sizeof({args.name}_init_seq[0]))\n\n"
                    f"#endif\n")
        print(f"\nwrote {args.emit}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
