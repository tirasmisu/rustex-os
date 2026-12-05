"""Validate the Thumb disassembler on real function prologues.

All the "no reference found" results so far are only meaningful if the decoder
is actually decoding this firmware. So: find `push {..., lr}` prologues (hw1 in
0xB500..0xB5FF) and disassemble from each. Real code shows the characteristic
prologue, sane stack traffic, and string loads with printable targets; garbage
does not.
"""
import struct
import sys

sys.path.insert(0, 'tools')
from md1_disasm import BASE, iter_thumb

d = open('build/md1img.img', 'rb').read()


def prologues(lo, hi):
    out = []
    for off in range(lo, hi, 2):
        hw = struct.unpack_from('<H', d, off)[0]
        if 0xB500 <= hw <= 0xB5FF:
            out.append(off)
    return out


if __name__ == '__main__':
    lo = int(sys.argv[1], 0) if len(sys.argv) > 1 else 0x167400
    hi = int(sys.argv[2], 0) if len(sys.argv) > 2 else 0x167780
    starts = prologues(lo, hi)
    print("%d candidate prologues in %#x..%#x" % (len(starts), lo, hi))
    for s in starts[:6]:
        print("\n--- function at file %#x (VA %#x) ---" % (s, BASE + s))
        n = 0
        for addr, insn in iter_thumb(d, s, min(s + 0x80, len(d))):
            ops = []
            for o in insn.operands:
                if o.type == 1:
                    ops.append(insn.reg_name(o.reg))
                elif o.type == 2:
                    ops.append('#%#x' % o.imm)
                elif o.type == 3:
                    b = insn.reg_name(o.mem.base) or '?'
                    ops.append('[%s]' % b if not o.mem.disp else
                               '[%s, #%#x]' % (b, o.mem.disp & 0xffffffff))
                else:
                    ops.append('?')
            print("  %08x  %-18s %-8s %s" % (addr, insn.bytes.hex(),
                                             insn.mnemonic, ', '.join(ops)))
            n += 1
            if n > 26:
                break
