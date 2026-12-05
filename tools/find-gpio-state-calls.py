#!/usr/bin/env python3
"""Find disp_dts_gpio_select_state() in the shipped kernel and its callers by state.

The state-name table (mode_te_gpio ... lcm_backlight_out1_gpio) is referenced
by disp_dts_gpio_init; select_state is the function that indexes the pinctrl
state array that init fills. Rather than prove which is which, list every
function that references the table or the state array, then every BL to them
with the immediate loaded into r0 just before the call.

    python tools/find-gpio-state-calls.py vmlinux.bin c0e904f8
"""
import struct
import sys

BASE = 0xC0008000
d = open(sys.argv[1], "rb").read()
words = struct.unpack_from(f"<{len(d) // 4}I", d)
table = int(sys.argv[2], 16)


def imm16(w):
    return ((w >> 4) & 0xF000) | (w & 0xFFF)


def refs(va):
    lo, hi = va & 0xFFFF, va >> 16
    out = []
    for i, w in enumerate(words):
        if (w & 0x0FF00000) == 0x03000000 and imm16(w) == lo:
            rd = (w >> 12) & 0xF
            for k in range(i + 1, min(i + 8, len(words))):
                t = words[k]
                if (t & 0x0FF00000) == 0x03400000 and ((t >> 12) & 0xF) == rd:
                    if imm16(t) == hi:
                        out.append(i)
                    break
    return out


def func_start(i):
    for k in range(i, max(i - 400, 0), -1):
        w = words[k]
        if (w & 0xFFFF0000) == 0xE92D0000:
            return k
    return None


def bl_target(i):
    w = words[i]
    if (w & 0x0F000000) != 0x0B000000 or (w >> 28) == 0xF:
        return None
    imm = w & 0xFFFFFF
    if imm & 0x800000:
        imm -= 1 << 24
    return BASE + 4 * i + 8 + (imm << 2)


funcs = set()
for i in refs(table):
    s = func_start(i)
    print(f"table ref @ {BASE + 4 * i:#x}  in func {BASE + 4 * s:#x}")
    funcs.add(BASE + 4 * s)

for f in sorted(funcs):
    print(f"\n== callers of {f:#x}")
    for i in range(len(words)):
        if bl_target(i) == f:
            r0 = None
            for k in range(i - 1, max(i - 6, 0), -1):
                w = words[k]
                if (w & 0x0FFFF000) == 0x03A00000:
                    r0 = w & 0xFF
                    break
            print(f"  {BASE + 4 * i:#x}  r0={r0}")
