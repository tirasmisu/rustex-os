#!/usr/bin/env python3
"""
lcmident.py -- attribute recovered LCM init tables to specific drivers.

Recovering a table is not the same as knowing whose table it is. This resolves
that by following the only hard evidence available in a symbol-less image: the
driver struct holds the entry-point pointers, and each entry point loads its
init table address from a nearby literal pool. So a table belongs to a driver if
its address (base + file offset) appears as a 32-bit literal close to that
driver's function.

Everything here is derived, not guessed:

    base          0xc0008000   (validated by xref.py: the name string resolves)
    driver struct located by the pointer to its name string
    entry points  read out of that struct
    table owner   nearest literal reference to a known entry point

    python tools/lcmident.py vmlinux.bin
    python tools/lcmident.py vmlinux.bin --emit firmware/lcm
"""

from __future__ import annotations

import argparse
import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lcmtable import decode_table, scan as scan_tables  # noqa: E402

BASE = 0xC0008000

# Function entry points read from the LCM_DRIVER structs (see xref.py output).
# File offsets = VA - BASE.
DRIVERS = {
    "st7789p3_dbi_4wire": {
        "struct": 0x13C8A94,
        "init": 0x829720,      # 0xc0831720 - base
        "suspend": 0x829B14,
        "resume": 0x829B70,
    },
    "gc9305_dbi_c_4wire": {
        "struct": 0x13C89F0,
        "init": 0x828F34,      # 0xc0830f34 - base
        "suspend": 0x8294CC,
        "resume": 0x829518,
    },
}

# How far from an entry point a literal pool entry may sit.
MAX_DISTANCE = 0x2000


def u32(d: bytes, off: int) -> int:
    return struct.unpack_from("<I", d, off)[0]


def find_pointer(d: bytes, value: int) -> list[int]:
    pat = struct.pack("<I", value)
    out, start = [], 0
    while True:
        i = d.find(pat, start)
        if i < 0:
            return out
        out.append(i)
        start = i + 1


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("image")
    ap.add_argument("--emit", metavar="DIR", help="write a C header per driver")
    ap.add_argument("--min-words", type=int, default=12)
    args = ap.parse_args(argv)

    with open(args.image, "rb") as f:
        d = f.read()
    print(f"{args.image}: {len(d):,} bytes\n")

    tables = scan_tables(d, args.min_words)
    print(f"{len(tables)} candidate table(s)\n")

    assignments: dict[str, list] = {name: [] for name in DRIVERS}

    for off, words, entries in tables:
        va = BASE + off
        refs = find_pointer(d, va)
        if not refs:
            continue
        for driver, info in DRIVERS.items():
            anchors = (info["init"], info["suspend"], info["resume"])
            best = None
            for ref in refs:
                for a in anchors:
                    dist = abs(ref - a)
                    if dist <= MAX_DISTANCE and (best is None or dist < best[0]):
                        best = (dist, a)
            if best:
                assignments[driver].append((off, va, entries, best))

    for driver, found in assignments.items():
        info = DRIVERS[driver]
        print(f"=== {driver} (init @ {BASE + info['init']:#x}) ===")
        if not found:
            print("  no table attributed\n")
            continue
        found.sort(key=lambda t: t[3][0])
        for off, va, entries, (dist, anchor) in found:
            known = sum(1 for c, _, _ in entries
                        if c in {0x11, 0x29, 0x36, 0x3A, 0x21, 0x2C})
            print(f"  table @{off:#x} (VA {va:#x}): {len(entries)} entries, "
                  f"literal {dist:#x} bytes from {BASE + anchor:#x}, "
                  f"{known} key cmd(s)")
        print()

    if args.emit:
        os.makedirs(args.emit, exist_ok=True)
        for driver, found in assignments.items():
            if not found:
                continue
            best = min(found, key=lambda t: t[3][0])
            off, va, entries, (dist, anchor) = best
            path = os.path.join(args.emit, f"{driver}.h")
            with open(path, "w", encoding="utf-8") as f:
                f.write(f"/* Recovered from the vendor kernel image.\n"
                        f" *\n"
                        f" * driver : {driver}\n"
                        f" * source : kernel Image, file offset {off:#x} "
                        f"(VA {va:#x})\n"
                        f" * linked : {dist:#x} bytes from the driver's entry "
                        f"point at {BASE + anchor:#x}\n"
                        f" *\n"
                        f" * NOT vendor source. Reconstructed by decoding an\n"
                        f" * lcm_setting_table_t array, so verify on hardware\n"
                        f" * before trusting it.\n"
                        f" */\n\n")
                f.write(f"#define {driver.upper()}_INIT_LEN {len(entries)}\n\n")
                f.write("static const struct {\n"
                        "    unsigned char cmd;\n"
                        "    unsigned char count;\n"
                        "    unsigned char params[32];\n"
                        f"}} {driver}_init[] = {{\n")
                for cmd, count, params in entries:
                    p = ", ".join(f"0x{v:02X}" for v in params)
                    f.write(f"    {{ 0x{cmd:02X}, {count}, {{ {p} }} }},\n")
                f.write("};\n")
            print(f"wrote {path} ({len(entries)} entries)")

    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
