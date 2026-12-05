import glob
import os
import re

os.chdir(os.path.dirname(os.path.abspath(__file__)) + os.sep + "..")


def strings(blob, n=5):
    out = []
    cur = bytearray()
    for b in blob:
        if 32 <= b < 127:
            cur.append(b)
            continue
        if len(cur) >= n:
            out.append(bytes(cur))
        cur = bytearray()
    if len(cur) >= n:
        out.append(bytes(cur))
    return out


for p in sorted(glob.glob("build/zImage*")):
    blob = open(p, "rb").read()
    low = b"\n".join(strings(blob)).lower()
    print(f"{os.path.basename(p):28s} vortex_lid={low.count(b'vortex_lid')}  "
          f"mhall={low.count(b'mhall')}")
