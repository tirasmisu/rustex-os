#!/usr/bin/env python3
"""
configreport.py -- summarize the live kernel config for the Vortex V3.

Reads firmware/stock-config.gz (pulled from /proc/config.gz) and reports the
options that actually matter for writing our own kernel and userspace, grouped
by subsystem. Anything not in the defconfig reference but enabled here is worth
knowing about.

    python tools/configreport.py
    python tools/configreport.py --full      # dump every option
    python tools/configreport.py --grep LCD  # arbitrary filter
"""

from __future__ import annotations

import argparse
import gzip
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DEFAULT = os.path.join(ROOT, "firmware", "stock-config.gz")
PLAIN = os.path.join(ROOT, "firmware", "stock-config")

# Groups of options that matter to this project, in the order we care about.
GROUPS: list[tuple[str, str]] = [
    ("architecture", r"^CONFIG_(ARM|CPU|NR_CPUS|ARM_PSCI|THUMB|AEABI|HIGHMEM|VMSPLIT|SWIOTLB|ARM_LPAE)"),
    ("display / LCM", r"^CONFIG_(MTK_FB|MMPROFILE|DISP|*LCM|MTK_DISP|FB|BACKLIGHT|DRM)"),
    ("panel drivers", r"(ST7789|GC9305|NT35521|DBI|DSI)"),
    ("touch / input", r"^CONFIG_(INPUT|KEYBOARD|MTK_KPD|MTK_PMIC|TOUCH|MTK_TOUCH|PWRKEY|MTK_PMIC_KEYS)"),
    ("camera", r"^CONFIG_(MTK_CAMERA|CAMERA|IMGSENSOR|VIDEO_MTK|MTK_IMGSENSOR|FLASHLIGHT|LEDS)"),
    ("storage / eMMC", r"^CONFIG_(MMC|MTK_MMC|EXT4|F2FS|BLK_DEV|DM_|SQUASHFS|OVERLAY)"),
    ("dynamic partitions", r"^CONFIG_(BLK_DEV_DM|DM_VERITY|DM_SNAPSHOT|DM_LINEAR)"),
    ("usb gadget / adb", r"^CONFIG_(USB|USB_GADGET|USB_CONFIGFS|F_FS|USB_MTP|USB_F_MTP|USB_DWC)"),
    ("modem / RIL", r"^CONFIG_(MTK_CCCI|CCCI|MODEM|MTK_MD|RADIO|MTK_RADIO)"),
    ("audio", r"^CONFIG_(SND|MTK_SOUND|MTK_AUDIO|SOUND)"),
    ("power / charging", r"^CONFIG_(MTK|POWER_SUPPLY|BATTERY|CHARGER|REGULATOR|PMIC|THERMAL)"),
    ("security", r"^CONFIG_(SECURITY|SELINUX|DM_VERITY|KEYS|CRYPTO|TEE|TRUSTONIC|MICROTRUST)"),
    ("debug / dev", r"^CONFIG_(DEBUG|MAGIC_SYSRQ|KALLSYMS|PROC|KPROBES|FTRACE|RAMOOPS|PSTORE)"),
]


def load(path: str) -> list[str]:
    if path.endswith(".gz"):
        with gzip.open(path, "rb") as f:
            data = f.read()
    else:
        with open(path, "rb") as f:
            data = f.read()
    text = data.decode("utf-8", "replace")
    return [ln.strip() for ln in text.splitlines() if ln.strip()]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--file", default=DEFAULT)
    ap.add_argument("--full", action="store_true")
    ap.add_argument("--grep")
    args = ap.parse_args()

    path = args.file if os.path.exists(args.file) else PLAIN
    if not os.path.exists(path):
        return print(f"no config found at {args.file} or {PLAIN}") or 1

    lines = load(path)
    opts = [ln for ln in lines if ln.startswith("CONFIG_")]
    enabled = [ln for ln in opts if not ln.endswith(" is not set")]

    print(f"{path}")
    print(f"  {len(opts)} options declared, {len(enabled)} enabled\n")

    if args.full:
        for ln in opts:
            print(ln)
        return 0

    if args.grep:
        pat = re.compile(args.grep, re.I)
        for ln in opts:
            if pat.search(ln):
                print(ln)
        return 0

    for name, pattern in GROUPS:
        pat = re.compile(pattern, re.I)
        hits = [ln for ln in opts if pat.search(ln) and not ln.endswith("is not set")]
        if not hits:
            continue
        print(f"--- {name} ({len(hits)})")
        for ln in hits:
            print(f"  {ln}")
        print()

    return 0


if __name__ == "__main__":
    sys.exit(main())
