#!/usr/bin/env python3
"""Find the stock kernel's module descriptor for DBI, then its driver struct.

The `ddp_info` table holds, per module:

    enum module; enum type; char *name; int reg_num; struct DDP_MODULE_DRIVER *drv;
    struct { char *dtname; u32 base; u32 irq; ... }

The DBI row carries base 0x14013000 and IRQ 242. Those two integers are in
`.data`, so the descriptor can be found by value without any symbol table — and
from it the `drv` pointer falls out, which finally names `ddp_driver_dbi`'s
functions in the stripped image.

This matters because the source-level register offsets are ambiguous: mt6771
assigns the struct directly at the base (so DBI_STA lands at +0x3000) while its
own dump function reads +0x000. Reading the shipping code settles it.
"""
import struct
import sys

VMLINUX = sys.argv[1] if len(sys.argv) > 1 else r"device-dump\kernel\vmlinux.bin"
BASE = 0xC0008000
CODE_LO, CODE_HI = BASE, BASE + 0x0E00000

d = open(VMLINUX, "rb").read()


def le(v):
    return struct.pack("<I", v)


def is_code(v):
    return CODE_LO <= v < CODE_HI and (v & 3) == 0


def is_data_ptr(v):
    return BASE <= v < BASE + len(d) and (v & 3) == 0


base_phys = 0x14013000
irq = 242

print(f"searching for base {base_phys:#x} and irq {irq} ...\n")
hits = [m.start() for m in __import__("re").finditer(
    __import__("re").escape(le(base_phys)), d)]
print(f"{base_phys:#x} occurs {len(hits)} time(s): {[hex(h) for h in hits[:10]]}\n")

for off in hits:
    print(f"--- candidate descriptor containing {base_phys:#x} at file {off:#08x}")
    # The descriptor's trailing struct is {dtname, base, irq, ...}; walk back a
    # window and print every word, annotated, so the shape is visible.
    start = max(0, off - 0x40)
    for i in range(start, off + 0x20, 4):
        w = struct.unpack_from("<I", d, i)[0]
        tags = []
        if i == off:
            tags.append("<= DBI BASE")
        if i == off + 4:
            tags.append(f"<= irq field? ({w})")
        if is_code(w):
            tags.append("code ptr")
        elif is_data_ptr(w):
            s = d[w - BASE:w - BASE + 48].split(b"\0")[0]
            if s and all(32 <= c < 127 for c in s):
                tags.append(f"str -> {s.decode()!r}")
            else:
                tags.append("data ptr")
        elif w < 0x1000:
            tags.append("small int")
        print(f"  +{i - start:03x} file {i:#08x}  {w:#010x}  {' '.join(tags)}")
    print()
