#!/usr/bin/env python3
"""
mkdefconfig.py -- freeze the live kernel config as a reproducible baseline,
then audit it against the hardware we must not break.

Why: /proc/config.gz is the only trustworthy record of how the running kernel
was built. Vendor defconfigs in trees are stale (ours reference an nt35521
720p panel this phone does not have). So we snapshot the live config as the
canonical baseline and gate every future minimisation on a must-keep list.

    python tools/mkdefconfig.py                 # write baseline + audit
    python tools/mkdefconfig.py --audit         # audit only
    python tools/mkdefconfig.py --diff-ref      # compare to vendor defconfig
"""

from __future__ import annotations

import argparse
import gzip
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LIVE = os.path.join(ROOT, "firmware", "stock-config.gz")
REF = os.path.join(ROOT, "firmware", "kernel-ref", "k39tv1_bsp_1g_k419_defconfig")
OUT = os.path.join(ROOT, "firmware", "kernel-ref", "vortexos-arm32-full.config")

# Options that MUST survive any minimisation. Losing one of these silently
# removes a capability we promised to keep (calls, camera, dumb-phone UI).
MUST_KEEP: list[tuple[str, str]] = [
    # display
    ("CONFIG_MTK_FB", "framebuffer"),
    ("CONFIG_MTK_LCM", "LCM framework"),
    ("CONFIG_CUSTOM_KERNEL_LCM", "which panel drivers get built"),
    ("CONFIG_SUPPORT_SERIAL_LCM", "DBI/serial LCM path"),
    ("CONFIG_LCM_WIDTH", "240"),
    ("CONFIG_LCM_HEIGHT", "320"),
    # keypad
    ("CONFIG_KPD_PWRKEY_USE_PMIC", "power key"),
    ("CONFIG_INPUT", "input core"),
    # camera
    ("CONFIG_MTK_IMGSENSOR", "camera"),
    ("CONFIG_CUSTOM_KERNEL_IMGSENSOR", "c2599 + bf2257"),
    ("CONFIG_MEDIA_CAMERA_SUPPORT", "camera"),
    # modem / calling
    ("CONFIG_MTK_CCCI_DEVICES", "modem channel"),
    ("CONFIG_MTK_ECCCI_DRIVER", "modem channel"),
    ("CONFIG_MTK_MD1_SUPPORT", "LTE modem"),
    # storage
    ("CONFIG_BLK_DEV_DM", "dynamic partitions"),
    ("CONFIG_DM_VERITY", "verified boot of system"),
    ("CONFIG_EXT4_FS", "system"),
    ("CONFIG_F2FS_FS", "data"),
    # usb / adb
    ("CONFIG_USB_CONFIGFS", "gadget"),
    ("CONFIG_USB_CONFIGFS_F_FS", "adb"),
    # arch
    ("CONFIG_ARM", "arm32"),
    ("CONFIG_CPU_V7", "Cortex-A53"),
    ("CONFIG_AEABI", "userspace ABI"),
]


def load(path: str) -> list[str]:
    if path.endswith(".gz"):
        with gzip.open(path, "rb") as f:
            data = f.read()
    else:
        with open(path, "rb") as f:
            data = f.read()
    return [ln.strip() for ln in data.decode("utf-8", "replace").splitlines() if ln.strip()]


def parse(lines: list[str]) -> dict[str, str]:
    out: dict[str, str] = {}
    for ln in lines:
        if not ln.startswith("CONFIG_"):
            continue
        if ln.endswith(" is not set"):
            out[ln[: -len(" is not set")]] = "n"
        elif "=" in ln:
            k, v = ln.split("=", 1)
            out[k] = v
    return out


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--audit", action="store_true")
    ap.add_argument("--diff-ref", action="store_true")
    args = ap.parse_args()

    if not os.path.exists(LIVE):
        return print(f"missing {LIVE}; pull it with: adb pull /proc/config.gz firmware/stock-config.gz") or 1

    live = parse(load(LIVE))

    if not args.audit:
        lines = load(LIVE)
        opts = sorted(ln for ln in lines if ln.startswith("CONFIG_"))
        header = [
            "# Vortex V3 (MT6739, k39tv1_bsp_1g) kernel baseline",
            "# Captured verbatim from /proc/config.gz on the running device.",
            "# Do not hand-edit: regenerate with tools/mkdefconfig.py.",
            f"# {len(opts)} options",
            "",
        ]
        os.makedirs(os.path.dirname(OUT), exist_ok=True)
        with open(OUT, "w", encoding="utf-8", newline="\n") as f:
            f.write("\n".join(header + opts) + "\n")
        print(f"wrote {OUT} ({len(opts)} options)")

    # ---- must-keep audit
    print("\nmust-keep audit")
    missing = 0
    for key, why in MUST_KEEP:
        val = live.get(key)
        if val is None:
            print(f"  MISSING  {key:<34} ({why})")
            missing += 1
        else:
            shown = val if len(val) < 46 else val[:43] + "..."
            print(f"  ok       {key:<34} = {shown}")
    print(f"\n{len(MUST_KEEP) - missing}/{len(MUST_KEEP)} present")

    if args.diff_ref and os.path.exists(REF):
        ref = parse(load(REF))
        print(f"\nvendor defconfig: {len(ref)} options; live: {len(live)}")
        only_ref = {k: v for k, v in ref.items() if k not in live}
        differ = {k: (ref[k], live[k]) for k in ref if k in live and ref[k] != live[k]}

        print(f"\nset in vendor defconfig, absent from live: {len(only_ref)}")
        for k in sorted(only_ref):
            print(f"  {k}={only_ref[k]}")

        if differ:
            print(f"\nvalue differs (vendor -> live): {len(differ)}")
            for k in sorted(differ):
                print(f"  {k}: {differ[k][0]} -> {differ[k][1]}")

    return 0 if missing == 0 else 2


if __name__ == "__main__":
    sys.exit(main())
