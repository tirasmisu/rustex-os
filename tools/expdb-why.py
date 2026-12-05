#!/usr/bin/env python3
"""Find why LK's load_bootimg_hdr() bailed.

boot_info.c only asserts on hdr_loaded *after* load_bootimg_hdr() returned
early, and every early return logs something specific. This prints those lines
with context so the cause is named rather than inferred.
"""
import re

d = open(r"device-dump\expdb.bin", "rb").read()

needles = [
    b"invalid boot image header",
    b"boot image load fail",
    b"mkimg header load fail",
    b"unknown boot image type",
    b"bootimg_hdr",
    b"mkimg",
    b"AVB",
    b"avb",
]

for s in needles:
    print(f"{s.decode():28} -> {d.count(s)}")

print("\n===== context around parsing failures =====")
printed = 0
for s in [b"invalid boot image header", b"boot image load fail",
          b"mkimg header load fail", b"unknown boot image type"]:
    for m in re.finditer(re.escape(s), d):
        lo = max(0, m.start() - 400)
        hi = min(len(d), m.end() + 400)
        txt = d[lo:hi].decode("ascii", "replace")
        print(f"\n--- {s.decode()} @ {m.start():#x}")
        for line in txt.splitlines():
            if line.strip():
                print("   ", line[:210])
        printed += 1
        if printed > 6:
            raise SystemExit(0)

if not printed:
    print("  (no parse-failure line present)")
