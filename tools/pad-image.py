#!/usr/bin/env python3
"""Zero-pad a boot image up to a partition's exact size.

The device's flash-part.ps1 refuses size mismatches, and an image smaller than
its partition is normal: the kernel we link can be a few tens of KB smaller than
the vendor's. Boot parsers read lengths from the header, so trailing zeros are
never interpreted; padding only satisfies the "whole partition" write check.

Usage:
    python tools/pad-image.py <in.img> <out.img> <partition-bytes>

If the image is already exactly the target size it is copied unchanged; a
larger image is an error, since that means the partition is genuinely too small.
"""
import shutil
import sys


def main():
    if len(sys.argv) != 4:
        sys.exit(__doc__.strip())
    src, dst, target = sys.argv[1], sys.argv[2], int(sys.argv[3], 0)
    data = open(src, "rb").read()

    if len(data) > target:
        sys.exit("image is %d bytes, larger than the %d-byte partition"
                 % (len(data), target))

    if len(data) == target:
        shutil.copyfile(src, dst)
        print("%s: already %d bytes" % (dst, target))
        return

    with open(dst, "wb") as f:
        f.write(data)
        f.write(b"\0" * (target - len(data)))
    print("%s: %d -> %d bytes (padded %d)"
          % (dst, len(data), target, target - len(data)))


if __name__ == "__main__":
    main()
