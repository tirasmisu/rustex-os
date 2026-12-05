#!/usr/bin/env python3
"""Locate `struct DDP_MODULE_DRIVER ddp_driver_dbi` in the stock kernel image.

The shipping kernel was built from MediaTek source we do not have, so its DBI
engine cannot be read — only measured. This finds the driver struct by its shape
instead of by name (the image is stripped):

    offset 0x00  enum DISP_MODULE_ENUM module   == DISP_MODULE_DBI (33)
    offset 0x04  init pointer                   -> .text
    offset 0x08  deinit pointer                 -> .text
    offset 0x0c  config pointer                 -> .text
    ...

All 23 function pointers must land inside .text, which is what makes this
specific enough to trust: a chance 33 in data would not be followed by 23 valid
code pointers.

Usage:
    python tools/find-ddp-dbi.py [vmlinux.bin]
"""
import struct
import sys

TEXT_LO = 0xC0008000  # _text
TEXT_HI = 0xC0F00000          # past the end of .text in this image
BASE = 0xC0008000             # VA = BASE + file offset (<= _text at file 0)
DISP_MODULE_DBI = 33
NPtr = 23                     # init .. switch_to_nonsec

FIELD_NAMES = [
    "init", "deinit", "config", "start", "trigger", "stop", "reset",
    "power_on", "power_off", "suspend", "resume", "is_idle", "is_busy",
    "dump_info", "bypass", "build_cmdq", "set_lcm_utils", "set_listener",
    "cmd", "ioctl", "enable_irq", "connect", "switch_to_nonsec",
]


def is_code(v):
    return TEXT_LO <= v < TEXT_HI and (v & 3) == 0


def main():
    path = sys.argv[1] if len(sys.argv) > 1 else r"device-dump\kernel\vmlinux.bin"
    d = open(path, "rb").read()
    print(f"image {len(d):,} bytes, text window {TEXT_LO:#x}..{TEXT_HI:#x}")

    hits = []
    for off in range(0, len(d) - (4 + NPtr * 4), 4):
        if struct.unpack_from("<I", d, off)[0] != DISP_MODULE_DBI:
            continue
        ptrs = struct.unpack_from(f"<{NPtr}I", d, off + 4)
        if all(is_code(p) for p in ptrs):
            hits.append((off, ptrs))

    print(f"candidate ddp_driver_dbi structs: {len(hits)}\n")
    for off, ptrs in hits:
        print(f"struct at file {off:#08x}  (VA {BASE + off:#x})")
        for name, p in zip(FIELD_NAMES, ptrs):
            print(f"  {name:18} {p:#010x}  file {p - BASE:#08x}")
        print()

    if not hits:
        return 1
    # The config/deinit/count signature is what downstream tooling consumes.
    off, ptrs = hits[0]
    import json
    print("JSON:", json.dumps({
        "struct_file_off": off,
        "struct_va": BASE + off,
        **{n: p for n, p in zip(FIELD_NAMES, ptrs)},
    }))
    return 0


if __name__ == "__main__":
    sys.exit(main())
