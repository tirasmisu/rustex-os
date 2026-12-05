"""Print a window of md1img as Thumb, with string/RAM annotations.

Uses capstone's skipdata mode so a data island inside a function does not
desynchronise the rest of the window (a 2-byte resync loop walks garbage).
"""
import struct
import sys

sys.path.insert(0, 'tools')
from capstone import Cs, CS_ARCH_ARM, CS_MODE_THUMB
from capstone.arm import ARM_OP_MEM, ARM_OP_IMM, ARM_REG_PC

from md1_disasm import BASE

d = open('build/md1img.img', 'rb').read()
cs = Cs(CS_ARCH_ARM, CS_MODE_THUMB)
cs.detail = True
cs.skipdata = True


def annotate(va):
    off = va - BASE
    if not (0 <= off < len(d) - 4):
        return ''
    raw = d[off:off + 80].split(b'\x00')[0]
    if raw and all(32 <= c < 127 for c in raw):
        return '   ; "%s"' % raw.decode('ascii')[:58]
    w = struct.unpack_from('<I', d, off)[0]
    if 0x62000000 <= w < 0x64000000:
        return '   ; RAM %#x' % w
    if 0x90000000 <= w < 0x92000000:
        return '   ; ptr %#x' % w
    return '   ; = %#x' % w


def show(lo, hi):
    for insn in cs.disasm(d[lo:hi], BASE + lo):
        ops = []
        note = ''
        for o in insn.operands:
            if o.type == 1:
                ops.append(insn.reg_name(o.reg))
            elif o.type == 2:
                ops.append('#%#x' % o.imm)
            elif o.type == 3:
                b = insn.reg_name(o.mem.base) or '?'
                ops.append('[%s]' % b if not o.mem.disp else
                           '[%s, #%#x]' % (b, o.mem.disp & 0xffffffff))
                if o.mem.base == ARM_REG_PC:
                    note = annotate(((insn.address + 4) & ~3) + o.mem.disp)
            else:
                ops.append('?')
        print('%08x  %-18s %-9s %-34s%s' % (insn.address, insn.bytes.hex(),
                                            insn.mnemonic, ', '.join(ops), note))


if __name__ == '__main__':
    lo = int(sys.argv[1], 0)
    hi = int(sys.argv[2], 0)
    show(lo, hi)
