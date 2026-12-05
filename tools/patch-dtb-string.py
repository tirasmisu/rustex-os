#!/usr/bin/env python3
"""Replace a same-length string property in a raw DTB, in place.

Why this exists
---------------
The charger's `algorithm_name` is a STRING property, and `patch-dtb-prop.py`
only writes u32 cells. On this phone the DTB says `LinearCharging`, but
`kernel #11` has no such algorithm: `mtk_charger.o` only compares against
`SwitchCharging` and `SwitchCharging2`. So `mtk_linear_charging_init()` is
never called, `info->do_algorithm` stays NULL, and the charger thread's

    if (info->do_algorithm)
            info->do_algorithm(info);

never runs. Nothing kicks the MT6357 charger watchdog
(`PMIC_RG_CHRWDT_TD=3`, i.e. 32 s), so the PMIC stops charging half a minute
after boot. Confirmed live: `mtk_linear_charging_run` and the
`force:..setting:..` line never appear in `/dev/kmsg`, and `mt6357 CHRWDT IRQ`
fires while current stays at -70 mA with VBUS healthy at 4.94 V.

`LinearCharging` and `SwitchCharging` are both 14 bytes, so this is a pure
in-place string swap: the FDT struct block keeps every offset, the blob keeps
its size, and no other node (display included) is touched. The tool refuses
any replacement whose length differs, and it proves afterwards that the only
bytes that changed are the ones it meant to change.

Usage:
    python tools/patch-dtb-string.py build/dtb.v218.img \
        --old LinearCharging --new SwitchCharging --out build/dtb.v221.img

    # A token inside a space-separated cmdline has no NUL terminator to match;
    # require the separator instead so a prefix of a longer token cannot hit.
    python tools/patch-dtb-string.py build/dtb.v221.img \
        --old slub_debug=OFZPU --new "slub_debug=-    " --sep space \
        --out build/dtb.v223.img
"""
import argparse
import sys


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("dtb")
    ap.add_argument("--old", required=True)
    ap.add_argument("--new", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--sep", default="nul", choices=("nul", "space"),
                    help="byte that must follow the string (default: NUL). "
                         "Use 'space' for a token inside a cmdline.")
    args = ap.parse_args()

    old = args.old.encode()
    new = args.new.encode()
    if len(old) != len(new):
        sys.exit(f"refusing: {len(old)} != {len(new)} bytes; "
                 "a length change would move every FDT offset")

    d = bytearray(open(args.dtb, "rb").read())

    # The value is NUL terminated inline in the struct block, so match the
    # terminator too; that also stops a prefix of a longer name matching.
    # Inside bootargs the separator is a space instead.
    tail = b"\0" if args.sep == "nul" else b" "
    needle = old + tail
    hits = []
    i = d.find(needle)
    while i >= 0:
        hits.append(i)
        i = d.find(needle, i + 1)
    if len(hits) != 1:
        sys.exit(f"expected exactly one {args.old!r}, found {len(hits)}")

    at = hits[0]
    d[at:at + len(old)] = new

    with open(args.out, "wb") as f:
        f.write(d)

    # Read back and prove the blast radius: same size, and every differing
    # offset lies inside the 14 bytes we replaced.
    orig = open(args.dtb, "rb").read()
    final = open(args.out, "rb").read()
    if len(orig) != len(final):
        sys.exit("size changed -- refusing")
    diff = [k for k in range(len(orig)) if orig[k] != final[k]]
    outside = [k for k in diff if not (at <= k < at + len(old))]
    if outside:
        sys.exit(f"changed bytes outside the patch: {outside[:8]}")
    if bytes(final[at:at + len(old)]) != new:
        sys.exit("read-back failed")

    print(f"{args.dtb}: {len(orig):,} bytes")
    print(f"  patched {args.old!r} -> {args.new!r} at {at:#x}")
    print(f"  {len(diff)} bytes differ, all inside the string")
    print(f"wrote {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
