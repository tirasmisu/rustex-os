#!/usr/bin/env python3
"""
verify-lk.py -- prove a built lk.img is what we intended, before it can brick a phone.

Checking "the build exited 0" is not evidence. What matters is the content of the
resulting image, so this asserts on the bytes:

  1. the MTK image header magic is present, so the image is something the
     preloader/bootloader will actually accept rather than raw code
  2. the Orange State scare text is gone
  3. the boot state itself was NOT changed -- the strings that carry the honest
     state to Android are still there, because faking "green" would make the
     bootloader start enforcing cryptographic verification and reject custom
     kernels
  4. optionally, size/header comparison against the stock image from the device

Usage
-----
    python3 tools/verify-lk.py <built lk.img>
    python3 tools/verify-lk.py <built lk.img> --stock <stock lk_a.bin>

Exit codes: 0 pass, 1 fail.
"""

from __future__ import annotations

import argparse
import hashlib
import struct
import sys
from pathlib import Path

# MTK images produced by scripts/mkimage start with this little-endian magic.
MTK_IMG_MAGIC = 0x58881688

# Text that must be gone: it is drawn by orange_state_warning().
FORBIDDEN = [
    b"Orange State",
    b"unlocked and can't be trusted",
    b"will boot in 5 seconds",
]

# Text that must survive. These are evidence that the boot state plumbing was
# left intact: if these disappear, the patch went too far.
REQUIRED = [
    b"verifiedbootstate",
    b"orange",
]


def parse_header(data: bytes) -> tuple[int, int, str]:
    """
    MTK image_hdr_t: uint32 magic, uint32 size, char name[32].
    `size` is the payload length that follows the header, which is what the
    preloader actually loads. Knowing it matters for flashing: the partition is
    1 MiB but the image is smaller, so anything past this point is padding.
    """
    magic, size = struct.unpack_from("<II", data, 0)
    name = data[8:40].split(b"\0", 1)[0].decode("ascii", "replace")
    return magic, size, name


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def find_all(haystack: bytes, needle: bytes) -> int:
    n = 0
    start = 0
    while True:
        i = haystack.find(needle, start)
        if i < 0:
            return n
        n += 1
        start = i + 1


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("image", type=Path)
    ap.add_argument("--stock", type=Path, default=None,
                    help="stock lk_a.bin dumped from the device, for comparison")
    args = ap.parse_args()

    img = args.image
    if not img.is_file():
        print(f"error: no such file: {img}")
        return 1

    data = img.read_bytes()
    failures = 0

    print(f"image     {img}")
    print(f"size      {len(data)} bytes ({len(data)/1024:.1f} KiB)")
    print(f"sha256    {sha256(data)}")

    # --- header -----------------------------------------------------------
    if len(data) < 512:
        print("FAIL: image is too small to hold a header")
        return 1
    magic, payload, iname = parse_header(data)
    if magic == MTK_IMG_MAGIC:
        print(f"header    0x{magic:08x} (MTK image magic) OK")
        print(f"name      {iname!r}")
        print(f"payload   {payload} bytes "
              f"(file is {len(data)}, so {len(data) - 512 - payload} bytes of trailer)")
        if payload > len(data) - 512:
            print("FAIL: header claims a payload larger than the file contains")
            failures += 1
    else:
        print(f"FAIL: header magic is 0x{magic:08x}, expected 0x{MTK_IMG_MAGIC:08x}")
        failures += 1

    # --- forbidden text ---------------------------------------------------
    print("\nforbidden strings (must be absent):")
    for pat in FORBIDDEN:
        n = find_all(data, pat)
        if n == 0:
            print(f"  OK    {n} x {pat.decode()!r}")
        else:
            print(f"  FAIL  {n} x {pat.decode()!r}")
            failures += 1

    # --- required text ----------------------------------------------------
    print("\nrequired strings (must survive):")
    for pat in REQUIRED:
        n = find_all(data, pat)
        if n > 0:
            print(f"  OK    {n} x {pat.decode()!r}")
        else:
            print(f"  FAIL  {n} x {pat.decode()!r} -- boot state plumbing was removed")
            failures += 1

    # --- optional stock comparison ---------------------------------------
    if args.stock:
        stock = args.stock
        if not stock.is_file():
            print(f"\nFAIL: --stock not found: {stock}")
            failures += 1
        else:
            s = stock.read_bytes()
            print(f"\nstock     {stock}")
            print(f"size      {len(s)} bytes")
            print(f"sha256    {sha256(s)}")
            print(f"delta     {len(data) - len(s):+d} bytes "
                  f"({(len(data) / len(s)):.2f}x)")
            smagic, spayload, sname = parse_header(s)
            print(f"header    0x{smagic:08x}")
            print(f"name      {sname!r}")
            print(f"payload   {spayload} bytes")
            if smagic != magic:
                print("  note: headers differ; make sure both are lk images")
            if len(data) > len(s):
                print("  WARNING: built image is LARGER than the stock partition "
                      "content. Confirm it fits lk_a before flashing.")
            print("\nstock also contains (sanity check on the patched text):")
            for pat in FORBIDDEN:
                print(f"  {find_all(s, pat)} x {pat.decode()!r}")

    print()
    if failures:
        print(f"FAILED ({failures} check(s))")
        return 1
    print("PASS: image is header-valid, warning text removed, boot state intact")
    return 0


if __name__ == "__main__":
    sys.exit(main())
