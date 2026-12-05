"""Watch the published percentage for a couple of minutes after v134 boots.

The point is stability: with one owner writing UI_SOC, the number must move in
one direction (or hold), never alternate between two estimates.
"""
import sys
import time

sys.path.insert(0, "tools")
from serial.tools import list_ports  # noqa: E402

deadline = time.time() + 180
port = None
while time.time() < deadline:
    for p in list_ports.comports():
        if "VTXSTUB" in (p.serial_number or ""):
            port = p.device
            break
    if port:
        break
    time.sleep(2)

if not port:
    sys.exit("console never came back")

import vxcmd  # noqa: E402

vxcmd.PORT = port
print("console on", port)
s = vxcmd.open_port()


def val(node):
    out = vxcmd.run(s, f"cat /sys/class/power_supply/battery/{node}",
                    quiet=0.6, total=12).strip().splitlines()
    try:
        return int(out[0].split()[0])
    except (IndexError, ValueError):
        return None


try:
    seen = []
    for i in range(6):
        cap, uv, ua = val("capacity"), val("voltage_now"), val("current_now")
        print(f"  t={i * 25:3d}s  capacity={cap:>3}  V={uv / 1e6:.3f}  I={ua / 1000:+.0f} mA")
        seen.append(cap)
        if i < 5:
            time.sleep(25)

    flips = sum(1 for a, b in zip(seen, seen[1:]) if a is not None and b is not None
                and (b - a) * (seen[-1] - seen[0]) < 0)
    print(f"\nvalues: {seen}")
    print(f"direction reversals: {flips} (0 or 1 is fine; a steady alternation is the bug)")
finally:
    s.close()
