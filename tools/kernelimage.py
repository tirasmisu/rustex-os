#!/usr/bin/env python3
"""
kernelimage.py -- split an Android boot image and locate kernel data.

The Vortex boot image holds an *uncompressed* ARM `Image` (preamble
`00 00 a0 e1` = `mov r0, r0`), which means kernel rodata -- including MTK LCM
driver init tables -- is directly readable without decompression.

    python tools/kernelimage.py boot_a.bin --split out/
    python tools/kernelimage.py boot_a.bin --info
"""

from __future__ import annotations

import argparse
import os
import struct
import sys


def parse(d: bytes) -> dict:
    if d[:8] != b"ANDROID!":
        # MTK-wrapped images put a 0x58881688 header first.
        if d[:4] == b"\x88\x16\x88\x58":
            return {"mtk_wrapped": True, "size": struct.unpack_from("<I", d, 4)[0]}
        raise SystemExit("not an Android boot image")

    kernel_size, kernel_addr = struct.unpack_from("<II", d, 8)
    ramdisk_size, ramdisk_addr = struct.unpack_from("<II", d, 16)
    second_size, _ = struct.unpack_from("<II", d, 24)
    _, page = struct.unpack_from("<II", d, 32)
    hdr_version = struct.unpack_from("<I", d, 40)[0]
    cmdline = d[64:576].split(b"\x00")[0].decode("ascii", "replace")

    return {
        "mtk_wrapped": False,
        "kernel_size": kernel_size,
        "kernel_addr": kernel_addr,
        "ramdisk_size": ramdisk_size,
        "second_size": second_size,
        "page": page,
        "hdr_version": hdr_version,
        "cmdline": cmdline,
    }


def align(n: int, page: int) -> int:
    return (n + page - 1) // page * page


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("image")
    ap.add_argument("--info", action="store_true")
    ap.add_argument("--split", metavar="DIR")
    args = ap.parse_args(argv)

    with open(args.image, "rb") as f:
        d = f.read()
    info = parse(d)

    if info["mtk_wrapped"]:
        print(f"MTK-wrapped image, payload {info['size']:,} bytes")
        return 0

    print(f"page         : {info['page']}")
    print(f"kernel       : {info['kernel_size']:,} bytes @ {info['kernel_addr']:#x}")
    print(f"ramdisk      : {info['ramdisk_size']:,} bytes")
    print(f"second       : {info['second_size']:,} bytes")
    print(f"cmdline      : {info['cmdline']}")

    page = info["page"]
    k_off = page
    r_off = k_off + align(info["kernel_size"], page)
    kernel = d[k_off:k_off + info["kernel_size"]]

    magic = kernel[:8]
    print(f"kernel magic : {magic.hex()}")
    # NOTE: `mov r0, r0` starts BOTH an uncompressed Image and a zImage
    # decompressor stub, so it alone proves nothing. Check the zImage magic at
    # 0x24 and the compression signature to tell them apart.
    zimage_magic = struct.unpack_from("<I", kernel, 0x24)[0] if len(kernel) > 0x28 else 0
    if zimage_magic == 0x016F2818:
        print("             -> zImage (self-decompressing stub)")
        for name, sig in (("gzip", b"\x1f\x8b\x08"), ("lz4", b"\x02\x21\x4c\x18"),
                          ("xz", b"\xfd7zXZ"), ("zstd", b"\x28\xb5\x2f\xfd")):
            pos = kernel.find(sig, 0x100)
            if pos >= 0:
                print(f"                {name} payload at {pos:#x} "
                      f"-- decompress with tools/unzimage.py")
                break
    elif magic[:4] == b"\x00\x00\xa0\xe1":
        print("             -> likely an uncompressed ARM Image (no zImage magic)")
    elif magic[:2] == b"\x1f\x8b":
        print("             -> gzip compressed")
    else:
        print("             -> unrecognised container")

    if args.split:
        os.makedirs(args.split, exist_ok=True)
        kp = os.path.join(args.split, "kernel.img")
        with open(kp, "wb") as f:
            f.write(kernel)
        print(f"\nwrote {kp} ({len(kernel):,} bytes)")
        if info["ramdisk_size"]:
            rp = os.path.join(args.split, "ramdisk.cpio")
            with open(rp, "wb") as f:
                f.write(d[r_off:r_off + info["ramdisk_size"]])
            print(f"wrote {rp} ({info['ramdisk_size']:,} bytes)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
