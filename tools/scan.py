"""Scan for comparisons against a given register, to recover a switch/if-chain.

Usage: python3 tools/scan.py <reg> [start-hex] [end-hex]
"""
import struct
import sys

import capstone

PATH = "device-dump/volte_imsm_93.bin"
reg = sys.argv[1] if len(sys.argv) > 1 else "r5"
lo = int(sys.argv[2], 16) if len(sys.argv) > 2 else 0
hi = int(sys.argv[3], 16) if len(sys.argv) > 3 else 0xFFFFFFFF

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

start = max(lo, TEXT["addr"])
blob = data[TEXT["off"] + (start - TEXT["addr"]):TEXT["off"] + (min(hi, TEXT["addr"] + TEXT["size"]) - TEXT["addr"])]

md = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_ARM)
md.detail = True
md.skipdata = True

for insn in md.disasm(blob, start):
    if insn.mnemonic != "cmp" or len(insn.operands) < 2:
        continue
    a, b = insn.operands
    if a.type != capstone.arm.ARM_OP_REG or insn.reg_name(a.reg) != reg:
        continue
    val = insn.op_str
    print("0x%08x  cmp %s" % (insn.address, val))
