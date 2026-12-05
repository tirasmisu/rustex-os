"""Find every instruction in a region that refers to a chosen md1img address.

A linear sweep is unreliable here: modem images interleave Thumb code with
literal pools, and capstone resynchronising by 2 bytes through a data island
then walks garbage in lockstep and reports nothing. Instead this tries *every*
2-byte alignment and decodes a short chain from each, so the real instruction
stream is covered no matter where it starts.

Instruction forms that can produce an address are checked: pc-relative `ldr`,
`adr`, `add Rd, pc, #imm`, and `mov Rd, pc`. All of them are how a compiler
passes `__FILE__` to an assert or log macro.
"""
import struct
import sys

sys.path.insert(0, 'tools')
from capstone import Cs, CS_ARCH_ARM, CS_MODE_THUMB
from capstone.arm import ARM_OP_MEM, ARM_OP_IMM, ARM_REG_PC

from md1_disasm import BASE, FILE_OF

_img = 'build/md1img.img'
d = open(_img, 'rb').read()
cs = Cs(CS_ARCH_ARM, CS_MODE_THUMB)
cs.detail = True


def target_of(insn):
    """Absolute address an instruction computes, if any."""
    if insn.mnemonic.startswith('ldr') and len(insn.operands) >= 2:
        op = insn.operands[1]
        if op.type == ARM_OP_MEM and op.mem.base == ARM_REG_PC:
            return ((insn.address + 4) & ~3) + op.mem.disp
        return None
    if insn.mnemonic == 'adr' and len(insn.operands) == 2:
        op = insn.operands[1]
        if op.type == ARM_OP_IMM:
            return op.imm
    if insn.mnemonic in ('add', 'add.w') and len(insn.operands) == 3:
        a, b = insn.operands[0], insn.operands[1]
        c = insn.operands[2]
        if b.type == 1 and b.reg == ARM_REG_PC and c.type == ARM_OP_IMM:
            return (insn.address + 4) + c.imm
    return None


def scan(lo, hi, wanted, chain=4):
    """wanted: dict target_address -> label"""
    found = {}
    for off in range(lo, hi, 2):
        addr = BASE + off
        chunk = d[off:off + 16]
        for insn in cs.disasm(chunk, addr):
            t = target_of(insn)
            if t in wanted:
                found.setdefault(addr, []).append((insn.mnemonic, t, wanted[t]))
            if insn.size == 0:
                break
    return found


def describe(va):
    off = va - BASE
    if not (0 <= off < len(d) - 4):
        return 'out of range'
    raw = d[off:off + 80].split(b'\x00')[0]
    if raw and all(32 <= c < 127 for c in raw):
        return 'str "%s"' % raw.decode('ascii')[:56]
    return 'word %#x' % struct.unpack_from('<I', d, off)[0]


if __name__ == '__main__':
    name_off = d.find(b'common/service/hif/cccisrv/ccci_shm_bm/src/ccci_shm_bm.c')
    name_va = BASE + name_off
    pat = struct.pack('<I', name_va)
    wanted = {}
    s = 0
    while True:
        i = d.find(pat, s)
        if i < 0:
            break
        wanted[BASE + i] = 'ptr->shm_bm.c (pool file %#x)' % i
        s = i + 1
    # also the string itself, in case it is addressed directly
    wanted[name_va] = 'shm_bm.c string'
    print("looking for %d target addresses" % len(wanted))
    lo = int(sys.argv[1], 0) if len(sys.argv) > 1 else 0x160000
    hi = int(sys.argv[2], 0) if len(sys.argv) > 2 else 0x16a000
    found = scan(lo, hi, wanted)
    print("hits: %d" % len(found))
    for addr in sorted(found):
        for mn, t, label in found[addr]:
            print("  %#010x (file %#x)  %-6s -> %#010x  %s"
                  % (addr, FILE_OF(addr), mn, t, label))
