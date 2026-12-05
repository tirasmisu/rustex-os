"""Mirror of init.rs `fuel_step` in Python, checked against a float reference.

The point is not to re-test Python; it is to confirm the integer units in the
Rust (micro-percent, microamps, milliseconds) actually produce the charge a
physicist would predict, and that nothing overflows or truncates to zero.
"""
SOC_ONE = 1_000_000
MAX_STEP_MS = 60_000
REST_UA = 20_000
OCV = [
    (3400, 0), (3440, 10), (3600, 12), (3650, 13), (3670, 14), (3680, 17),
    (3690, 19), (3710, 22), (3740, 28), (3750, 32), (3760, 36), (3770, 41),
    (3800, 47), (3830, 53), (3870, 59), (3940, 67), (3980, 70), (4040, 73),
    (4160, 83), (4350, 97), (4380, 100),
]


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


class Fuel:
    def __init__(self):
        self.soc = -1
        self.at = 0

    def step(self, uv, ua, full_uah, full, now):
        mv = uv // 1000
        ocv = ocv_soc(mv) * SOC_ONE
        fresh = self.soc < 0
        dt = now - self.at
        self.at = now
        if dt < 0:
            dt = 0
        resting = ua is None or abs(ua) < REST_UA
        if full:
            self.soc = 100 * SOC_ONE
        elif fresh or resting or dt > MAX_STEP_MS or full_uah <= 0:
            self.soc = ocv
        elif dt > 0:
            moved = (ua * dt) // 36
            d = (moved * 100 * SOC_ONE) // (100_000 * full_uah)
            self.soc = max(0, min(100 * SOC_ONE, self.soc + d))
        return (self.soc + SOC_ONE // 2) // SOC_ONE


FULL = 2_946_000  # uAh, charge_full on this phone

print("ocv_soc at live readings:")
for mv in (4139, 4200, 4000, 3850, 3750, 3600):
    print(f"   {mv} mV -> {ocv_soc(mv)}%")

f = Fuel()
# First sample: a rested-ish pack at the voltage the phone reported.
s = f.step(4_139_000, 500_000, FULL, False, 1_000)
print(f"\nfirst sample at 4139 mV, 500 mA: {s}%")

# Integrate one hour of 500 mA charging, sampled every 10 s. The voltage is
# pinned near CV so the anchor must NOT fire (current is well above rest).
start = f.soc
t = 1_000
for i in range(360):
    t += 10_000
    f.step(4_180_000, 500_000, FULL, False, t)
gained = (f.soc - start) / SOC_ONE
expected = 500 * 100 / 2946  # 500 mAh moved into a 2946 mAh pack, as points
print(f"one hour at 500 mA: +{gained:.2f} points, float reference {expected:.2f}")
print(f"   error {abs(gained - expected):.3f} points")

# An implausible reading must not saturate into a wrong answer.
f5 = Fuel()
f5.step(4_000_000, 500_000, FULL, False, 0)
base = f5.soc
out = f5.step(4_000_000, 3_000_000, FULL, False, 60_000)
got = (f5.soc - base) / SOC_ONE
want = 3000 * (60 / 3600) * 100 / 2946
print(f"\n3 A held for 60 s: +{got:.2f} points, expected {want:.2f}")
assert abs(got - want) < 0.05, "saturated: the intermediate overflowed"

# A 10 s step at 500 mA must not truncate to zero (the bug the micro units fix).
f2 = Fuel()
f2.step(4_000_000, 500_000, FULL, False, 0)
a = f2.soc
f2.step(4_000_000, 500_000, FULL, False, 10_000)
print(f"\n10 s at 500 mA moved {f2.soc - a} micro-percent "
      f"(= {(f2.soc - a) / SOC_ONE:.4f} points)")

# A gap longer than MAX_STEP_MS re-anchors instead of integrating.
f3 = Fuel()
f3.step(4_000_000, 900_000, FULL, False, 0)
before = f3.soc
out = f3.step(3_800_000, 900_000, FULL, False, 600_000)
print(f"\nafter a 10 min gap the estimate is {out}% "
      f"(voltage anchor, was {before / SOC_ONE:.1f}%, integration would have been wrong)")

# End of charge: status Full forces 100 whatever the integrator thought.
f4 = Fuel()
f4.step(4_000_000, 500_000, FULL, False, 0)
print(f"\nstatus Full at 4000 mV -> {f4.step(4_360_000, 0, FULL, True, 10_000)}%")
