"""Disassemble an address range of the pulled ARM ELF.

Usage: python3 tools/disrange.py <start-hex> <end-hex> [arm|thumb]
Literal-pool loads are resolved inline so string references are readable.
"""
import struct
import sys

import capstone

PATH = "device-dump/volte_imsm_93.bin"
start = int(sys.argv[1], 16)
end = int(sys.argv[2], 16)
mode = (sys.argv[3] if len(sys.argv) > 3 else "arm").lower()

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


def read_str(va):
    if not (RODATA["addr"] <= va < RODATA["addr"] + RODATA["size"]):
        return None
    fo = RODATA["off"] + (va - RODATA["addr"])
    e = data.find(b"\0", fo)
    if e < 0 or e - fo > 160:
        return None
    try:
        return data[fo:e].decode("ascii")
    except UnicodeDecodeError:
        return None


def read_word(va):
    if not (TEXT["addr"] <= va < TEXT["addr"] + TEXT["size"]):
        return None
    return struct.unpack_from("<I", data, TEXT["off"] + (va - TEXT["addr"]))[0]


md = capstone.Cs(capstone.CS_ARCH_ARM,
                 capstone.CS_MODE_THUMB if mode == "thumb" else capstone.CS_MODE_ARM)
md.detail = True
md.skipdata = True

blob = data[TEXT["off"] + (start - TEXT["addr"]):TEXT["off"] + (end - TEXT["addr"])]
for insn in md.disasm(blob, start):
    note = ""
    if insn.mnemonic == "ldr":
        for op in insn.operands:
            if op.type == capstone.arm.ARM_OP_MEM and op.mem.base == capstone.arm.ARM_REG_PC:
                pc = insn.address + (4 if mode == "thumb" else 8)
                lit = ((pc + 3) & ~3) + op.mem.disp if mode == "thumb" else (pc & ~3) + op.mem.disp
                val = read_word(lit)
                if val is not None:
                    s = read_str(val)
                    if s:
                        note = "   ; 0x%x \"%s\"" % (val, s[:70])
                    else:
                        note = "   ; 0x%x" % val
    raw = insn.bytes.hex()
    print("0x%08x  %-8s %-24s %-28s%s" % (insn.address, raw, insn.mnemonic, insn.op_str, note))
