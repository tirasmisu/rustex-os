#!/usr/bin/env python3
"""Calibrate pointer base and locate code that references DBI debug strings.

Two questions, both cheap to answer exactly:
  1. Are kernel pointers absolute VAs of the form 0xc0000000 + file_offset?
     (Confirmed earlier for the panel name string; re-confirmed here.)
  2. Which code sites reference the stock kernel's DBI format strings? Their
     addresses are what the function finder needs, because the image is stripped.
"""
import re
import struct
import sys

path = sys.argv[1] if len(sys.argv) > 1 else r"device-dump\kernel\vmlinux.bin"
d = open(path, "rb").read()
BASE = 0xC0008000


def le_addr(va):
    return struct.pack("<I", va)


# --- 1. calibration ---------------------------------------------------------
calib = d.find(b"st7789p3_dbi_4wire\0")
assert calib > 0, "panel name string not found"
va = BASE + calib
hits = [m.start() for m in re.finditer(re.escape(le_addr(va)), d)]
print(f"calibration: 'st7789p3_dbi_4wire' at file {calib:#x} -> VA {va:#x}")
print(f"             absolute-pointer refs found: {len(hits)} "
      f"{[hex(h) for h in hits[:5]]}")
print(f"             => mapping VA = {BASE:#x} + file_offset is "
      f"{'CONFIRMED' if hits else 'WRONG'}\n")

# --- 2. DBI debug strings ---------------------------------------------------
targets = [b"ddp_dbi_config", b"ddp_dbi_start", b"ddp_dbi_init",
           b"ddp_dbi_deinit", b"ddp_dbi_set_lcm_utils", b"ddp_dbi_trigger",
           b"ddp_dbi_stop", b"ddp_dbi_reset", b"ddp_dbi_dump"]
print("string -> VA -> code references:")
refs = {}
for t in targets:
    i = d.find(t + b"\0")
    if i < 0:
        print(f"  {t.decode():24} NOT PRESENT")
        continue
    # MTK log format strings have a prefix before the text (SOH + a level
    # digit), and *that* prefix byte is the address the code loads. Rather than
    # guess the prefix shape, try each plausible start and keep the one that is
    # actually referenced by a pointer.
    best = None
    for back in range(0, 5):
        sva = BASE + i - back
        r = [m.start() for m in re.finditer(re.escape(le_addr(sva)), d)]
        if r:
            best = (i - back, sva, r)
            break
    if best:
        start, sva, r = best
        refs[t] = (sva, r)
        print(f"  {t.decode():20} start {start:#08x} VA {sva:#010x} "
              f"prefix {d[start:i].hex()} refs {len(r)} "
              f"{[hex(x) for x in r[:4]]}")
    else:
        print(f"  {t.decode():20} file {i:#08x} NO PREFIXED REF FOUND")

print()
# --- 3. Which .text-ish regions hold those references? ---------------------
code_refs = sorted({x for _, r in refs.values() for x in r})
print(f"distinct reference sites: {len(code_refs)}")
for x in code_refs[:20]:
    print(f"  file {x:#08x}  VA {BASE + x:#010x}  bytes "
          f"{d[x - 8:x + 8].hex(' ')}")
