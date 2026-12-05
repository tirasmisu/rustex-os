#!/usr/bin/env python3
"""Compare the stock boot image's first page against our repack, byte by byte.

The Android header is 1660 bytes inside a 2048-byte page, so 388 bytes of the
first page belong to *MediaTek*, not to Android. LK reads a second header from
that area (`BOOTIMG_HDR_SZ`). If the repacker zeroes it, the image is still a
valid Android image but LK can no longer load boot info.
"""
import sys

stock = open(sys.argv[1] if len(sys.argv) > 1 else r"device-dump\boot_a.live.bin",
             "rb").read()
new = open(sys.argv[2] if len(sys.argv) > 2 else r"build\boot_a.nodbi.img",
           "rb").read()

HDR = 1660
PAGE = 2048

print(f"stock {len(stock):,}   new {len(new):,}\n")

diff = [(i, stock[i], new[i]) for i in range(PAGE) if stock[i] != new[i]]
print(f"differing bytes in first page: {len(diff)}")
for i, a, b in diff[:40]:
    region = "ANDROID hdr" if i < HDR else "MTK area (after header)"
    print(f"  {i:#06x}  stock {a:#04x} -> new {b:#04x}   {region}")
if len(diff) > 40:
    print(f"  ... {len(diff) - 40} more")

print("\n--- stock bytes 1660..2048 (MTK area) ---")
mtk = stock[HDR:PAGE]
for row in range(0, len(mtk), 32):
    chunk = mtk[row:row + 32]
    hexs = " ".join(f"{b:02x}" for b in chunk)
    print(f"  {HDR + row:#06x}  {hexs}")

nz = sum(1 for b in mtk if b)
print(f"\nnonzero bytes in MTK area: {nz}/{len(mtk)}")

print("\n--- our bytes 1660..2048 ---")
mtk2 = new[HDR:PAGE]
for row in range(0, len(mtk2), 32):
    chunk = mtk2[row:row + 32]
    hexs = " ".join(f"{b:02x}" for b in chunk)
    print(f"  {HDR + row:#06x}  {hexs}")
print(f"nonzero bytes: {sum(1 for b in mtk2 if b)}/{len(mtk2)}")
