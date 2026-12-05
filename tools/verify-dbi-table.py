#!/usr/bin/env python3
"""Verify the built kernel's ddp_info table points at ddp_driver_dbi.

Layout of a module row:
    ... name, reg_num, drv, { dtname, base, irq, ... }
so from the DBI row's distinctive `base=0x14013000, irq=242` pair we can walk
back to the driver pointer and confirm it is no longer NULL.
"""
import struct
import sys

V = sys.argv[1] if len(sys.argv) > 1 else "/root/vortexos/kernel/out/vmlinux"
DRV_EXPECTED = 0xc12c88a8

d = open(V, "rb").read()
needle = struct.pack("<II", 0x14013000, 242)
hits = []
i = d.find(needle)
while i != -1:
    hits.append(i)
    i = d.find(needle, i + 1)

print("kernel:", V)
print("rows with base=0x14013000 irq=242:", len(hits))
ok = False
for h in hits:
    drv = struct.unpack_from("<I", d, h - 8)[0]
    print(f"  at file {h:#08x}: driver ptr = {drv:#010x}", end="")
    if drv == DRV_EXPECTED:
        print("  <- ddp_driver_dbi  OK")
        ok = True
    elif drv == 0:
        print("  <- NULL (slot still empty)")
    else:
        print()

print("\nRESULT:", "PASS" if ok else "FAIL")
sys.exit(0 if ok else 1)
