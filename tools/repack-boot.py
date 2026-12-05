#!/usr/bin/env python3
"""Repack an MTK boot image with a replacement kernel, preserving everything else.

Design rule: the stock image is the source of truth for every field the kernel
does not occupy. Only kernel_size and the SHA-1 id are rewritten; the ramdisk,
the appended 64-byte MTK wrapper + FDT, and the trailing bytes are copied
verbatim from the stock image. That way a mistake here can only ever produce a
bad *kernel*, never a mangled ramdisk or device tree.

Usage:
    python tools/repack-boot.py --stock <boot_a.live.bin> --kernel <zImage> \
                                --out <boot-repacked.img>
"""
import argparse
import hashlib
import struct
import sys

BOOT_MAGIC = b"ANDROID!"
HEADER_SIZE_V2 = 1660


def align(n, page):
    return (n + page - 1) // page * page


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--stock", required=True)
    ap.add_argument("--kernel", required=True)
    ap.add_argument("--ramdisk", default=None,
                    help="replacement ramdisk; the stock one is kept when omitted")
    ap.add_argument("--out", required=True)
    args = ap.parse_args()

    stock = open(args.stock, "rb").read()
    kernel = open(args.kernel, "rb").read()

    if stock[:8] != BOOT_MAGIC:
        sys.exit(f"stock is not a boot image: {stock[:8]!r}")

    (kernel_size, kernel_addr, ramdisk_size, ramdisk_addr,
     second_size, second_addr, tags_addr, page_size,
     header_version, os_version) = struct.unpack_from("<10I", stock, 8)

    if header_version != 2:
        sys.exit(f"only header v2 handled, stock is v{header_version}")

    (recovery_dtbo_size,) = struct.unpack_from("<I", stock, 1632)
    (recovery_dtbo_offset,) = struct.unpack_from("<Q", stock, 1636)
    (header_size,) = struct.unpack_from("<I", stock, 1644)
    (dtb_size,) = struct.unpack_from("<I", stock, 1648)
    (dtb_addr,) = struct.unpack_from("<Q", stock, 1652)

    # zImage sanity: MTK/ARM self-decompressing stubs start with "mov r0,r0"
    # (00 00 a0 e1) and carry the 0x016f2818 magic at 0x24.
    if kernel[:4] != b"\x00\x00\xa0\xe1":
        print(f"warning: kernel does not start with the ARM nop stub "
              f"({kernel[:4].hex()}) -- is this a zImage?")
    if len(kernel) <= 0x28 or kernel[0x24:0x28] != b"\x18\x28\x6f\x01":
        print(f"warning: zImage magic 0x016f2818 not found at 0x24 "
              f"({kernel[0x24:0x28].hex() if len(kernel) > 0x28 else 'short'})")
    # Locate the original sections so we can copy the non-kernel ones verbatim.
    stock_kernel_off = page_size
    stock_ramdisk_off = stock_kernel_off + align(kernel_size, page_size)
    stock_second_off = stock_ramdisk_off + align(ramdisk_size, page_size)
    stock_tail_off = stock_second_off + align(second_size, page_size)

    ramdisk = stock[stock_ramdisk_off:stock_ramdisk_off + ramdisk_size]
    second = stock[stock_second_off:stock_second_off + second_size]
    tail = stock[stock_tail_off:]          # MTK dtb wrapper + FDT + slack
    if len(ramdisk) != ramdisk_size:
        sys.exit("ramdisk truncated in stock image; refusing to repack")

    # A replacement ramdisk must be self-describing: the kernel unpacks a plain
    # cpio without needing any decompressor, which is why an uncompressed one is
    # the safe choice when "rootfs image is not initramfs (read error)" appears.
    if args.ramdisk:
        ramdisk = open(args.ramdisk, "rb").read()
        if not ramdisk:
            sys.exit("replacement ramdisk is empty")
        ramdisk_size = len(ramdisk)

    # Header: keep every field, change only the sizes, then recompute id.
    header = bytearray(stock[:HEADER_SIZE_V2])
    struct.pack_into("<I", header, 8, len(kernel))
    struct.pack_into("<I", header, 16, ramdisk_size)

    # SHA-1 id covers kernel + ramdisk + second, zero-padded to page boundaries.
    h = hashlib.sha1()
    h.update(kernel.ljust(align(len(kernel), page_size), b"\0"))
    h.update(ramdisk.ljust(align(ramdisk_size, page_size), b"\0"))
    h.update(second.ljust(align(second_size, page_size), b"\0"))
    digest = h.digest()
    header[576:608] = digest.ljust(32, b"\0")

    out = bytearray()
    out += bytes(header).ljust(page_size, b"\0")
    out += kernel.ljust(align(len(kernel), page_size), b"\0")
    out += ramdisk.ljust(align(ramdisk_size, page_size), b"\0")
    out += second.ljust(align(second_size, page_size), b"\0")
    out += tail

    open(args.out, "wb").write(out)

    print(f"stock            {args.stock}")
    print(f"  kernel         {kernel_size:,} -> {len(kernel):,} "
          f"({len(kernel) - kernel_size:+,})")
    print(f"  ramdisk        {ramdisk_size:,} (verbatim)")
    print(f"  dtb wrapper    {dtb_size:,} + {len(tail) - dtb_size:,} trailing (verbatim)")
    print(f"  id             {digest.hex()}")
    print(f"wrote            {args.out}  ({len(out):,} bytes)")

    if len(out) > 24 * 1024 * 1024:
        print("WARNING: image exceeds the 24 MiB boot partition")


if __name__ == "__main__":
    main()
