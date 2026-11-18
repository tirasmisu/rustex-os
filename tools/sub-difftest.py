#!/usr/bin/env python3
"""Measure a full-frame redraw against a small-delta redraw.

The driver diffs each frame against its shadow copy and only sends the changed
bounding box, so this proves both that the diff works and what it is worth.
The time reported is dd's own on-device timing, not the adb round trip.
"""
import re
import subprocess
import sys

from importlib.machinery import SourceFileLoader

sub = SourceFileLoader("subfill", "tools/sub-fill.py").load_module()


def push(px, label):
    data = sub.to_bytes(px)
    open("build/subframe.bin", "wb").write(data)
    subprocess.run(["adb", "push", "build/subframe.bin",
                    "/data/local/tmp/subframe.bin"],
                   check=True, stdout=subprocess.DEVNULL)
    r = subprocess.run(["adb", "shell",
                        "dd if=/data/local/tmp/subframe.bin "
                        "of=/dev/vortex_subfb bs=%d count=1" % len(data)],
                       capture_output=True, text=True)
    out = r.stdout + r.stderr
    if r.returncode:
        print(out)
        return
    m = re.search(r"copied, ([\d.]+) s", out)
    print("%-24s %6d bytes  %6s s on device"
          % (label, len(data), m.group(1) if m else "?"))


# A solid frame is guaranteed to differ from whatever is on the glass.
push(sub.pat_solid((0, 0, 0)), "full repaint (black)")
push(sub.pat_corners(), "full repaint (corners)")

# Now change only a 20x14 area.
px = sub.pat_corners()
for y in range(56, 70):
    for x in range(54, 74):
        px[y][x] = (255, 255, 255)
push(px, "20x14 delta")

# And once more with nothing changed at all.
push(px, "identical frame")
