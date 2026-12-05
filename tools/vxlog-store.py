#!/usr/bin/env python3
"""Recover the kernel log text from the MTK log-store region and report on USB.

0x44410000 is not pstore on this device: it is MediaTek's own kernel log store,
so a peek gives raw printk lines with the MTK "<cpu>.(pid)[comm]" prefix. The
buffer is a ring of plain text mixed with struct padding, so text must be
recovered as runs and filtered by keyword rather than split on NULs.
"""
import re
import sys

DUMP = "build/ramoops.bin"

# Keywords that decide why the gadget never enumerates. MUSB first: it is the
# exact driver, and "is_ready" is what its connection worker is waiting on.
USB_KEYS = (
    "MUSB", "musb", "usb20", "usb_gadget", "gadget", "udc", "is_ready",
    "do_connection_work", "vbus", "VBUS", "charger", "chg", "D+D-", "chrdet",
    "usb_state", "USB_STATE", "connect", "phy", "drv_vbus", "iddig",
)
STORE_KEYS = (
    "msdc", "mmc", "mmcblk", "sdhci", "pwrap", "pmic", "mt6357", "ldo_vemc",
    "regulator", "deferred", "probe", "panic", "Oops", "Unable to handle",
)


def text_runs(blob, minlen=8):
    """Yield printable runs. The store pads records, so short runs are noise."""
    for m in re.finditer(rb"[\x09\x0a\x0d\x20-\x7e]{%d,}" % minlen, blob):
        yield m.group(0).decode("latin-1")


def main():
    blob = open(DUMP, "rb").read()
    print(f"dump {len(blob)} bytes")

    lines = []
    for run in text_runs(blob):
        for ln in run.splitlines():
            ln = ln.strip()
            if ln:
                lines.append(ln)
    print(f"recovered {len(lines)} text lines")

    print("\n== USB / MUSB ==")
    hits = [ln for ln in lines if any(k in ln for k in USB_KEYS)]
    if not hits:
        print("  (nothing)")
    for ln in hits[:70]:
        print("  " + ln[:170])
    print(f"  -- {len(hits)} matching lines total")

    print("\n== storage / pmic ==")
    hits2 = [ln for ln in lines if any(k in ln for k in STORE_KEYS)]
    if not hits2:
        print("  (nothing)")
    for ln in hits2[:50]:
        print("  " + ln[:170])
    print(f"  -- {len(hits2)} matching lines total")

    print("\n== last lines in the buffer (fresh boots live at the tail) ==")
    for ln in lines[-25:]:
        print("  " + ln[:170])


if __name__ == "__main__":
    sys.exit(main())
