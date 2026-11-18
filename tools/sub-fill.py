#!/usr/bin/env python3
"""Draw a test frame on the outer (lid) display via /dev/vortex_subfb.

The panel driver shipped, so geometry can be probed from userspace: build a
128x128 RGB565 frame whose layout answers one question at a time, push it, and
write it to the character device (a full 32768 bytes is one frame; the driver
also accepts the frame in chunks across several writes).

Patterns:
  corners  four 16x16 corner blocks in distinct colours + 1px border.
           Tells us orientation, mirroring and where our window actually lands.
  ruler    alternating 4px columns, numbered pattern by colour, plus border.
  solid    one colour (name or 0xRRGGBB).
  bars     the red/green/blue thirds used at driver init.

Usage:
  python tools/sub-fill.py corners
  python tools/sub-fill.py solid 0x00ff00
  python tools/sub-fill.py --no-adb ruler        # just write build/subframe.bin
"""
import argparse
import struct
import subprocess
import sys

W, H = 128, 128

PALETTE = {
    "black": (0, 0, 0),
    "white": (255, 255, 255),
    "red": (255, 0, 0),
    "green": (0, 255, 0),
    "blue": (0, 0, 255),
    "yellow": (255, 255, 0),
    "cyan": (0, 255, 255),
    "magenta": (255, 0, 255),
    "grey": (128, 128, 128),
}


def rgb565(r, g, b):
    return ((r & 0xF8) << 8) | ((g & 0xFC) << 3) | (b >> 3)


def blank(color=(0, 0, 0)):
    return [[color] * W for _ in range(H)]


def rect(px, x0, y0, x1, y1, color):
    for y in range(max(0, y0), min(H, y1 + 1)):
        row = px[y]
        for x in range(max(0, x0), min(W, x1 + 1)):
            row[x] = color


def pat_corners():
    px = blank(PALETTE["grey"])
    # 1px border: proves the exact extent of what we wrote.
    rect(px, 0, 0, W - 1, 0, PALETTE["white"])
    rect(px, 0, H - 1, W - 1, H - 1, PALETTE["white"])
    rect(px, 0, 0, 0, H - 1, PALETTE["white"])
    rect(px, W - 1, 0, W - 1, H - 1, PALETTE["white"])
    # Corner blocks, 24px so they are unmissable on a 1.2" panel.
    rect(px, 1, 1, 24, 24, PALETTE["white"])
    rect(px, W - 25, 1, W - 2, 24, PALETTE["red"])
    rect(px, 1, H - 25, 24, H - 2, PALETTE["green"])
    rect(px, W - 25, H - 25, W - 2, H - 2, PALETTE["blue"])
    return px


def pat_ruler():
    px = blank()
    colors = [PALETTE["red"], PALETTE["green"], PALETTE["blue"],
              PALETTE["yellow"], PALETTE["cyan"], PALETTE["magenta"]]
    for x in range(W):
        c = colors[(x // 4) % len(colors)]
        rect(px, x, 0, x, H - 1, c)
    rect(px, 0, 0, W - 1, 0, PALETTE["white"])
    rect(px, 0, H - 1, W - 1, H - 1, PALETTE["white"])
    rect(px, 0, 0, 0, H - 1, PALETTE["white"])
    rect(px, W - 1, 0, W - 1, H - 1, PALETTE["white"])
    return px


def pat_bars():
    px = blank()
    rect(px, 0, 0, W // 3 - 1, H - 1, PALETTE["red"])
    rect(px, W // 3, 0, 2 * W // 3 - 1, H - 1, PALETTE["green"])
    rect(px, 2 * W // 3, 0, W - 1, H - 1, PALETTE["blue"])
    return px


def pat_stripes():
    """Eight 16px stripes, no border: counting them measures the visible width.

    Colours are chosen to be distinguishable on a tiny TN panel and to survive a
    180 degree flip unambiguously (white first, black last).
    """
    colors = [PALETTE["white"], PALETTE["red"], PALETTE["green"],
              PALETTE["blue"], PALETTE["yellow"], PALETTE["cyan"],
              PALETTE["magenta"], PALETTE["black"]]
    step = W // len(colors)
    px = blank()
    for i, c in enumerate(colors):
        rect(px, i * step, 0, i * step + step - 1, H - 1, c)
    return px


def pat_solid(color):
    return blank(color)


def to_bytes(px):
    out = bytearray()
    for row in px:
        for (r, g, b) in row:
            out += struct.pack(">H", rgb565(r, g, b))
    return bytes(out)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("pattern",
                    choices=["corners", "ruler", "stripes", "solid", "bars"])
    ap.add_argument("color", nargs="?", default="white")
    ap.add_argument("--no-adb", action="store_true",
                    help="only write build/subframe.bin")
    ap.add_argument("--out", default="build/subframe.bin")
    args = ap.parse_args()

    if args.pattern == "corners":
        px = pat_corners()
    elif args.pattern == "ruler":
        px = pat_ruler()
    elif args.pattern == "bars":
        px = pat_bars()
    elif args.pattern == "stripes":
        px = pat_stripes()
    else:
        c = PALETTE.get(args.color)
        if c is None:
            v = int(args.color, 0)
            c = ((v >> 16) & 0xFF, (v >> 8) & 0xFF, v & 0xFF)
        px = pat_solid(c)

    data = to_bytes(px)
    assert len(data) == W * H * 2, len(data)
    open(args.out, "wb").write(data)
    print("%s: %s, %d bytes" % (args.out, args.pattern, len(data)))

    if args.no_adb:
        return

    subprocess.run(["adb", "push", args.out, "/data/local/tmp/subframe.bin"],
                   check=True, stdout=subprocess.DEVNULL)
    # The driver takes one 24576-byte write per frame, so cat (which writes in
    # 4 KB chunks) is not usable; dd issues a single block-sized write.
    r = subprocess.run(["adb", "shell",
                        "dd if=/data/local/tmp/subframe.bin "
                        "of=/dev/vortex_subfb bs=%d count=1" % (W * H * 2)],
                       capture_output=True, text=True)
    if r.returncode != 0:
        sys.exit("write failed: %s%s" % (r.stdout, r.stderr))
    print("displayed")


if __name__ == "__main__":
    main()
