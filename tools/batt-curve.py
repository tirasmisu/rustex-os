"""Decode the vendor OCV tables from the phone's DTB and show what they imply.

The DTB stores them as triplets <a b c>. Reading mtk_battery_recovery.c, the
driver computes percentage = mah * 10000 / qmax, so the first field is charge in
the profile's own units and the table runs from the top of the pack downwards.
That makes SoC = 100 - field1/100.

Print SoC for a few voltages so the choice of temperature zone can be judged
against what the pack is actually doing.
"""
import re
import sys

DTS = "/tmp/battdtb/board.dts"
text = open(DTS, encoding="utf-8", errors="replace").read()


def table(name):
    m = re.search(rf"{name} = <([^>]*)>;", text)
    if not m:
        return None
    vals = [int(v, 0) for v in m.group(1).split()]
    pts = []
    for i in range(0, len(vals) - 2, 3):
        pct, mv, _r = vals[i], vals[i + 1], vals[i + 2]
        pts.append((mv / 10.0, pct / 100.0))
    return pts


def soc_at(pts, mv):
    """Interpolate SoC (= 100 - discharged%) at a terminal voltage."""
    # pts are (mv descending, discharged% ascending)
    lo, hi = pts[0], pts[-1]
    if mv >= lo[0]:
        return 100.0 - lo[1]
    if mv <= hi[0]:
        return 100.0 - hi[1]
    for (v0, d0), (v1, d1) in zip(pts, pts[1:]):
        if v1 <= mv <= v0:
            if v0 == v1:
                return 100.0 - d0
            f = (v0 - mv) / (v0 - v1)
            return 100.0 - (d0 + (d1 - d0) * f)
    return None


for z in range(4):
    pts = table(f"battery0_profile_t{z}")
    if not pts:
        print(f"t{z}: not present")
        continue
    print(f"t{z}: {len(pts)} points, {pts[0][0]:.1f} mV -> {100-pts[0][1]:.1f}%, "
          f"{pts[-1][0]:.1f} mV -> {100-pts[-1][1]:.1f}%")
    for mv in (4400, 4350, 4300, 4200, 4139, 4000, 3850, 3700, 3500, 3300):
        s = soc_at(pts, mv)
        print(f"     {mv} mV -> {s:5.1f}%")
