"""Print the device-tree node that the hinge driver binds to, and the sysfs path
that follows from it.

`lid_shut()` in os/src/main.rs reads a fixed list of candidate paths, and the
first candidate assumes the DT node is named `hall`. That is worth verifying
rather than assuming: for a DT-created platform device the sysfs name comes from
the node name *with its unit address*, not from the driver's own `.name`, so a
node called `hall@5` would surface as `hall@5` and every candidate path would
miss. That failure looks exactly like "the lid still does nothing".
"""

import glob
import os
import subprocess
import sys
import tempfile

os.chdir(os.path.dirname(os.path.abspath(__file__)) + os.sep + "..")


def find_fdt(img):
    return img.find(b"\xd0\x0d\xfe\xed")


def main():
    img_path = sys.argv[1] if len(sys.argv) > 1 else "build/boot_A.v6.img"
    img = open(img_path, "rb").read()
    at = find_fdt(img)
    if at < 0:
        raise SystemExit("no FDT magic in " + img_path)

    # The DT is big-endian; slice generously, dtc stops at its own total size.
    blob = img[at:]
    total = int.from_bytes(blob[4:8], "big")
    blob = blob[:total]

    with tempfile.NamedTemporaryFile(suffix=".dtb", delete=False) as f:
        f.write(blob)
        dtb = f.name

    try:
        out = subprocess.run(["dtc", "-I", "dtb", "-O", "dts", "-q", dtb],
                             capture_output=True, text=True).stdout
    except FileNotFoundError:
        raise SystemExit("dtc not installed")

    # Show the node containing the hall compatible and the properties that
    # affect the driver's probe (pinctrl states, pin numbers).
    lines = out.splitlines()
    hits = [i for i, l in enumerate(lines) if "mediatek,mhall" in l]
    if not hits:
        print("no node with compatible 'mediatek,mhall'")
        return
    for h in hits:
        start = h
        while start > 0 and "{" not in lines[start]:
            start -= 1
        # print the node header plus a small window
        for l in lines[max(0, start - 1):h + 12]:
            print(l)


if __name__ == "__main__":
    main()
