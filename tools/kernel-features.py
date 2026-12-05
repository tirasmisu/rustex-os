"""Compare what each kernel image actually implements.

Three features have to be present at once for this project to work, and they
were added at different times, so a kernel can easily have one and miss another:

    DBI       the ported st7789p3 DBI display engine (kernel #14)
    sub_lcm   the 128x128 outer panel driver (vortex_subfb)
    lid       the hinge hall driver (either built in or as vortex_lid.ko)

`zImage.k14` and `build/zImage` report the *same* `Linux version` string because
both come from the same dirty tree; they differ only in which patches were
applied when they were built. Version string alone cannot tell them apart, so
this looks for distinguishing symbols in the decompressed image.
"""

import glob
import lzma
import os
import zlib

os.chdir(os.path.dirname(os.path.abspath(__file__)) + os.sep + "..")

GROUPS = {
    "DBI": [b"mtkfb_dbi", b"dbi_engine", b"st7789p3"],
    "sub_lcm": [b"vortex_sub_lcm", b"vortex_subfb", b"sub_lcm"],
    "lid": [b"vortex_lid", b"hall_switch_probe"],
}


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
    return None


def main():
    print(f"{'image':26s} {'DBI':>5s} {'sub_lcm':>8s} {'lid':>5s}   size")
    for p in sorted(glob.glob("build/zImage*")):
        blob = open(p, "rb").read()
        body = blob if blob[:4] == b"\x7fELF" else decompress_any(blob)
        if not body:
            print(f"{os.path.basename(p):26s}  (not decompressed)")
            continue
        counts = []
        for needles in GROUPS.values():
            counts.append(sum(body.count(n) for n in needles))
        mark = lambda c: ("yes" if c else "--")
        print(f"{os.path.basename(p):26s} {mark(counts[0]):>5s} "
              f"{mark(counts[1]):>8s} {mark(counts[2]):>5s}   {len(blob):,}")


if __name__ == "__main__":
    main()
