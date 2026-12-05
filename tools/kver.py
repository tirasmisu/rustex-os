"""Compare two zImages by their embedded `Linux version` banner.

A module only loads if its `vermagic` matches the running kernel exactly
(version string, SMP/PREEMPT flags, and -- because CONFIG_MODVERSIONS is on --
the symbol CRCs from the same build). So the first thing to establish before
building an out-of-tree module is *which* kernel a given image really is.

`zImage.k14` and the older `build/zImage` are different builds and only one of
them got the lid patch; printing the banner removes all doubt about which.

Usage:
    python tools/kver.py build/zImage.k14
"""

import gzip
import lzma
import re
import sys
import zlib

BANNER = re.compile(rb"Linux version (\d+\.\d+\.\d+[^\x00\n]{0,120})")


def decompress_any(blob):
    off = blob.find(b"\x1f\x8b")
    if off >= 0:
        try:
            return zlib.decompress(blob[off:], 16 + zlib.MAX_WBITS)
        except Exception:
            pass
    off = blob.find(b"\xfd7zXZ\x00")
    if off >= 0:
        try:
            return lzma.decompress(blob[off:])
        except Exception:
            pass
    off = blob.find(b"\x02\x21\x4c\x18")
    if off >= 0:
        try:
            import lz4.frame  # type: ignore
            return lz4.frame.decompress(blob[off:])
        except Exception:
            pass
    return None


def main():
    for path in sys.argv[1:]:
        blob = open(path, "rb").read()
        body = blob if blob[:4] == b"\x7fELF" else decompress_any(blob)
        if not body:
            print(f"{path}: could not decompress")
            continue
        m = BANNER.search(body)
        print(f"{path}:")
        print("   ", m.group(1).decode("latin1") if m else "(no banner found)")
        # The vermagic string is what insmod compares; show it separately
        # because the banner does not include the PREEMPT/SMP tail.
        i = body.find(b"vermagic=")
        if i >= 0:
            print("    vermagic:", body[i:i + 120].split(b"\x00")[0].decode("latin1"))


if __name__ == "__main__":
    main()
