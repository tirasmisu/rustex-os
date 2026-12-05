"""Follow a source-path string to the code that references it.

Chain: string -> its VA -> the words holding that VA -> the instructions that
load those words. The last link is the useful one: a function that passes a
file path to a logging or assert routine is the routine's *caller*, and the
callee is the helper that builds the exception record.

Only the code region is swept (the map showed file 0x200..~0x1400000 is code;
anything after is rodata, where decode hits are coincidental).
"""
import struct
import sys

sys.path.insert(0, 'tools')
from capstone import Cs, CS_ARCH_ARM, CS_MODE_THUMB
from capstone.arm import ARM_OP_MEM, ARM_REG_PC

from md1_disasm import BASE

CODE_END = 0x1400000
d = open('build/md1img.img', 'rb').read()
cs = Cs(CS_ARCH_ARM, CS_MODE_THUMB)
cs.detail = True
cs.skipdata = True


def ptr_sites(string):
    off = d.find(string)
    if off < 0:
        return None, []
    va = BASE + off
    pat = struct.pack('<I', va)
    out, s = [], 0
    while True:
        i = d.find(pat, s)
        if i < 0:
            break
        if i < CODE_END:      # a literal inside code
            out.append(i)
        s = i + 1
    return va, out


def refs_to(word_addrs, limit=8):
    """Find instructions whose loaded literal address is one of word_addrs."""
    want = set(BASE + o for o in word_addrs)
    hits = []
    for insn in cs.disasm(d[0x200:CODE_END], BASE + 0x200):
        if insn.id == 0 or not insn.mnemonic.startswith('ldr'):
            continue
        try:
            ops = insn.operands
        except Exception:
            continue
        if len(ops) != 2 or ops[1].type != ARM_OP_MEM or ops[1].mem.base != ARM_REG_PC:
            continue
        t = ((insn.address + 4) & ~3) + ops[1].mem.disp
        if t in want:
            hits.append((insn.address, t))
            if len(hits) >= limit:
                break
    return hits


if __name__ == '__main__':
    needle = sys.argv[1].encode()
    va, sites = ptr_sites(needle)
    print("string %r -> VA %#x, %d literal sites in code"
          % (needle.decode(), va, len(sites)))
    for o in sites[:12]:
        print("   literal at file %#x" % o)
    hits = refs_to(sites)
    print("code that loads those literals: %d" % len(hits))
    for a, t in hits:
        print("   code file %#x  loads literal file %#x" % (a - BASE, t - BASE))
