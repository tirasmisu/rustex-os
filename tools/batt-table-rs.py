"""Emit a Rust OCV table from the phone's own DTB battery profile.

Source is `battery0_profile_t2` (the room-temperature zone). The vendor stores
100 triplets <charge, mV, resistance> running full -> empty; the driver computes
percentage = charge * 10000 / qmax, so SoC = 100 - charge/100.

Two things have to be repaired before this is usable:

  * the bottom of the table is flat, several entries sharing one voltage, which
    would make a linear interpolation divide by zero. Identical voltages are
    collapsed to a single point at the lowest SoC.

  * 100 points is more than the curve needs. Points are dropped only while the
    resulting straight line stays within `TOL` points of the full table, so the
    table shrinks without changing the answer the user sees.
"""
import re
import sys

TOL = 0.25

board = sys.argv[1] if len(sys.argv) > 1 else "/tmp/bd/b.dts"
text = open(board, encoding="utf-8", errors="replace").read()

m = re.search(r"battery0_profile_t2 = <([^>]*)>;", text)
if not m:
    sys.exit("battery0_profile_t2 not found")

vals = [int(v, 0) for v in m.group(1).split()]
raw = []
for i in range(0, len(vals) - 2, 3):
    charge, mv = vals[i], vals[i + 1]
    raw.append((mv / 10.0, 100.0 - charge / 100.0))

# Collapse repeated voltages, keeping the lowest SoC seen there, then sort
# ascending by voltage so the lookup walks forwards.
by_mv = {}
for mv, soc in raw:
    by_mv[mv] = min(soc, by_mv.get(mv, 100.0))
pts = sorted(by_mv.items())


def interp(seq, mv):
    if mv <= seq[0][0]:
        return seq[0][1]
    if mv >= seq[-1][0]:
        return seq[-1][1]
    for (v0, s0), (v1, s1) in zip(seq, seq[1:]):
        if v0 <= mv <= v1:
            if v1 == v0:
                return s0
            return s0 + (s1 - s0) * (mv - v0) / (v1 - v0)
    return seq[-1][1]


# Greedy thinning: from the last kept point, extend as far as possible while
# every skipped point is still within TOL of the straight line over the gap.
kept = [pts[0]]
i = 0
while i < len(pts) - 1:
    j = i + 1
    while j + 1 < len(pts):
        v0, s0 = pts[i]
        v1, s1 = pts[j + 1]
        ok = True
        for k in range(i + 1, j + 1):
            if v1 == v0:
                pred = s0
            else:
                pred = s0 + (s1 - s0) * (pts[k][0] - v0) / (v1 - v0)
            if abs(pred - pts[k][1]) > TOL:
                ok = False
                break
        if not ok:
            break
        j += 1
    kept.append(pts[j])
    i = j

rows = [(int(round(mv / 10.0) * 10), int(round(soc))) for mv, soc in kept]
# Rounding back to 10 mV nibbles can re-create a duplicate; drop any that appear.
final = []
for mv, soc in rows:
    if final and final[-1][0] == mv:
        continue
    final.append((mv, soc))

print("// source: battery0_profile_t2, %d raw points, %.1f mV empty -> %.1f mV full"
      % (len(pts), pts[0][0], pts[-1][0]))
print("// kept %d points, worst error %.2f points against the full table"
      % (len(final), max(abs(interp(final, mv) - interp(pts, mv))
                         for mv in range(3300, 4401, 5))))

print("const OCV: [(i32, i32); %d] = [" % len(final))
line = "    "
for mv, soc in final:
    piece = "(%d, %d), " % (mv, soc)
    if len(line) + len(piece) > 76:
        print(line.rstrip())
        line = "    "
    line += piece
print(line.rstrip())
print("];")
