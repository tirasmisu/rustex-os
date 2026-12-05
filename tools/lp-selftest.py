"""Build a synthetic `super` image and check vxsuper's metadata parse.

The LP metadata format is fiddly enough that guessing at it produces a mapping
that is plausible and wrong, which on this device means mounting garbage or
nothing at all. So test the reader against an image whose answer is known before
trusting it on the phone.

This writes the same layout Android's liblp does:

    0                reserved (zeros)
    4096             geometry (primary)
    8192             geometry (backup)
    12288            metadata slot 0, then slot 1, then both backups
    ...

and prints the extents vxsuper should report. Run vxsuper on the result (in
userspace on a PC it will fail at the dm ioctl, which is fine -- the parse lines
are what is being checked).

Usage:
    python tools/lp-selftest.py
"""

import os
import struct

GEOMETRY_MAGIC = 0x616C4467
HEADER_MAGIC = 0x414C5030
GEOMETRY_SIZE = 4096
RESERVED = 4096
MAX_SIZE = 65536
SLOTS = 2

# What we will claim the layout is, so the expected output is known up front.
PARTS = [
    # name, attributes, first_extent, num_extents
    ("system_a", 1, 0, 2),
    ("vendor_a", 1, 2, 1),
    ("product_a", 1, 3, 1),
]
# (sectors, target_type, target_data)
EXTENTS = [
    (2048, 0, 983040),
    (1024, 0, 985088),
    (421512, 0, 1310720),
    (1000, 0, 2000000),
]
BLOCK_DEV = ("super", 1048576)


def geometry():
    # magic, struct_size, checksum[32], metadata_max_size,
    # metadata_slot_count, logical_block_size  -> 52 bytes, padded to 4096
    body = struct.pack("<II", GEOMETRY_MAGIC, 52)
    body += b"\0" * 32
    body += struct.pack("<III", MAX_SIZE, SLOTS, 4096)
    assert len(body) == 52, len(body)
    return body + b"\0" * (GEOMETRY_SIZE - len(body))


def tables():
    parts = b""
    for name, attr, first, count in PARTS:
        parts += name.encode().ljust(36, b"\0")
        parts += struct.pack("<IIII", attr, first, count, 0)
    assert len(parts) == 52 * len(PARTS)

    exts = b""
    for sectors, ttype, data in EXTENTS:
        exts += struct.pack("<QIQI", sectors, ttype, data, 0)
    assert len(exts) == 24 * len(EXTENTS)

    groups = b"default".ljust(36, b"\0") + struct.pack("<IQ", 0, 0)
    assert len(groups) == 48

    blk = struct.pack("<QIIQ", 2048, 1048576, 0, 0)
    blk += BLOCK_DEV[0].encode().ljust(36, b"\0")
    blk += struct.pack("<I", 0)
    return parts, exts, groups, blk


def header(parts, exts, groups, blk):
    # Table offsets are relative to the end of the header struct.
    p_off = 0
    e_off = p_off + len(parts)
    g_off = e_off + len(exts)
    b_off = g_off + len(groups)
    tables_size = len(parts) + len(exts) + len(groups) + len(blk)

    body = struct.pack("<I", HEADER_MAGIC)
    body += struct.pack("<HHI", 10, 2, 256)   # major, minor, header_size
    body += b"\0" * 32                        # header checksum
    body += struct.pack("<I", tables_size)
    body += b"\0" * 32                        # tables checksum
    body += struct.pack("<III", p_off, len(PARTS), 52)
    body += struct.pack("<III", e_off, len(EXTENTS), 24)
    body += struct.pack("<III", g_off, 1, 48)
    body += struct.pack("<III", b_off, 1, 64)
    body += struct.pack("<I", 0)              # flags
    body += b"\0" * 124                       # reserved
    assert len(body) == 256, len(body)
    return body + parts + exts + groups + blk


def main():
    out = "build/super.selftest.img"
    os.makedirs("build", exist_ok=True)

    # Real liblp layout, not a convenient one:
    #   0                reserved zero page
    #   4096             primary geometry
    #   8192             backup geometry
    #   12288            primary slot 0..N, then all backups
    # The point of the self-test is to catch an offset mistake, so the image has
    # to be laid out the way Android's liblp lays it out -- an earlier version of
    # this generator put the geometry at 0 to match the (wrong) reader, and the
    # test passed while the phone failed with "magic 0x00000000".
    img = bytearray()
    img += b"\0" * RESERVED
    img += geometry()
    img += geometry()
    h = header(*tables())
    # Slot 0 and slot 1 both carry a copy; vxsuper scans for the first valid one.
    for _ in range(SLOTS):
        img += h
        img += b"\0" * (MAX_SIZE - len(h))
    # Backup copies.
    for _ in range(SLOTS):
        img += h
        img += b"\0" * (MAX_SIZE - len(h))

    open(out, "wb").write(img)

    print(f"wrote {out}  ({len(img):,} bytes)")
    print()
    print("expected mapping for each partition:")
    for name, attr, first, count in PARTS:
        total = sum(EXTENTS[first + i][0] for i in range(count))
        print(f"  {name}: {count} extents, {total} sectors")
        for i in range(count):
            secs, ttype, data = EXTENTS[first + i]
            kind = "linear" if ttype == 0 else "zero"
            print(f"      {secs:8d} sectors  {kind} {data}")
    print()
    print("check the reader with (dm ioctl will fail on a PC, that is expected):")
    print(f"  build/vxsuper system_a=/tmp/mnt   # or the ARM binary on-device")


if __name__ == "__main__":
    main()
