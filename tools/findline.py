"""Find log call sites by their source line number.

MTK logging passes __LINE__ as an argument, so each log statement carries a
movw/mov of the literal line number immediately before the log call. Searching
for 2509 (imsmmd.c:2509, the ACT_DATA_CALL_CNF log) and 2653 (the
DATA_CALL_INFO_IND log) locates the real handler code rather than the string
name table.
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
TEXT = sec[".text"]
code = data[TEXT["off"]:TEXT["off"] + TEXT["size"]]
base = TEXT["addr"]

targets = [int(a, 0) for a in sys.argv[1:]] or [2509, 2653, 2627]

md = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_ARM)
md.detail = True
md.skipdata = True

hits = []
for insn in md.disasm(code, base):
    if insn.mnemonic not in ("movw", "mov"):
        continue
    for op in insn.operands:
        if op.type == capstone.arm.ARM_OP_IMM and op.imm in targets:
            hits.append((insn.address, op.imm, insn.mnemonic))
            break

print("movw matches for %s: %d" % (targets, len(hits)))
for a, v, m in hits:
    print("  0x%08x  %s #%d" % (a, m, v))
