"""Disassemble a window of md1img and annotate pc-relative literal loads.

Motivation: the assumed "table" of source-path pointers around file 0x167198 is
really Thumb code followed by per-function literal pools (the words that look
like data are 16-bit instruction pairs). So the reference to a given path is an
`ldr Rd, [pc, #imm]` in the function that precedes its pool -- which means the
sweep has to decode this region reliably and print the literal targets it sees.
"""
import struct
import sys

from md1_disasm import BASE, VA_OF, iter_thumb

IMG = 'build/md1img.img'
d = open(IMG, 'rb').read()


def annotate(target_va):
    off = target_va - BASE
    if not (0 <= off < len(d) - 4):
        return ''
    raw = d[off:off + 96].split(b'\x00')[0]
    if raw and all(32 <= c < 127 for c in raw):
        return '  ; "%s"' % raw.decode('ascii')[:60]
    w = struct.unpack_from('<I', d, off)[0]
    if 0x62000000 <= w < 0x64000000:
        return '  ; -> RAM %#x' % w
    return '  ; = %#x' % w


def main(lo, hi):
    for addr, insn in iter_thumb(d, lo, hi):
        text = ''
        for o in insn.operands:
            if o.type == 3 and o.mem.base != 0:
                pass
        if insn.mnemonic.startswith('ldr') and len(insn.operands) == 2:
            op = insn.operands[1]
            if op.type == 3 and op.mem.base != 0:
                name = insn.reg_name(op.mem.base) if hasattr(insn, 'reg_name') else ''
                if name == 'pc':
                    t = ((addr + 4) & ~3) + op.mem.disp
                    text = annotate(t)
        ops = []
        for o in insn.operands:
            if o.type == 1:
                ops.append(_reg(o.reg))
            elif o.type == 2:
                ops.append('#%#x' % o.imm)
            elif o.type == 3:
                b = _reg(o.mem.base) or '?'
                dd = o.mem.disp
                ops.append('[%s]' % b if not dd else '[%s, #%#x]' % (b, dd & 0xffffffff))
            else:
                ops.append('?')
        print('%08x  %-20s %-8s %s%s' % (addr, insn.bytes.hex(), insn.mnemonic,
                                         ', '.join(ops), text))


from md1_disasm import _md as _c


def _reg(r):
    return _c.reg_name(r)


if __name__ == '__main__':
    lo = int(sys.argv[1], 0) if len(sys.argv) > 1 else 0x167880
    hi = int(sys.argv[2], 0) if len(sys.argv) > 2 else 0x167a00
    main(lo, hi)
