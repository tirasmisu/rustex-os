"""Disassembly helpers for the md1img modem firmware.

Two facts make this workable:

  * the image maps at file offset 0x200 -> 0x90000000, so VA = file + 0x8ffffe00.
    Verified independently: 2534 of 2601 source-path strings in the image have
    exact 32-bit pointers at that base.
  * 0x62xxxxxx in the image are RAM addresses, 0x90xxxxxx are the XIP image.

capstone's `disasm()` stops at the first byte it cannot decode, and modem images
interleave code with literal pools, so a linear sweep that does not advance past
bad bytes silently reports nothing. `iter_thumb` advances and resynchronises
instead.
"""
from capstone import Cs, CS_ARCH_ARM, CS_MODE_THUMB
from capstone.arm import ARM_OP_MEM, ARM_OP_IMM, ARM_REG_PC

BASE = 0x8FFFFE00
FILE_OF = lambda a: a - BASE
VA_OF = lambda o: o + BASE

_md = Cs(CS_ARCH_ARM, CS_MODE_THUMB)
_md.detail = True


def iter_thumb(data, start=0, end=None, base=BASE):
    """Yield (address, insn) over data[start:end], resyncing after bad bytes."""
    end = len(data) if end is None else end
    off = start
    while off < end:
        chunk = data[off:off + 4]
        got = list(_md.disasm(chunk, base + off))
        if not got:
            off += 2
            continue
        insn = got[0]
        yield base + off, insn
        off += insn.size


def fmt(insn):
    parts = []
    for o in insn.operands:
        if o.type == 1:
            parts.append(_md.reg_name(o.reg))
        elif o.type == ARM_OP_IMM:
            parts.append('#%#x' % o.imm)
        elif o.type == ARM_OP_MEM:
            base = _md.reg_name(o.mem.base) or '?'
            d = o.mem.disp
            parts.append('[%s]' % base if not d else '[%s, #%#x]' % (base, d & 0xffffffff))
        else:
            parts.append('?')
    return '%-28s %s %s' % (insn.bytes.hex(), insn.mnemonic, ', '.join(parts))


def literal_target(insn):
    """Address of the word an `ldr Rd, [pc, #imm]` reads, or None."""
    if insn.mnemonic not in ('ldr', 'ldr.w') or len(insn.operands) < 2:
        return None
    op = insn.operands[1]
    if op.type != ARM_OP_MEM or op.mem.base != ARM_REG_PC:
        return None
    return ((insn.address + 4) & ~3) + op.mem.disp
