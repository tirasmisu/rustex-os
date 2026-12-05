#!/usr/bin/env python3
"""Print a PNG from `--shot` as a text map.

The agent cannot see pictures, so this turns one into something it can read:
a luminance grid, 2 screen pixels wide by 4 tall per character, plus a list of
the dominant colours. Use it to check that text landed where it should and
that a highlight is actually brighter or differently coloured than its
neighbours.

    python tools/shot-stats.py shots/home.png
    python tools/shot-stats.py shots/home.png --color     # ANSI truecolour
"""

from __future__ import annotations

import sys
from collections import Counter

from PIL import Image

RAMP = " .:-=+*#%@"


def main() -> int:
    if len(sys.argv) < 2:
        print(__doc__)
        return 2
    path = sys.argv[1]
    ansi = "--color" in sys.argv
    im = Image.open(path).convert("RGB")
    w, h = im.size
    px = im.load()

    cw, ch = 2, 4
    if "--fit" in sys.argv:
        # Roughly 120 columns, aspect-corrected for a terminal cell.
        cw = max(1, w // 120)
        ch = cw * 2
    cols, rows = w // cw, h // ch
    print(f"{path}  {w}x{h}  grid {cols}x{rows}")

    for ry in range(rows):
        line = []
        for rx in range(cols):
            r = g = b = n = 0
            for y in range(ry * ch, min(ry * ch + ch, h)):
                for x in range(rx * cw, min(rx * cw + cw, w)):
                    pr, pg, pb = px[x, y]
                    r += pr
                    g += pg
                    b += pb
                    n += 1
            r //= n
            g //= n
            b //= n
            lum = (r * 30 + g * 59 + b * 11) // 100
            if ansi:
                line.append(f"\x1b[48;2;{r};{g};{b}m ")
            else:
                line.append(RAMP[min(len(RAMP) - 1, lum * len(RAMP) // 256)])
        if ansi:
            line.append("\x1b[0m")
        print("".join(line))

    data = list(im.getdata())
    print("\ndominant colours:")
    for colour, count in Counter(data).most_common(10):
        print(f"  #{colour[0]:02X}{colour[1]:02X}{colour[2]:02X}  {count:6d}")

    if "--rows" in sys.argv:
        print("\nrow brightness (x4 screen pixels):")
        for ry in range(rows):
            tot = 0
            for x in range(4, w - 4, 3):
                for y in range(ry * ch, min(ry * ch + ch, h)):
                    pr, pg, pb = px[x, y]
                    tot += (pr * 30 + pg * 59 + pb * 11) // 100
            print(f"  y={ry * ch:3d}  {tot // ((w - 8) // 3 * ch):3d}")

    return 0


if __name__ == "__main__":
    sys.exit(main())
