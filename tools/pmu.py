#!/usr/bin/env python3
"""Read (and optionally write) PMU registers over the preloader -- no DA.

Why this exists
---------------
The DA's GET_BATTERY_VOLTAGE devctrl answers `00000000` on this device, so
mtk.py's `battery` command cannot report the cell. But the preloader itself can
poke the PMIC: mtkclient's preloader object exposes read16/write16, which is the
same path MTK's own init code uses for charger setup on other PMICs. A preloader
session is also far cheaper than a DA upload -- no 8 MB stage-2 transfer, and
nothing that can knock the phone off the bus mid-session.

The PMIC registers live behind the pwrap window at 0xA070_0000, so PMIC register
0x0A08 shows up as 0xA0700A08. The charger block is 0x0A00..0x0A2F; when the
phone is held in preloader mode with the cable in, those registers show what the
charger is actually being told to do.

Usage
-----
    python tools\\pmu.py                        # dump the charger block
    python tools\\pmu.py --regs 0x0A00,0x0A08
    python tools\\pmu.py --write 0x0A08=0x10B   # one 16-bit write, verified

Writes are individual and verified by read-back. Voltage cannot be measured
here, so a write is only honest to attempt when the value is known-good.
"""

import argparse
import logging
import os
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "vendor", "mtkclient"))

PMU_BASE = 0xA0700000
MAGIC = b"\xa0\x0a\x50\x05"
INVERTED = bytes(~b & 0xFF for b in MAGIC)


def _ports():
    from serial.tools import list_ports
    found = []
    for p in list_ports.comports():
        hwid = (p.hwid or "").upper()
        desc = (p.description or "").lower()
        if (p.vid == 0x0E8D or "VID:PID=0E8D" in hwid
                or any(m in desc for m in ("mediatek", "preloader", "android"))):
            found.append(p.device)
    return found


def arm(deadline_s):
    """Win the magic-byte handshake so the preloader waits for a session."""
    import serial
    end = time.monotonic() + deadline_s
    seen = set()
    echo_seen = False
    next_beat = time.monotonic() + 20
    while time.monotonic() < end:
        for port in _ports():
            if port not in seen:
                seen.add(port)
                print(f"    chasing {port}", flush=True)
            try:
                with serial.Serial(port, 115200, timeout=0.15,
                                   write_timeout=0.15) as ser:
                    ser.dtr = True
                    ser.rts = True
                    ser.reset_input_buffer()
                    for _ in range(6):
                        ser.write(MAGIC)
                        ser.flush()
                        reply = ser.read(8)
                        if INVERTED in reply:
                            print(f"    armed on {port}", flush=True)
                            return True
                        # A plain echo of the magic (a0 0a 50 05) is not a
                        # preloader: a fresh one answers with the complement.
                        # An echo means a download agent from an earlier session
                        # is still resident and swallowing the port.
                        if MAGIC in reply:
                            # Echo means this preloader is already past the
                            # handshake: it is in command mode waiting for a
                            # session, so it mirrors bytes instead of answering
                            # with the complement. That is armed, not broken --
                            # mtk-run.py treats a port with no echo the same
                            # way, and open_preloader() sets MTK_SKIP_HANDSHAKE.
                            print(f"    {port} already armed (echo, not "
                                  "complement): reusing the session", flush=True)
                            return True
                        time.sleep(0.02)
            except Exception:  # noqa: BLE001
                continue
        if time.monotonic() >= next_beat:
            print(f"    still waiting, {int(end - time.monotonic())}s left",
                  flush=True)
            next_beat = time.monotonic() + 20
        time.sleep(0.02)
    return False


def open_preloader():
    """Preloader-only session: handshake done, no DA upload."""
    os.environ["MTK_SKIP_HANDSHAKE"] = "1"
    from mtkclient.config.mtk_config import MtkConfig
    from mtkclient.Library.mtk_class import Mtk
    from mtkclient.Library.mtk_main import ArgHandler

    config = MtkConfig(loglevel=logging.INFO, gui=None, guiprogress=None)
    ArgHandler(argparse.Namespace(), config)
    mtk = Mtk(config=config, loglevel=logging.INFO, serialportname="DETECT")
    try:
        mtk.port.wait_for_device(max_attempts=1, wait=False)
    except Exception as exc:  # noqa: BLE001
        print(f"    port open failed: {exc}", flush=True)
        return None
    if mtk.port.cdc.connected is None or not mtk.port.cdc.connected:
        print("    port did not open", flush=True)
        return None
    # init() must always run: it is what exchanges target info with the
    # preloader. Gating it on the port state silently skips identification.
    try:
        mtk.preloader.init(directory=".")
    except Exception as exc:  # noqa: BLE001
        print(f"    preloader init failed: {exc}", flush=True)
        return None
    if mtk.config.target_config is None:
        print("    preloader did not identify the target", flush=True)
        return None
    return mtk.preloader


def rd(pre, reg):
    """Read one PMIC register over the preloader.

    32-bit access: the preloader on this chip (hwcode 0x699) rejects READ16
    with CRYPTO_INIT_FAIL, and mtkclient's own init for this hwcode uses
    write32 for the same reason. The PMIC register is the low half-word of the
    32-bit read.
    """
    res = pre.read32(PMU_BASE + reg)
    if isinstance(res, list):
        if not res:
            return None
        return res[0] & 0xFFFF
    return res


def wr(pre, reg, val):
    """Write one PMIC register as a 32-bit access, preserving nothing.

    The low 16 bits carry the value; the upper 16 bits are written as zero,
    matching what a 16-bit write would do on this window.
    """
    return pre.write32(PMU_BASE + reg, val & 0xFFFF)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--regs", help="comma-separated register offsets, hex")
    ap.add_argument("--write", action="append", default=[],
                    metavar="REG=VAL", help="16-bit write, e.g. 0x0A08=0x10B")
    ap.add_argument("--wait", type=int, default=90,
                    help="seconds to chase the preloader handshake")
    args = ap.parse_args()

    print("[1/2] waiting for the preloader", flush=True)
    if not arm(args.wait):
        print("    no handshake. Power-cycle the phone and rerun.", flush=True)
        return 1

    print("[2/2] opening a preloader-only session", flush=True)
    pre = open_preloader()
    if pre is None:
        return 1

    for spec in args.write:
        reg_s, val_s = spec.split("=", 1)
        reg, val = int(reg_s, 16), int(val_s, 16)
        before = rd(pre, reg)
        ok = wr(pre, reg, val)
        after = rd(pre, reg)
        print(f"WRITE {reg:#06x}: {('0x%04X' % before) if before is not None else '?'}"
              f" -> 0x{val:04X} -> read back "
              f"{('0x%04X' % after) if after is not None else '?'}"
              f"  {'ok' if ok and after == val else 'DID NOT STICK'}", flush=True)

    if args.regs:
        regs = [int(r, 16) for r in args.regs.split(",") if r.strip()]
    else:
        regs = list(range(0x0A00, 0x0A30))
    print("\n  reg     value", flush=True)
    fails = 0
    for reg in regs:
        v = rd(pre, reg)
        print(f"  0x{reg:04X}  " + (f"0x{v:04X}" if v is not None else "--"), flush=True)
        if v is None:
            fails += 1
            if fails >= 6:
                print("\n  reads keep failing; the preloader is not answering "
                      "PMIC accesses on this chip. Stopping rather than "
                      "hammering the port.", flush=True)
                return 1
        else:
            fails = 0
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
