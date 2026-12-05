#!/usr/bin/env python3
"""Read the battery voltage straight from the DA -- no kernel, no Android.

Why
---
Every other telemetry path on this phone needs the kernel: the USB gadget lives
in configfs, the pmsg/pstore log is read back by a kernel, and the panel driver
is a kernel module. Once the cell is flat enough that a boot attempt browns out
(the preloader resets every ~18 s), all of them are unreachable, which leaves no
way to answer the only question that matters: is it charging at all?

The download agent does not need any of that. MTK's DA protocol has
GET_BATTERY_VOLTAGE (0x04000F), a single read-only devctrl -- no partition is
touched -- so a short DA session can report cell voltage from the preloader.

This measures voltage, not state of charge, and the mapping is steep near empty
(3.2 V = flat, ~3.4 V = just started, ~3.8 V = about half). So the useful signal
is the *trend*: sample twice a few minutes apart and compare. The PMIC also
charges while the DA is resident, so the two samples are not wasted time.

Usage
-----
    python tools\\mtk-battery.py             # two samples, 120 s apart
    python tools\\mtk-battery.py --samples 4 --interval 300

The phone must be reachable: in preloader/armed mode (as tools\\hold-preloader.py
leaves it) or in BROM. Nothing is written to flash and the phone is left as it
was found.
"""

import argparse
import logging
import os
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
VENV = os.path.join(ROOT, "vendor", "mtkclient")
sys.path.insert(0, VENV)

GET_BATTERY_VOLTAGE = 0x04000F


def make_session(debug=False):
    """Connect, upload the DA, and return the xflash object.

    DaHandler.connect() is not enough on its own: it only performs the preloader
    handshake and returns None when it cannot confirm a target config, and the
    DA upload lives in configure_da(). Driving both explicitly is what mtk.py
    effectively does before any da_* command.
    """
    from mtkclient.config.mtk_config import MtkConfig
    from mtkclient.Library.mtk_class import Mtk
    from mtkclient.Library.DA.mtk_da_handler import DaHandler

    level = logging.DEBUG if debug else logging.INFO
    config = MtkConfig(loglevel=level, gui=None, guiprogress=None)
    # Do NOT set MTK_SKIP_HANDSHAKE: that only applies when some other process
    # already completed the magic-byte exchange. Here nothing has, so the
    # preloader must be allowed to answer normally -- skipping it leaves
    # target_config unset and the session dies before the DA upload.
    os.environ.pop("MTK_SKIP_HANDSHAKE", None)
    mtk = Mtk(config=config, loglevel=level, serialportname="DETECT")
    handler = DaHandler(mtk, level)

    for attempt in (1, 2):
        try:
            mtk.port.wait_for_device(max_attempts=1, wait=False)
        except Exception as exc:  # noqa: BLE001
            print(f"    port open failed: {exc}", flush=True)
        if mtk.port.cdc.connected is None or not mtk.port.cdc.connected:
            try:
                mtk.preloader.init(directory=".")
            except Exception as exc:  # noqa: BLE001
                print(f"    preloader init failed: {exc}", flush=True)
        if mtk.config.target_config is not None:
            break
        print(f"    attempt {attempt}: preloader did not identify itself, retrying",
              flush=True)
        time.sleep(1.5)
    if mtk.config.target_config is None:
        return None

    mtk = handler.configure_da(mtk)
    da = getattr(getattr(mtk, "daloader", None), "da", None)
    if da is None:
        print("    DA uploaded but no xflash object available", flush=True)
    return da


def read_mv(xflash):
    """One voltage sample in mV, or None if the DA did not answer sensibly."""
    raw = xflash.send_devctrl(GET_BATTERY_VOLTAGE)
    if not raw:
        return None
    data = bytes(raw)
    # The DA replies with a little-endian u32; anything else is a protocol
    # surprise and is reported rather than silently misread.
    for width in (4, 2):
        if len(data) >= width:
            mv = int.from_bytes(data[:width], "little")
            if 2500 <= mv <= 5000:
                return mv
    print(f"    unexpected reply {data.hex()} for {GET_BATTERY_VOLTAGE:#x}", flush=True)
    return None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--samples", type=int, default=2)
    ap.add_argument("--interval", type=float, default=120,
                    help="seconds between samples (the DA keeps charging meanwhile)")
    ap.add_argument("--debug", action="store_true")
    args = ap.parse_args()

    print("connecting and uploading the DA (read-only, nothing is written) ...",
          flush=True)
    xflash = make_session(args.debug)
    if xflash is None:
        print("no session: the phone is not reachable", flush=True)
        return 1

    first = None
    last = None
    for i in range(args.samples):
        mv = read_mv(xflash)
        stamp = time.strftime("%H:%M:%S")
        if mv is None:
            print(f"[{stamp}] sample {i + 1}: no reading", flush=True)
        else:
            print(f"[{stamp}] sample {i + 1}: {mv} mV ({mv / 1000:.3f} V)", flush=True)
            if first is None:
                first = mv
            last = mv
        if i + 1 < args.samples:
            print(f"    waiting {args.interval:.0f}s ...", flush=True)
            time.sleep(args.interval)

    if first is not None and last is not None and last != first:
        delta = last - first
        print(f"\nchange: {delta:+d} mV over the session", flush=True)
        if delta > 0:
            print("charging: voltage is climbing", flush=True)
        else:
            print("NOT charging: voltage fell -- the port is not supplying "
                  "more than the phone draws", flush=True)
    elif last is not None:
        print("\nflat voltage: neither clearly charging nor clearly draining",
              flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
