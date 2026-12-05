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


# --- minimisation -----------------------------------------------------------
#
# The reference defconfig's dead drivers (touchscreen, sensors, flashlight) are
# already absent from the live config, so "dropping" them removes nothing. The
# real trim has to come from what the live config actually has enabled.
#
# Every group below is dead weight on a keypad flip phone: either the hardware
# is absent, or the feature is only reachable from a form factor this device
# does not have. Groups are prefixes, so they catch vendor sub-options too.
#
# Deliberately NOT dropped: MTK_COMBO/WMT (the modem and audio path sit on the
# same connectivity chip, so removing the combo driver risks the radio), SND_SOC
# and SND_PCM (earpiece and mic), BLK_DEV_LOOP (the cmdline sets loop.max_part),
# MTK_FB/LCM, imgsensor, CCCI/MD1, DM_*/EXT4/F2FS, USB_CONFIGFS.
DROP_GROUPS: list[tuple[str, list[str]]] = [
    ("wifi stack", [
        "CONFIG_WLAN", "CONFIG_CFG80211", "CONFIG_MAC80211", "CONFIG_RFKILL",
    ]),
    ("wifi vendor drivers", [
        "CONFIG_WLAN_VENDOR_",
    ]),
    ("bluetooth", [
        "CONFIG_BT", "CONFIG_BLUETOOTH",
    ]),
    ("touchscreen", [
        "CONFIG_INPUT_TOUCHSCREEN", "CONFIG_TOUCHSCREEN_",
    ]),
    ("sensors", [
        "CONFIG_CUSTOM_KERNEL_GYROSCOPE", "CONFIG_CUSTOM_KERNEL_MAGNETOMETER",
        "CONFIG_CUSTOM_KERNEL_ALSPS", "CONFIG_CUSTOM_KERNEL_BAROMETER",
        "CONFIG_MTK_ITG1010", "CONFIG_MTK_MC3410", "CONFIG_MTK_AKM",
        "CONFIG_MTK_BMP", "CONFIG_MTK_MSENSOR", "CONFIG_MTK_STK",
    ]),
    ("nfc / fingerprint", [
        "CONFIG_NFC", "CONFIG_MTK_NFC", "CONFIG_FINGERPRINT",
    ]),
    ("flashlight", [
        "CONFIG_MTK_FLASHLIGHT", "CONFIG_MTK_LENS",
    ]),
    ("usb serial / network", [
        "CONFIG_USB_SERIAL", "CONFIG_USB_USBNET", "CONFIG_USB_ACM",
        "CONFIG_USB_CDC_COMPOSITE",
    ]),
    ("sound cards we do not have", [
        "CONFIG_SND_USB", "CONFIG_SND_SEQ", "CONFIG_SND_SEQUENCER",
        "CONFIG_SND_HDA", "CONFIG_SND_VERBOSE_PROCFS",
        "CONFIG_SND_SUPPORT_OLD_API", "CONFIG_SND_DUMMY",
    ]),
    ("debug / telemetry", [
        "CONFIG_MAGIC_SYSRQ", "CONFIG_KALLSYMS_ALL", "CONFIG_PAGE_OWNER",
        "CONFIG_DEBUG_KMEMLEAK", "CONFIG_MTK_AEE_", "CONFIG_MTK_MET",
        "CONFIG_MTK_SMI_DEBUG", "CONFIG_SLUB_DEBUG",
    ]),
    ("filesystems we do not mount", [
        "CONFIG_NFS", "CONFIG_CIFS", "CONFIG_AFS", "CONFIG_9P",
    ]),
    ("virtualisation", [
        "CONFIG_KVM", "CONFIG_XEN", "CONFIG_VIRTIO",
    ]),
]


def matches(opt: str, prefixes: list[str]) -> bool:
    return any(opt.startswith(p) for p in prefixes)


def minimize(baseline_path: str, out_path: str) -> int:
    lines = load(baseline_path)
    parsed = parse(lines)

    # guard: never allow a drop rule to hit a must-keep option
    must = {k for k, _ in MUST_KEEP}
    for group, prefixes in DROP_GROUPS:
        for k in must:
            if matches(k, prefixes):
                print(f"BUG: drop group {group!r} would remove must-keep {k}")
                return 3

    keep: list[str] = []
    dropped: dict[str, list[str]] = {}
    for ln in lines:
        if not ln.startswith("CONFIG_"):
            keep.append(ln)
            continue
        name = ln.split("=", 1)[0].replace(" is not set", "")
        if ln.endswith("is not set"):
            keep.append(ln)
            continue
        for group, prefixes in DROP_GROUPS:
            if matches(name, prefixes):
                dropped.setdefault(group, []).append(f"{name}={parsed.get(name, '')}")
                keep.append(f"# {name} is not set")
                break
        else:
            keep.append(ln)

    total_dropped = sum(len(v) for v in dropped.values())
    print(f"baseline {baseline_path}")
    print(f"  {len(parsed)} options")
    print(f"\ndisabled {total_dropped} options across {len(dropped)} groups")
    for group, items in sorted(dropped.items(), key=lambda kv: -len(kv[1])):
        print(f"\n  {group} ({len(items)})")
        for it in sorted(items)[:14]:
            print(f"    - {it}")
        if len(items) > 14:
            print(f"    ... and {len(items) - 14} more")

    # ---- must-keep gate on the *result*, not the input
    result = parse(keep)
    print("\nmust-keep audit on the minimised config")
    missing = []
    for key, why in MUST_KEEP:
        if key not in result:
            missing.append(key)
            print(f"  LOST     {key:<34} ({why})")
        elif result[key] != parsed.get(key):
            missing.append(key)
            print(f"  CHANGED  {key:<34} {parsed.get(key)} -> {result[key]}")
    if missing:
        print(f"\nREFUSING: {len(missing)} must-keep option(s) affected")
        return 2
    print(f"  {len(MUST_KEEP)}/{len(MUST_KEEP)} intact")

    header = [
        "# Vortex V3 (MT6739, k39tv1_bsp_1g) -- minimised kernel config",
        "# Derived from vortexos-arm32-full.config by tools/mkdefconfig.py --minimize.",
        "# Do not hand-edit: regenerate instead.",
        f"# dropped {total_dropped} options across {len(dropped)} groups",
        "",
    ]
    os.makedirs(os.path.dirname(out_path), exist_ok=True)
    with open(out_path, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(header + keep) + "\n")
    print(f"\nwrote {out_path}")
    print(f"  {len(result)} options, {len(keep)} lines")
    return 0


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
    ap.add_argument("--minimize", action="store_true",
                    help="disable hardware/features this phone does not have")
    args = ap.parse_args()

    if not os.path.exists(LIVE):
        return print(f"missing {LIVE}; pull it with: adb pull /proc/config.gz firmware/stock-config.gz") or 1

    if args.minimize:
        if not os.path.exists(OUT):
            return print(f"missing baseline {OUT}; run without --minimize first") or 1
        return minimize(OUT, os.path.join(ROOT, "firmware", "kernel-ref", "vortexos-arm32-min.config"))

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
