"""Print the MTK GPIO controller's register base from a packed boot image.

Needed by `lid_gpio()` in os/src/main.rs, which reads the hinge pin out of
/dev/mem: MT6739 puts one 32-bit input register per bank of 32 pins at
DI (0x200) plus bank * 0x10, so gpio 5 lives at bit 5 of `base + 0x200`.
"""

import subprocess
import sys
import tempfile

IMG = sys.argv[1] if len(sys.argv) > 1 else "build/boot_A.v6.img"

img = open(IMG, "rb").read()
at = img.find(b"\xd0\x0d\xfe\xed")
if at < 0:
    raise SystemExit("no FDT in " + IMG)
blob = img[at:]
blob = blob[:int.from_bytes(blob[4:8], "big")]

with tempfile.NamedTemporaryFile(suffix=".dtb", delete=False) as f:
    f.write(blob)
    dtb = f.name

dts = subprocess.run(["dtc", "-I", "dtb", "-O", "dts", "-q", dtb],
                     capture_output=True, text=True).stdout
lines = dts.splitlines()

for i, line in enumerate(lines):
    if 'mediatek,gpio"' in line:
        lo = max(0, i - 1)
        hi = min(len(lines), i + 8)
        for j in range(lo, hi):
            print(f"{j + 1:5d}  {lines[j]}")
        print("---")
