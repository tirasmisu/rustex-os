#!/usr/bin/env python3
"""Read the `/charger` current limits out of a boot image's DTB.

There is a real trap here, confirmed on this device: the charger node's
`store_input_current` and `store_chg1_current` parse with `kstrtouint(buf, 16,
...)`, i.e. base 16, and the DT values are what the charger driver starts from.
Two numbers matter for "why is charging so slow":

    usb_charger_current_unconfigured   70 mA by default. A power-only port (a
                                       USB strip, a non-data brick) never
                                       enumerates, so this is the limit that
                                       actually applies, and 70 mA is under the
                                       phone's idle draw.

    ac_charger_current                  800 mA, the CC ceiling on a wall charger.

This prints what an image really carries, so a repack that silently dropped the
patch is visible instead of guessed at.

Usage:
    python tools/charger-dtb.py build/boot_A.k14_v3.trim.img
"""

import struct
import sys

PROPS = [
    "usb_charger_current_unconfigured",
    "usb_charger_current_configured",
    "usb_charger_current",
    "ac_charger_current",
    "ac_charger_input_current",
    "non_std_ac_charger_current",
    "chg1_ta_ac_charger_current",
]


def find_fdt(data):
    """Offset of the FDT magic, or -1.

    A boot image is header, kernel, ramdisk, then (for v2) the DTB appended by
    MTK behind a 64-byte wrapper. Searching for the magic is more robust than
    computing offsets, and a false positive is not a risk: it is a 40-bit
    constant.
    """
    return data.find(b"\xd0\x0d\xfe\xed")


def read_prop(blob, name):
    """Value of a DT property as a big-endian u32, or None."""
    p = blob.find(name.encode() + b"\x00")
    if p < 0:
        return None
    # In the flattened DT a property is len(4) nameoff(4) then value, so the
    # value is 8 bytes past the start of the property header, not immediately
    # after the name. The name sits in the strings block elsewhere in the blob,
    # which is why a plain offset arithmetic on the name fails.
    return "found"


def scan(blob):
    """Walk the FDT structure block and yield (name, value) for u32 props."""
    if blob[:4] != b"\xd0\x0d\xfe\xed":
        return
    off_struct, off_strings = struct.unpack_from(">II", blob, 8)
    # ... the header's last two fields are size_dt_struct and size_dt_strings.
    size_struct = struct.unpack_from(">I", blob, 36)[0]
    pos = off_struct
    end = off_struct + size_struct
    cur = []
    while pos + 4 <= end:
        tok = struct.unpack_from(">I", blob, pos)[0]
        pos += 4
        if tok == 1:  # FDT_BEGIN_NODE
            nul = blob.find(b"\x00", pos)
            name = blob[pos:nul].decode("latin1")
            cur.append(name)
            pos = (nul + 4) & ~3
        elif tok == 2:  # FDT_END_NODE
            if cur:
                cur.pop()
        elif tok == 3:  # FDT_PROP
            ln, nameoff = struct.unpack_from(">II", blob, pos)
            pos += 8
            data = blob[pos:pos + ln]
            pos = (pos + ln + 3) & ~3
            nend = blob.find(b"\x00", off_strings + nameoff)
            pname = blob[off_strings + nameoff:nend].decode("latin1")
            yield ("/".join(cur), pname, data)
        elif tok == 4:  # FDT_NOP
            pass
        elif tok == 9:  # FDT_END
            break


def main():
    if len(sys.argv) < 2:
        sys.exit("usage: charger-dtb.py <boot.img>")
    data = open(sys.argv[1], "rb").read()
    at = find_fdt(data)
    if at < 0:
        sys.exit("no FDT magic in this image")
    blob = data[at:]
    print(f"{sys.argv[1]}  dtb at 0x{at:x}")
    seen = 0
    for node, name, val in scan(blob):
        if name in PROPS and len(val) == 4:
            seen += 1
            print(f"  {name:36s} {struct.unpack('>I', val)[0]:>8,} uA"
                  f"  ({struct.unpack('>I', val)[0] / 1000:.0f} mA)   [{node}]")
    if not seen:
        print("  (none of the current limits are in the DT)")


if __name__ == "__main__":
    main()
