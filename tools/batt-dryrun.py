"""Dry-run the new gauge on the running phone, without flashing.

Reads the same five attributes `init` reads, runs the same integer model as
`fuel_step()` in init.rs, writes the answer to `UI_SOC` the way `init` will, and
then reads `capacity` back to prove the UI would display it.
"""
import sys

sys.path.insert(0, "tools")
import vxcmd  # noqa: E402

SOC_ONE = 1_000_000
OCV = [
    (3400, 0), (3440, 10), (3600, 12), (3650, 13), (3670, 14), (3680, 17),
    (3690, 19), (3710, 22), (3740, 28), (3750, 32), (3760, 36), (3770, 41),
    (3800, 47), (3830, 53), (3870, 59), (3940, 67), (3980, 70), (4040, 73),
    (4160, 83), (4350, 97), (4380, 100),
]
BASE = "/sys/bus/platform/drivers/battery/battery"


def ocv_soc(mv):
    if mv <= OCV[0][0]:
        return OCV[0][1]
    if mv >= OCV[-1][0]:
        return OCV[-1][1]
    for (v0, s0), (v1, s1) in zip(OCV, OCV[1:]):
        if mv <= v1:
            if v1 == v0:
                return s1
            return s0 + (s1 - s0) * (mv - v0) // (v1 - v0)
    return OCV[-1][1]


def num(s, path):
    out = vxcmd.run(s, f"cat {path}", quiet=0.7, total=12).strip()
    tok = out.split()[0] if out.split() else ""
    try:
        return int(tok)
    except ValueError:
        return None


s = vxcmd.open_port()
try:
    uv = num(s, "/sys/class/power_supply/battery/voltage_now")
    ua = num(s, "/sys/class/power_supply/battery/current_now")
    full_i = num(s, "/sys/class/power_supply/battery/charge_full")
    status = vxcmd.run(s, "cat /sys/class/power_supply/battery/status",
                       quiet=0.7, total=12).strip().splitlines()[0]
    print(f"live: voltage={uv} uV ({uv // 1000} mV)  current={ua} uA  "
          f"charge_full={full_i} uAh  status={status}")

    pct = ocv_soc(uv // 1000)
    print(f"computed state of charge: {pct}%")
    print(f"  (a rested pack at {uv // 1000} mV holds {ocv_soc(uv // 1000)}%)")

    vxcmd.run(s, f"w {BASE}/UI_SOC {pct}", quiet=0.8, total=12)
    cap = vxcmd.run(s, "cat /sys/class/power_supply/battery/capacity",
                    quiet=0.8, total=12).strip()
    print(f"capacity after publishing: {cap}   <- what the UI would show")
finally:
    s.close()
