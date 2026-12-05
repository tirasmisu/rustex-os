#!/usr/bin/env python3
"""Find strings in a raw kernel image and the words/movw-movt pairs pointing at them.

    python tools/find-str-refs.py vmlinux.bin lcm_backlight_out0_gpio ...
"""
import struct
import sys

BASE = 0xC0008000
d = open(sys.argv[1], "rb").read()
words = struct.unpack_from(f"<{len(d) // 4}I", d)


def movw_movt_refs(va):
    lo, hi = va & 0xFFFF, va >> 16
    hits = []
    for i, w in enumerate(words):
        if (w & 0x0FF00000) != 0x03000000:
            continue
        if ((w >> 4) & 0xF000) | (w & 0xFFF) != lo:
            continue
        rd = (w >> 12) & 0xF
        for k in range(i + 1, min(i + 8, len(words))):
            t = words[k]
            if (t & 0x0FF00000) == 0x03400000 and ((t >> 12) & 0xF) == rd:
                if ((t >> 4) & 0xF000) | (t & 0xFFF) == hi:
                    hits.append(BASE + 4 * i)
                break
    return hits


for s in sys.argv[2:]:
    pat = s.encode() + b"\0"
    i = 0
    while (i := d.find(pat, i)) >= 0:
        if i == 0 or d[i - 1] == 0:
            va = BASE + i
            ptrs = [BASE + 4 * k for k, w in enumerate(words) if w == va]
            print(f"{s} @ {va:#x}  word-refs={[hex(p) for p in ptrs]}"
                  f"  movw/movt={[hex(p) for p in movw_movt_refs(va)]}")
        i += 1
