#!/usr/bin/env python3
"""Patch device-tree properties in an MTK boot image, in place.

Why this exists: every charging limit on this phone is a device-tree property,
and the boot image carries the DTB (MTK wraps it in a 64-byte header, then the
FDT follows). The `/charger` node is the one that decides whether the phone
collapses the input rail on a weak adapter.

Wire format notes:
  * property values are inline in the FDT struct block, so overwriting a 4-byte
    cell needs no offset fixups as long as the length does not change;
  * the boot header `id` (SHA-1) covers kernel + ramdisk + second only, not the
    DTB, so a DTB-only patch leaves it untouched and still valid.

Usage:
    python tools/patch-dtb-prop.py --image build/boot_a.stable.pad2.img \\
        --set ac_charger_input_current=700000 \\
        --set ac_charger_current=700000 \\
        --out build/boot_a.charge.img
    python tools/patch-dtb-prop.py --image build/boot_a.stable.pad2.img --dump
"""
import argparse
import struct
import sys

FDT_MAGIC = b"\xd0\x0d\xfe\xed"
BOOT_MAGIC = b"ANDROID!"

FDT_BEGIN_NODE = 1
FDT_END_NODE = 2
FDT_PROP = 3
FDT_NOP = 4
FDT_END = 9


def align(n, p):
    return (n + p - 1) // p * p


def boot_dtb_range(d):
    """Return (offset, length) of the DTB blob inside a v2 boot image."""
    (kernel_size, _ka, ramdisk_size, _ra,
     second_size, _sa, _ta, page_size,
     header_version, _os) = struct.unpack_from("<10I", d, 8)
    if header_version != 2:
        sys.exit(f"only header v2 handled, this is v{header_version}")
    dtb_size, = struct.unpack_from("<I", d, 1648)
    if dtb_size == 0:
        sys.exit("boot image declares no DTB")
    off = page_size
    off += align(kernel_size, page_size)
    off += align(ramdisk_size, page_size)
    off += align(second_size, page_size)
    return off, dtb_size


def fdt_start(d, off, length):
    """Skip the MTK wrapper and return the absolute FDT offset."""
    blob = d[off:off + length]
    i = blob.find(FDT_MAGIC)
    if i < 0:
        sys.exit("no FDT magic inside the DTB blob")
    return off + i


def walk(d, base):
    """Yield (path, name, data_abs_offset, length) for every property.

    FDT offsets are relative to the FDT header, which sits `base` bytes into the
    image; everything is translated to absolute image offsets here.
    """
    totalsize, off_struct, off_strings = struct.unpack_from(">3I", d, base + 4)
    pos = base + off_struct
    strings = base + off_strings
    path = []
    while True:
        (token,) = struct.unpack_from(">I", d, pos)
        pos += 4
        if token == FDT_BEGIN_NODE:
            end = d.index(b"\0", pos)
            name = bytes(d[pos:end]).decode("ascii", "replace")
            pos = base + align(end + 1 - base, 4)
            path.append(name)
        elif token == FDT_END_NODE:
            if path:
                path.pop()
        elif token == FDT_PROP:
            length, nameoff = struct.unpack_from(">2I", d, pos)
            pos += 8
            nend = d.index(b"\0", strings + nameoff)
            pname = bytes(d[strings + nameoff:nend]).decode("ascii", "replace")
            yield "/" + "/".join(p for p in path if p), pname, pos, length
            pos = base + align(pos + length - base, 4)
        elif token == FDT_NOP:
            continue
        elif token == FDT_END:
            return
        else:
            sys.exit(f"bad FDT token {token:#x} at {pos - 4:#x}")


def fmt4(v):
    return f"{v} ({v:#010x})"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--image", required=True)
    ap.add_argument("--set", action="append", default=[],
                    metavar="PROP=VALUE", help="patch a u32 property of /charger")
    ap.add_argument("--node", default="/charger")
    ap.add_argument("--out")
    ap.add_argument("--dump", action="store_true", help="print current values")
    args = ap.parse_args()

    d = bytearray(open(args.image, "rb").read())
    if bytes(d[:8]) != BOOT_MAGIC:
        sys.exit(f"not a boot image: {bytes(d[:8])!r}")

    off, length = boot_dtb_range(d)
    f = fdt_start(d, off, length)
    print(f"image    {args.image}")
    print(f"dtb      {length:,} bytes at {off:#x} (mtk wrapper "
          f"{f - off} bytes), fdt at {f:#x}")

    props = {}
    for path, name, poff, plen in walk(d, f):
        if path == args.node:
            props[name] = (poff, plen)

    if not props:
        sys.exit(f"node {args.node} not found in the DTB")

    wanted = {}
    for spec in args.set:
        if "=" not in spec:
            sys.exit(f"--set needs PROP=VALUE, got {spec!r}")
        k, v = spec.split("=", 1)
        wanted[k.strip()] = int(v, 0)

    if args.dump or not wanted:
        print(f"\n{args.node}:")
        for name in sorted(props):
            poff, plen = props[name]
            raw = bytes(d[poff:poff + plen])
            if plen == 4:
                (val,) = struct.unpack_from(">I", raw)
                print(f"  {name:36} {fmt4(val)}")
            else:
                print(f"  {name:36} {raw.hex()}")
        if not wanted:
            return 0

    print()
    for name, newval in wanted.items():
        if name not in props:
            sys.exit(f"{args.node}/{name} does not exist in this DTB")
        poff, plen = props[name]
        if plen != 4:
            sys.exit(f"{name} is {plen} bytes, expected a u32")
        (oldval,) = struct.unpack_from(">I", d, poff)
        if newval > 0xFFFFFFFF:
            sys.exit(f"{name}: {newval} does not fit in u32")
        struct.pack_into(">I", d, poff, newval)
        print(f"  {name:36} {fmt4(oldval)} -> {fmt4(newval)}")

    # Read back through the parser: proves the patch landed in the live struct
    # block and not on a stale copy of the blob.
    check = {}
    for path, name, poff, plen in walk(bytes(d), f):
        if path == args.node and name in wanted:
            (val,) = struct.unpack_from(">I", d, poff)
            check[name] = val
    for name, newval in wanted.items():
        if check.get(name) != newval:
            sys.exit(f"read-back failed for {name}: {check.get(name)}")

    out = args.out or args.image.replace(".img", ".patched.img")
    open(out, "wb").write(d)
    print(f"\nwrote    {out}  ({len(d):,} bytes, unchanged size)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
