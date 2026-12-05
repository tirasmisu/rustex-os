"""Check whether a compressed kernel image carries the HALL input driver.

A first attempt at this compared `strings` of the zImages directly, which is
worthless: a zImage is compressed, so almost no source-visible string survives
and every image "lacked" the driver. `build/stock.elf` (a decompressed vmlinux)
was the only honest data point, and it *does* have `hall_switch_probe`, which is
what made the mistake obvious.

So decompress first. MTK zImages are a self-extracting stub followed by an
LZ4/gzip/xz stream; trying each magic in turn is cheaper than parsing the stub.

The point of the check: without a driver binding `mediatek,mhall`, no
`/dev/input/event*` named HALL exists, so a lid that "does not turn off" is not
a UI bug at all -- the sensor is simply not being read.

Usage:
    python tools/check-hall.py
"""

import glob
import lzma
import os
import zlib

os.chdir(os.path.dirname(os.path.abspath(__file__)) + os.sep + "..")

NEEDLES = [b"hall_switch_probe", b"close_sublcm_for_hall", b"get_hall_states",
           b"vortex_lid", b"mhall"]


def decompress_any(blob):
    """Return the first successfully decompressed stream, or None."""
    # gzip
    for off in (blob.find(b"\x1f\x8b"),):
        if off >= 0:
            try:
                return zlib.decompress(blob[off:], 16 + zlib.MAX_WBITS)
            except Exception:
                pass
    # xz
    off = blob.find(b"\xfd7zXZ\x00")
    if off >= 0:
        try:
            return lzma.decompress(blob[off:])
        except Exception:
            pass
    # lz4 legacy frame magic
    off = blob.find(b"\x02\x21\x4c\x18")
    if off >= 0:
        try:
            import lz4.frame  # type: ignore
            return lz4.frame.decompress(blob[off:])
        except Exception:
            pass
    return None


def count(hay, needle):
    return hay.count(needle)


def main():
    targets = sorted(glob.glob("build/zImage*")) + ["build/stock.elf"]
    for p in targets:
        if not os.path.exists(p):
            continue
        blob = open(p, "rb").read()
        if blob[:4] == b"\x7fELF":
            body = blob
            how = "uncompressed"
        else:
            body = decompress_any(blob)
            how = "decompressed" if body else "NOT DECOMPRESSED"
        if not body:
            print(f"{os.path.basename(p):26s} {how}")
            continue
        found = " ".join(f"{n.decode()}={count(body, n)}" for n in NEEDLES)
        print(f"{os.path.basename(p):26s} {how:13s} {found}")


if __name__ == "__main__":
    main()
