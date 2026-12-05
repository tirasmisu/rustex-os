"""List function prologues (push/stmdb sp!) in an address range."""
import struct
import sys

import capstone

PATH = "device-dump/volte_imsm_93.bin"
lo = int(sys.argv[1], 16)
hi = int(sys.argv[2], 16)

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

blob = data[TEXT["off"] + (lo - TEXT["addr"]):TEXT["off"] + (hi - TEXT["addr"])]
md = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_ARM)
md.detail = True
md.skipdata = True

for insn in md.disasm(blob, lo):
    if insn.mnemonic in ("push", "stmdb") and "sp" in insn.op_str and "lr" in insn.op_str:
        print("0x%08x  %-6s %s" % (insn.address, insn.mnemonic, insn.op_str))
