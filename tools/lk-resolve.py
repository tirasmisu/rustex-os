#!/usr/bin/env python3
"""Resolve LK PC-relative loads: for each `ldr rX,[pc,#imm]` followed by
`add rX, pc`, compute the effective target address and annotate it.

Usage: lk-resolve.py <image> <start> <end>
"""
import sys, struct
import capstone

img_path, start, end = sys.argv[1], int(sys.argv[2], 0), int(sys.argv[3], 0)
data = open(img_path, "rb").read()

md = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_THUMB)
insns = list(md.disasm(data[start:end], start))

pend = {}   # reg -> (literal_value, ldr_addr)
for ins in insns:
    line = "%06x  %-10s %s %s" % (ins.address, ins.bytes.hex(), ins.mnemonic, ins.op_str)
    note = ""

    if ins.mnemonic == "ldr" and "[pc," in ins.op_str:
        try:
            reg = ins.op_str.split(",")[0].strip()
            imm = int(ins.op_str.split("#")[-1].rstrip("]"), 0)
            lit_addr = ((ins.address + 4) & ~3) + imm
            if lit_addr + 4 <= len(data):
                val = struct.unpack_from("<I", data, lit_addr)[0]
                pend[reg] = (val, lit_addr)
                note = "   ; lit@%06x = 0x%08x" % (lit_addr, val)
        except Exception:
            pass

    elif ins.mnemonic == "add" and ins.op_str.strip().endswith(", pc"):
        reg = ins.op_str.split(",")[0].strip()
        if reg in pend:
            val, lit_addr = pend[reg]
            base = (ins.address + 4) & ~3
            target = (base + val) & 0xFFFFFFFF
            note += "   ; -> 0x%08x" % target
            if 0x70000 <= target < 0xB0000:
                raw = data[target:target + 48]
                printable = "".join(chr(c) if 32 <= c < 127 else "." for c in raw)
                note += "  rodata: %s" % printable
            del pend[reg]

    print(line + note)
