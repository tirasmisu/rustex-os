#!/usr/bin/env python3
"""Replace the ramdisk in an MTK boot image, keeping kernel and DTB byte-identical.

This is the counterpart to repack-boot.py: that one keeps the ramdisk and swaps
the kernel, this one keeps the kernel and swaps the ramdisk. Everything the
kernel does not need to change is copied verbatim, so the only thing this tool
can produce is a bad ramdisk -- never a bad kernel or a mangled device tree.

That matters here because the DTB in the source image already carries the
charger-current patches, and they must survive: the whole point of the resulting
image is that it charges.

Usage:
    python tools/repack-ramdisk.py --stock build/boot_a.usb1500.img \
                                   --ramdisk build/ramdisk-init.cpio.gz \
                                   --out build/boot_a.stub.img
"""
import argparse
import hashlib
import struct
import sys

BOOT_MAGIC = b"ANDROID!"
HEADER_SIZE_V2 = 1660
PARTITION_SIZE = 25165824


def align(n, page):
    return (n + page - 1) // page * page


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--stock", required=True)
    ap.add_argument("--ramdisk", required=True)
    ap.add_argument("--out", required=True)
    args = ap.parse_args()

    stock = open(args.stock, "rb").read()
    ramdisk = open(args.ramdisk, "rb").read()

    if stock[:8] != BOOT_MAGIC:
        sys.exit(f"stock is not a boot image: {stock[:8]!r}")

    (kernel_size, _ka, ramdisk_size, _ra,
     second_size, _sa, _ta, page_size,
     header_version, _os) = struct.unpack_from("<10I", stock, 8)

    if header_version != 2:
        sys.exit(f"only header v2 handled, stock is v{header_version}")

    (recovery_dtbo_size,) = struct.unpack_from("<I", stock, 1632)
    (dtb_size,) = struct.unpack_from("<I", stock, 1648)

    # recovery_dtbo sits between `second` and the dtb, and its offset is an
    # absolute file offset in the header. Growing the ramdisk would move it, so
    # refuse rather than emit an image with a dangling dtbo offset.
    if recovery_dtbo_size:
        sys.exit(f"stock has a {recovery_dtbo_size}-byte recovery dtbo; "
                 "its absolute offset would need shifting, which this tool "
                 "does not do")

    if not ramdisk:
        sys.exit("ramdisk is empty")

    stock_kernel_off = page_size
    stock_ramdisk_off = stock_kernel_off + align(kernel_size, page_size)
    stock_second_off = stock_ramdisk_off + align(ramdisk_size, page_size)
    stock_tail_off = stock_second_off + align(second_size, page_size)

    kernel = stock[stock_kernel_off:stock_kernel_off + kernel_size]
    second = stock[stock_second_off:stock_second_off + second_size]
    tail = stock[stock_tail_off:]       # MTK dtb wrapper + FDT + slack, verbatim

    if len(kernel) != kernel_size:
        sys.exit("kernel truncated in stock image; refusing to repack")
    if not tail.startswith(b"\xd7\xb7\xab\x1e"):
        print("warning: trailing block does not start with the MTK dtb wrapper "
              f"({tail[:8].hex()})")

    header = bytearray(stock[:HEADER_SIZE_V2])
    struct.pack_into("<I", header, 16, len(ramdisk))

    # The SHA-1 id covers kernel + ramdisk + second, each zero-padded to a page
    # boundary. Getting this wrong is what makes a bootloader reject an image.
    h = hashlib.sha1()
    h.update(kernel.ljust(align(len(kernel), page_size), b"\0"))
    h.update(ramdisk.ljust(align(len(ramdisk), page_size), b"\0"))
    h.update(second.ljust(align(second_size, page_size), b"\0"))
    digest = h.digest()
    header[576:608] = digest.ljust(32, b"\0")

    out = bytearray()
    out += bytes(header).ljust(page_size, b"\0")
    out += kernel.ljust(align(len(kernel), page_size), b"\0")
    out += ramdisk.ljust(align(len(ramdisk), page_size), b"\0")
    out += second.ljust(align(second_size, page_size), b"\0")
    out += tail

    if len(out) < PARTITION_SIZE:
        out += b"\0" * (PARTITION_SIZE - len(out))

    open(args.out, "wb").write(out)

    print(f"stock            {args.stock}")
    print(f"  kernel         {kernel_size:,} (verbatim)")
    print(f"  ramdisk        {ramdisk_size:,} -> {len(ramdisk):,} "
          f"({len(ramdisk) - ramdisk_size:+,})")
    print(f"  dtb            {dtb_size:,} in {len(tail):,} trailing (verbatim)")
    print(f"  id             {digest.hex()}")
    print(f"wrote            {args.out}  ({len(out):,} bytes)")

    if len(out) != PARTITION_SIZE:
        print(f"WARNING: image is not the {PARTITION_SIZE:,}-byte partition size")


if __name__ == "__main__":
    main()
