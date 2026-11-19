#!/usr/bin/env python3
"""Test whether the cell can sustain a boot -- without flashing anything.

Why this is the cheap test
--------------------------
The stub already sits on boot_a, and it needs no USB session to run. So the
question "has it charged enough?" can be answered by simply releasing the
preloader hold and watching whether the phone stays up:

    preloader never returns  -> the stub is running, the cell is above the
                                brownout threshold
    preloader returns        -> the boot collapsed, the PMIC reset, repeat

That costs one boot attempt instead of a DA session, and needs no image write.

Why a returning preloader means failure
---------------------------------------
Releasing the hold does not replug anything: the preloader is already resident
and simply proceeds to hand off. Its USB device therefore cannot legitimately
re-appear. If VID_0E8D comes back, the PMIC reset and the preloader restarted.
That is the discriminator this script relies on.

The stub has the USB gadget compiled out, so a successful boot is silent -- the
absence of the device is the positive signal, not a lack of evidence.

Usage
-----
    python tools\\boot-survival-test.py             # release, watch 90 s
    python tools\\boot-survival-test.py --watch 120
    python tools\\boot-survival-test.py --keep-held  # just report, change nothing
"""

import argparse
import subprocess
import sys
import time

PRESENT_CMD = ("Get-PnpDevice -PresentOnly -ErrorAction SilentlyContinue | "
               "Where-Object { $_.InstanceId -match 'VID_0E8D|VID_0525' } | "
               "ForEach-Object { $_.InstanceId }")


def usb_devices():
    """Instance IDs of any MediaTek device or our own ACM gadget."""
    try:
        out = subprocess.run(["powershell", "-NoProfile", "-Command", PRESENT_CMD],
                             capture_output=True, text=True, timeout=25).stdout
    except Exception:  # noqa: BLE001
        return ""
    return out.upper()


def mtk_present(ids=None):
    """True while a MediaTek *preloader/BROM* device exists.

    PID 0525 is deliberately excluded: that is our gadget (0525:a4a7), and its
    appearance is the opposite of a reset -- it means the boot got all the way
    to configuring configfs.
    """
    if ids is None:
        ids = usb_devices()
    return "VID_0E8D" in ids


def holder_pids():
    ps = ("Get-CimInstance Win32_Process -Filter \"Name='python.exe'\" | "
          "Where-Object { $_.CommandLine -match 'hold-preloader' } | "
          "ForEach-Object { $_.ProcessId }")
    try:
        out = subprocess.run(["powershell", "-NoProfile", "-Command", ps],
                             capture_output=True, text=True, timeout=25).stdout
    except Exception:  # noqa: BLE001
        return []
    return [int(x) for x in out.split() if x.strip().isdigit()]


def release():
    """Stop the holder so the preloader can proceed to boot the stub."""
    pids = holder_pids()
    if not pids:
        print("    no holder running: the phone is already free to boot",
              flush=True)
        return True
    for pid in pids:
        print(f"    releasing hold (pid {pid})", flush=True)
        subprocess.run(["taskkill", "/F", "/PID", str(pid)],
                       capture_output=True)
    # The port takes a moment to be released by the OS.
    time.sleep(3)
    return True


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--watch", type=float, default=90,
                    help="seconds to watch for a reset after releasing")
    ap.add_argument("--keep-held", action="store_true")
    args = ap.parse_args()

    if mtk_present():
        print("[1/2] preloader is present (phone is held)", flush=True)
    else:
        print("[1/2] no MediaTek device right now", flush=True)

    if not args.keep_held:
        release()
    else:
        print("    --keep-held: not touching the hold", flush=True)
        return 0

    print(f"[2/2] watching {args.watch:.0f}s for the preloader to come back",
          flush=True)
    t0 = time.monotonic()
    end = t0 + args.watch
    reappear_at = None
    gadget_at = None
    while time.monotonic() < end:
        ids = usb_devices()
        if "VID_0525" in ids and gadget_at is None:
            gadget_at = time.monotonic() - t0
            print(f"    +{gadget_at:.1f}s  our USB gadget appeared (0525) -- "
                  "the boot reached configfs", flush=True)
        if "VID_0E8D" in ids:
            reappear_at = time.monotonic() - t0
            break
        time.sleep(0.5)

    if gadget_at is not None:
        print(f"\nBOOTED: the gadget came up at +{gadget_at:.1f}s.", flush=True)
        print("  -> telemetry should be live; read the battery over USB.",
              flush=True)
        return 0

    if reappear_at is None:
        print("\nSURVIVED: no preloader for "
              f"{args.watch:.0f}s -- the stub is running. The cell is above "
              "the brownout threshold.", flush=True)
        print("  -> safe to flash the telemetry build and read the battery.",
              flush=True)
        return 0

    print(f"\nBOOT COLLAPSED: the preloader came back after "
          f"{reappear_at:.1f}s, so the PMIC reset.", flush=True)
    if reappear_at < 10:
        print("  early reset: the supply sagged during the kernel's boot "
              "transient, not later -- it is still short of current.", flush=True)
    else:
        print("  late reset: the boot got well past early init, which suggests "
              "charge is close to sufficient.", flush=True)
    print("  -> the phone is looping; it needs the hold again to charge.",
          flush=True)
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
