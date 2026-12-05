"""Build a real xref map for the pulled ARM ELF.

The code does not store absolute string pointers. It stores a *PC-relative
addend* in a literal pool and then adds PC to it:

    ldr r0, [pc, #imm]      ; literal pool word = addend
    add r3, pc, r0          ; r3 = (addr_of_add + 8) + addend  == &string

So a plain "read the literal as a VA" scan finds almost nothing. This walks
ldr/add pairs, computes the effective address the ARM way, and keeps the ones
that land on a string in .rodata.
"""
import struct
import sys

import capstone

PATH = "device-dump/volte_imsm_93.bin"
data = open(PATH, "rb").read()

e_shoff = struct.unpack_from("<I", data, 0x20)[0]
e_shentsize = struct.unpack_from("<H", data, 0x2E)[0]
e_shnum = struct.unpack_from("<H", data, 0x30)[0]
e_shstrndx = struct.unpack_from("<H", data, 0x32)[0]
secs = []
for i in range(e_shnum):
    off = e_shoff + i * e_shentsize
    name, stype, flags, addr, offset, size = struct.unpack_from("<IIIIII", data, off)
    secs.append(dict(name_off=name, addr=addr, off=offset, size=size))
shstr = secs[e_shstrndx]
for s in secs:
    o = shstr["off"] + s["name_off"]
    s["name"] = data[o:data.index(b"\0", o)].decode()
sec = {s["name"]: s for s in secs}
TEXT, RODATA = sec[".text"], sec[".rodata"]
code = data[TEXT["off"]:TEXT["off"] + TEXT["size"]]
base = TEXT["addr"]
ro_lo, ro_hi = RODATA["addr"], RODATA["addr"] + RODATA["size"]


def str_at(va):
    if not (ro_lo <= va < ro_hi):
        return None
    fo = RODATA["off"] + (va - ro_lo)
    e = data.find(b"\0", fo)
    if e < 0 or e - fo > 200:
        return None
    b = data[fo:e]
    if any(c < 0x20 or c > 0x7E for c in b):
        return None
    return b.decode()


def word_at(va):
    if not (base <= va < base + len(code)):
        return None
    return struct.unpack_from("<I", data, TEXT["off"] + (va - base))[0]


md = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_ARM)
md.detail = True
md.skipdata = True

insns = list(md.disasm(code, base))
print("decoded %d instructions" % len(insns))

# Remember the addend each register was last loaded with, per basic block.
pending = {}    # reg -> (addend_value, ldr_addr)
xrefs = []      # (add_addr, target_va, string)
for insn in insns:
    if insn.mnemonic == "ldr":
        ops = insn.operands
        if (len(ops) >= 2 and ops[1].type == capstone.arm.ARM_OP_MEM
                and ops[1].mem.base == capstone.arm.ARM_REG_PC and ops[1].mem.index == 0):
            lit = ((insn.address + 8) & ~3) + ops[1].mem.disp
            v = word_at(lit)
            if v is not None:
                pending[ops[0].reg] = (v, insn.address)
        continue
    if insn.mnemonic == "add" and "pc" in insn.op_str:
        ops = insn.operands
        if (len(ops) >= 3 and ops[1].type == capstone.arm.ARM_OP_REG
                and ops[1].reg == capstone.arm.ARM_REG_PC
                and ops[2].type == capstone.arm.ARM_OP_REG):
            ent = pending.get(ops[2].reg)
            if ent:
                target = (insn.address + 8) + ent[0]
                s = str_at(target)
                if s:
                    xrefs.append((insn.address, target, s))
        continue
    # Any other write to a register invalidates its pending addend.
    try:
        for op in insn.operands:
            if op.type == capstone.arm.ARM_OP_REG and op.access & capstone.CS_AC_WRITE:
                pending.pop(op.reg, None)
    except Exception:
        pending.clear()

print("%d resolved string refs\n" % len(xrefs))
FILTER = sys.argv[1] if len(sys.argv) > 1 else ""
for a, va, s in xrefs:
    if FILTER and FILTER not in s:
        continue
    print("  0x%08x -> 0x%06x  %s" % (a, va, s[:110]))
