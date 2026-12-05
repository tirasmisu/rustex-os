#!/usr/bin/env python3
"""Check how much of a boot image's ramdisk the gzip decoder actually consumes.

The kernel reported "rootfs image is not initramfs (read error); looks like an
initrd", which is what it says when the decompressor wants more input than the
initrd contains -- a truncated stream, or a stream followed by bytes the kernel
insists on reading. So we need to know whether the gzip member ends exactly at
the declared ramdisk size or stops short of it.

Usage:
    python tools/check-ramdisk-gzip.py build\\boot_a.tele.low.trim.img [...]
"""

import struct
import sys
import zlib

HEADER_V2 = 1664
PAGE = 2048


def ramdisk(path):
    raw = open(path, "rb").read()
    if raw[:8] != b"ANDROID!":
        return None, "not an Android boot image"
    kernel_size, _kaddr, ramdisk_size, _raddr = struct.unpack("<IIII", raw[8:24])
    page = struct.unpack("<I", raw[36:40])[0] or 2048
    version = struct.unpack("<I", raw[40:44])[0]
    hdr_len = 1664 if version >= 1 else 608
    if version < 1:
        return None, f"header v{version} has no separate dtb layout"
    base = ((hdr_len + page - 1) // page) * page
    start = base + ((kernel_size + page - 1) // page) * page
    return raw[start:start + ramdisk_size], None


def main():
    for path in sys.argv[1:]:
        rd, err = ramdisk(path)
        print(f"{path}")
        if err:
            print(f"   {err}")
            continue
        if not rd:
            print("   empty ramdisk")
            continue
        d = zlib.decompressobj(31)
        try:
            out = d.decompress(rd) + d.flush()
        except Exception as exc:  # noqa: BLE001
            print(f"   decoder failed after {len(rd):,} bytes: {exc}")
            continue
        used = len(rd) - len(d.unused_data)
        print(f"   ramdisk {len(rd):,}  consumed {used:,}  "
              f"leftover {len(d.unused_data):,}  cpio entries {out.count(b'070701')}")
        print(f"   first4 {rd[:4].hex()}  last8 {rd[-8:].hex()}")
        if d.unused_data:
            print(f"   LEFTOVER {d.unused_data[:16].hex()}")
        if not out.rstrip(b"\0").endswith(b"TRAILER!!!"):
            tail = out[-40:].replace(b"\0", b".")
            print(f"   WARNING no TRAILER at end: ...{tail!r}")


if __name__ == "__main__":
    main()
