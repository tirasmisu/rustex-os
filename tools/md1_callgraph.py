"""Rank functions in md1img by how many call sites target them.

Motivation: every attempt to reach the assert machinery by following a source
path string has failed because the pointers live in .data/rodata structures that
code reaches indirectly, via a base register plus offset. A call graph does not
care about that.

An assert helper is one of the most-called functions in a firmware: every
ASSERT() in every module branches to it. So rank branch targets by in-degree and
inspect the top entries -- the record writer should be among them.

Branch targets must be masked to 32 bits: capstone returns them as signed
immediates, so anything above 0x7fffffff arrives negative.
"""
import sys
from collections import Counter

sys.path.insert(0, 'tools')
from capstone import Cs, CS_ARCH_ARM, CS_MODE_THUMB
from capstone.arm import ARM_OP_IMM, ARM_OP_MEM, ARM_REG_PC

from md1_disasm import BASE

CODE_LO, CODE_HI = 0x200, 0x1400000
d = open('build/md1img.img', 'rb').read()
cs = Cs(CS_ARCH_ARM, CS_MODE_THUMB)
cs.detail = True
cs.skipdata = True

if __name__ == '__main__':
    calls = Counter()
    literals = {}
    for insn in cs.disasm(d[CODE_LO:CODE_HI], BASE + CODE_LO):
        if insn.id == 0:
            continue
        try:
            ops = insn.operands
        except Exception:
            continue
        if insn.mnemonic in ('bl', 'blx') and ops and ops[0].type == ARM_OP_IMM:
            t = ops[0].imm & 0xFFFFFFFF
            # only calls that land inside the code region; anything else is a
            # desynchronised decode of data rather than a real call
            if BASE + CODE_LO <= t < BASE + CODE_HI:
                calls[t] += 1
        elif insn.mnemonic.startswith('ldr') and len(ops) == 2:
            o = ops[1]
            if o.type == ARM_OP_MEM and o.mem.base == ARM_REG_PC:
                literals[insn.address] = ((insn.address + 4) & ~3) + o.mem.disp

    print("distinct branch targets: %d" % len(calls))
    for target, n in calls.most_common(30):
        refs = [a for a, t in literals.items() if t == target]
        print("  %#010x (file %#x)  called %d times" % (target, target - BASE, n))
