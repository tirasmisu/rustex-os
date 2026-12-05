"""Locate code that references a given md1img address, using bulk decoding.

Earlier attempts failed for two reasons and both are fixed here:

  1. `cs.disasm()` stops at the first undecodable byte, and modem images pack
     code, literal pools and rodata together. `skipdata=True` keeps going.
  2. A per-2-byte Python loop is far too slow for a 23 MB image; bulk decoding
     inside capstone is orders of magnitude faster.

Referenced forms: pc-relative `ldr`, `adr`, and `add Rd, pc, #imm` -- the three
ways ARM code can materialise an absolute address without a literal pool.
"""
import sys
import time

sys.path.insert(0, 'tools')
from capstone import Cs, CS_ARCH_ARM, CS_MODE_THUMB
from capstone.arm import ARM_OP_MEM, ARM_OP_IMM, ARM_REG_PC

from md1_disasm import BASE, FILE_OF

d = open('build/md1img.img', 'rb').read()
cs = Cs(CS_ARCH_ARM, CS_MODE_THUMB)
cs.detail = True
cs.skipdata = True


def ref_of(insn):
    if insn.mnemonic.startswith('ldr') and len(insn.operands) >= 2:
        op = insn.operands[1]
        if op.type == ARM_OP_MEM and op.mem.base == ARM_REG_PC:
            return ((insn.address + 4) & ~3) + op.mem.disp
        return None
    if insn.mnemonic == 'adr' and len(insn.operands) == 2:
        op = insn.operands[1]
        return op.imm if op.type == ARM_OP_IMM else None
    if insn.mnemonic in ('add', 'add.w') and len(insn.operands) == 3:
        b, c = insn.operands[1], insn.operands[2]
        if b.type == 1 and b.reg == ARM_REG_PC and c.type == ARM_OP_IMM:
            return (insn.address + 4) + c.imm
    return None


def main(lo, hi, want_lo, want_hi, chunk=0x40000, limit=40):
    t0 = time.time()
    hits = []
    off = lo
    while off < hi:
        end = min(off + chunk, hi)
        for insn in cs.disasm(d[off:end], BASE + off):
            r = ref_of(insn)
            if r is not None and want_lo <= r <= want_hi:
                hits.append((insn.address, insn.mnemonic, r))
                if len(hits) >= limit:
                    break
        if len(hits) >= limit:
            break
        off = end
    print("swept %#x..%#x in %.1fs, %d refs into %#x..%#x"
          % (lo, hi, time.time() - t0, len(hits), want_lo, want_hi))
    for a, mn, r in hits:
        print("  code file %#x (VA %#x)  %-6s -> %#x (file %#x)"
              % (FILE_OF(a), a, mn, r, FILE_OF(r)))
    return hits


if __name__ == '__main__':
    lo = int(sys.argv[1], 0)
    hi = int(sys.argv[2], 0)
    wlo = int(sys.argv[3], 0)
    whi = int(sys.argv[4], 0)
    main(lo, hi, wlo, whi)
