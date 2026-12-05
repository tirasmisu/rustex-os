"""Map md1img into code and data by decoding it and scoring plausibility.

Everything so far has been guesswork about which regions are code. This decides
it with data: decode each 64 KB chunk in Thumb mode and score how many of the
instructions that reference an address reference a *plausible* one.

A correctly decoded chunk contains `bl` targets inside the image and `ldr`
literals inside the image (or in RAM). A desynchronised decode of data produces
targets scattered across the whole 32-bit space, so the ratios separate cleanly.
"""
import sys

sys.path.insert(0, 'tools')
from capstone import Cs, CS_ARCH_ARM, CS_MODE_THUMB
from capstone.arm import ARM_OP_MEM, ARM_REG_PC

from md1_disasm import BASE

IMG = 'build/md1img.img'
d = open(IMG, 'rb').read()
LO, HI = BASE, BASE + len(d)

cs = Cs(CS_ARCH_ARM, CS_MODE_THUMB)
cs.detail = True
cs.skipdata = True


def plausible(t):
    # capstone reports branch targets as signed immediates, so anything above
    # 0x7fffffff arrives negative; mask before comparing.
    t &= 0xFFFFFFFF
    return LO <= t < HI or 0x62000000 <= t < 0x64000000 or 0x40000000 <= t < 0x50000000


def score(chunk_off, size=0x10000):
    total = bl = bl_ok = ldr = ldr_ok = 0
    for insn in cs.disasm(d[chunk_off:chunk_off + size], BASE + chunk_off):
        if insn.id == 0:
            continue
        total += 1
        if insn.mnemonic in ('bl', 'blx', 'b', 'b.w'):
            try:
                ops = insn.operands
            except Exception:
                continue
            if ops and ops[0].type == 2:
                bl += 1
                if plausible(ops[0].imm):
                    bl_ok += 1
        elif insn.mnemonic.startswith('ldr') and len(insn.operands) == 2:
            try:
                op = insn.operands[1]
            except Exception:
                continue
            if op.type == ARM_OP_MEM and op.mem.base == ARM_REG_PC:
                ldr += 1
                t = ((insn.address + 4) & ~3) + op.mem.disp
                if plausible(t):
                    ldr_ok += 1
    return total, bl, bl_ok, ldr, ldr_ok


if __name__ == '__main__':
    step = int(sys.argv[1], 0) if len(sys.argv) > 1 else 0x10000
    print("chunk      insns    bl  bl_ok   ldr ldr_ok  ok%")
    for off in range(0x200, len(d) - step, step):
        total, bl, bl_ok, ldr, ldr_ok = score(off)
        refs = bl + ldr
        ok = bl_ok + ldr_ok
        pct = (100.0 * ok / refs) if refs else 0.0
        if total >= 100:
            flag = ' CODE' if pct > 80 and refs > 20 else ''
            print("%08x  %7d  %5d %6d  %5d %6d  %5.1f%s"
                  % (off, total, bl, bl_ok, ldr, ldr_ok, pct, flag))
