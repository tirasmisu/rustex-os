"""Find BL callers of a target address."""
import struct
import sys

import capstone

PATH = "device-dump/volte_imsm_93.bin"
targets = {int(a, 16) for a in sys.argv[1:]}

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
TEXT = next(s for s in secs if s["name"] == ".text")
code = data[TEXT["off"]:TEXT["off"] + TEXT["size"]]

md = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_ARM)
md.detail = True
md.skipdata = True

for insn in md.disasm(code, TEXT["addr"]):
    if insn.mnemonic != "bl":
        continue
    for op in insn.operands:
        if op.type == capstone.arm.ARM_OP_IMM and op.imm in targets:
            print("0x%08x  bl 0x%x" % (insn.address, op.imm))
