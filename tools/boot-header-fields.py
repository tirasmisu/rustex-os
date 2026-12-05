#!/usr/bin/env python3
"""Print every Android boot-image v2 header field, side by side.

LK loads kernel and ramdisk to the addresses named in the header. A repack that
preserves sizes but shifts an address produces an image that looks structurally
fine and still fails at boot, so the addresses are worth eyeballing next to a
known-good image.

Usage:
    python tools/boot-header-fields.py device-dump\\boot_a.live.bin build\\x.img
"""

import struct
import sys

FIELDS = [
    "kernel_size", "kernel_addr", "ramdisk_size", "ramdisk_addr",
    "second_size", "second_addr", "tags_addr", "page_size",
    "header_version", "os_version",
]


def show(path):
    raw = open(path, "rb").read()
    values = struct.unpack("<10I", raw[8:48])
    print(path)
    for name, value in zip(FIELDS, values):
        print(f"   {name:15} {value:#010x}  ({value:,})")
    cmd = raw[48:560].split(b"\0")[0].decode("ascii", "replace")
    print(f"   {'cmdline':15} {cmd!r}")
    extra = raw[560:608]
    print(f"   extra[560:608]  {extra.hex()}")
    print()


def main():
    for path in sys.argv[1:]:
        show(path)


if __name__ == "__main__":
    main()
