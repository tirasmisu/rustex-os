"""Compare the /hall device-tree node across boot images.

`vortex_lid` needs three things from the DT to probe at all:

    hall { compatible = "mediatek,mhall";
           pinctrl-names = "default", "lid_cfg";
           pinctrl-1 = <&...>; }        <- the "lid_cfg" state
    ...and that state's pins_cmd_dat child must carry `pinmux`.

The node in the DTB we last flashed has only `compatible` and `phandle`, so the
driver would bail in probe with "no pinctrl-1 state". Since the hinge was at one
point measured working, some earlier image must carry the patched node; this
script finds which, so we patch the DT we ship instead of guessing.
"""

import glob
import os
import subprocess
import sys
import tempfile

os.chdir(os.path.dirname(os.path.abspath(__file__)) + os.sep + "..")


def dtb_of(path):
    img = open(path, "rb").read()
    at = img.find(b"\xd0\x0d\xfe\xed")
    if at < 0:
        return None
    blob = img[at:]
    total = int.from_bytes(blob[4:8], "big")
    return blob[:total]


def hall_node(blob):
    """Return the lines of the `hall { ... }` node from dtc output."""
    with tempfile.NamedTemporaryFile(suffix=".dtb", delete=False) as f:
        f.write(blob)
        dtb = f.name
    out = subprocess.run(["dtc", "-I", "dtb", "-O", "dts", "-q", dtb],
                         capture_output=True, text=True).stdout
    lines = out.splitlines()
    for i, l in enumerate(lines):
        if l.strip().startswith("hall {"):
            body = []
            for j in range(i, min(len(lines), i + 20)):
                body.append(lines[j])
                if lines[j].strip() == "};":
                    break
            return body
    return None


def main():
    paths = sys.argv[1:] or sorted(glob.glob("build/boot_*.img"))
    for p in paths:
        blob = dtb_of(p)
        if not blob:
            print(f"{p}: no FDT")
            continue
        node = hall_node(blob)
        if not node:
            print(f"{p}: no `hall` node")
            continue
        has_pin = "pinctrl" in "".join(node)
        print(f"{p}: {'PATCHED' if has_pin else 'stock'} "
              f"({len(node)} lines)")
        if has_pin:
            for l in node:
                print("   ", l)


if __name__ == "__main__":
    main()
