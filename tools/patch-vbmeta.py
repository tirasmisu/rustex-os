#!/usr/bin/env python3
"""Clear AVB verification on vbmeta_a by setting the header flags.

Why this is enough (and needs no key): libavb reads `flags` *before* verifying
the signature, and this tree's avb_slot_verify.c:876 short-circuits on

    vbmeta_header.flags & AVB_VBMETA_IMAGE_FLAGS_VERIFICATION_DISABLED

into load_requested_partitions() - it skips hashing but still populates
slot_data. That is exactly what LK's boot_post_processing() needs in order to
call load_bootinfo_bootimg() and set hdr_loaded.

Setting both bits (3) mirrors `fastboot --disable-verity --disable-verification`.
Descriptors are left untouched, so nothing else about the image changes.

Usage:
    python tools/patch-vbmeta.py --in <vbmeta_a.live.bin> --out build/vbmeta_a.noverity.img
"""
import argparse
import struct
import sys

FLAGS_OFF = 120          # AvbVBMetaImageHeader.flags, big-endian
F_HASHTREE_DISABLED = 1
F_VERIFICATION_DISABLED = 2


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--in", dest="src", required=True)
    ap.add_argument("--out", dest="dst", required=True)
    args = ap.parse_args()

    d = bytearray(open(args.src, "rb").read())
    if d[:4] != b"AVB0":
        sys.exit(f"not a vbmeta image: {bytes(d[:4])!r}")

    before = struct.unpack_from(">I", d, FLAGS_OFF)[0]
    after = before | F_HASHTREE_DISABLED | F_VERIFICATION_DISABLED
    struct.pack_into(">I", d, FLAGS_OFF, after)

    print(f"in        : {args.src} ({len(d):,} bytes)")
    print(f"flags     : {before:#x} -> {after:#x}")
    print(f"            hashtree_disabled={bool(after & 1)} "
          f"verification_disabled={bool(after & 2)}")

    open(args.dst, "wb").write(d)

    # Re-read and confirm, so a bad write cannot go unnoticed.
    chk = open(args.dst, "rb").read()
    got = struct.unpack_from(">I", chk, FLAGS_OFF)[0]
    assert got == after, f"post-write flags mismatch: {got:#x}"
    assert chk[:4] == b"AVB0"
    diff = sum(1 for a, b in zip(d, open(args.src, "rb").read()) if a != b)
    print(f"wrote     : {args.dst}")
    print(f"changed   : {diff} byte(s) total")


if __name__ == "__main__":
    main()
