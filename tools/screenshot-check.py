#!/usr/bin/env python3
"""
screenshot-check.py -- assert that a UI screenshot contains what it should.

Vision is a poor regression test: a screenshot can look plausible and still be
the stock launcher, or a black screen, or the wrong screen. This checks concrete
pixels instead.

    python tools/screenshot-check.py shots/shell-home.png --expect home
"""

from __future__ import annotations

import argparse
import sys

try:
    from PIL import Image
except ImportError:
    sys.exit("pillow required:  python -m pip install pillow")

ACCENT = (0x4F, 0x9C, 0xF9)


def close(px, target, tol=26):
    return all(abs(a - b) <= tol for a, b in zip(px[:3], target))


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("image")
    ap.add_argument("--expect", default="home", choices=["home", "about", "any"])
    args = ap.parse_args()

    img = Image.open(args.image).convert("RGB")
    w, h = img.size
    print(f"{args.image}: {w}x{h}")

    if (w, h) != (240, 320):
        print(f"  WARN unexpected size, expected 240x320")

    px = img.load()

    # Overall darkness: this shell is a black-background design.
    sample = [px[x, y] for y in range(0, h, 8) for x in range(0, w, 8)]
    dark = sum(1 for p in sample if sum(p) < 90)
    dark_pct = dark / len(sample)
    print(f"  dark pixels: {dark_pct:.0%}")
    if dark_pct < 0.5:
        print("  FAIL background is not dark -- probably not our shell")
        return 1

    # Accent-coloured selection bar must exist on the home screen.
    accent = sum(1 for p in sample if close(p, ACCENT))
    print(f"  accent pixels: {accent}")

    # Bright text somewhere: proves something is drawn, not a blank screen.
    bright = sum(1 for p in sample if sum(p) > 350)
    print(f"  bright pixels: {bright}")

    ok = True
    if bright < 3:
        print("  FAIL no bright pixels -- screen looks blank")
        ok = False
    if args.expect == "home":
        if accent < 3:
            print("  FAIL no accent bar -- not the home screen?")
            ok = False
        else:
            print("  OK accent selection bar present")
    elif args.expect == "about":
        # The about screen is all dim monospace text: no accent, and it must
        # still put ink in the content area.
        if accent > 0:
            print("  FAIL accent present -- still showing the menu?")
            ok = False
        ink = sum(1 for y in range(40, 200) for x in range(0, w, 4)
                  if sum(px[x, y]) > 150)
        print(f"  content ink pixels: {ink}")
        if ink < 20:
            print("  FAIL no text in content area")
            ok = False
        else:
            print("  OK about text present")

    print("  PASS" if ok else "  FAIL")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
