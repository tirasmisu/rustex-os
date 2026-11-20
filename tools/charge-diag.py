#!/usr/bin/env python3
"""Is the cell actually taking charge? Ask the PMIC, not the UI.

The question
------------
The phone shows the low-battery symbol after many hours on a 12 W adapter. That
symbol is the preloader refusing to hand off to LK because battery voltage is
below its boot threshold -- correct, protective behaviour, not a crash. So the
question is not "why does it not boot" but "why is voltage not rising".

A battery icon on screen cannot answer that: it is drawn from the same
threshold, so it looks identical whether the cell is creeping up 10 mV/hour or
not charging at all.

What this reads
---------------
A short DA session, then two things:

  * GET_BATTERY_VOLTAGE (devctrl 0x04000F) -- a single read-only request. It
    returned all zeros on this unit before, so it is reported but not relied on.
  * The MT6357 charger block through the DA's pwrap accessor, 0x0A00-0x0A40.
    This is how the kernel itself reaches the PMIC, so it is ground truth on
    whether a charger is enabled and regulating.

Sample twice with --minutes to get a trend. Rising registers / changing values
mean the charger is running; a frozen block means it is not.

Usage
-----
    python tools\\charge-diag.py                 # two samples, 5 min apart
    python tools\\charge-diag.py --minutes 10
    python tools\\charge-diag.py --once

The phone must be in preloader/download mode. On a flat cell it appears on its
own when plugged in; this script catches and holds it first.
"""

import argparse
import logging
import os
import subprocess
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "vendor", "mtkclient"))

HOLD_LOG = os.path.join(ROOT, "hold.log")
HOLD = os.path.join(ROOT, "tools", "hold-preloader.py")
GET_BATTERY_VOLTAGE = 0x04000F

# MT6357 charger block. CHR_CON0..3 and the ADC/status registers sit here; the
# exact bitfields differ between MT6357/6358/6359, so values are printed raw and
# compared between samples rather than decoded into claims.
CHARGER_REGS = list(range(0x0A00, 0x0A42, 2))


def _pids(pattern):
    ps = ("Get-CimInstance Win32_Process -Filter \"Name='python.exe'\" | "
          "Where-Object { $_.CommandLine -match '%s' } | "
          "ForEach-Object { $_.ProcessId }" % pattern)
    try:
        out = subprocess.run(["powershell", "-NoProfile", "-Command", ps],
                             capture_output=True, text=True, timeout=25).stdout
    except Exception:  # noqa: BLE001
        return []
    return [int(x) for x in out.split() if x.strip().isdigit()]


def kill(pattern):
    for pid in _pids(pattern):
        subprocess.run(["taskkill", "/F", "/PID", str(pid)], capture_output=True)


def park(timeout=120):
    """Hold the preloader so it stops trying to boot and settles into charging."""
    kill("hold-preloader")
    time.sleep(1)
    try:
        os.remove(HOLD_LOG)
    except OSError:
        pass
    subprocess.Popen(
        [sys.executable, "-u", HOLD, "3600"],
        cwd=ROOT,
        stdout=open(HOLD_LOG, "w", encoding="utf-8"),
        stderr=subprocess.DEVNULL,
        creationflags=getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0)
        | getattr(subprocess, "DETACHED_PROCESS", 0),
        close_fds=True,
    )
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        try:
            with open(HOLD_LOG, "r", encoding="utf-8", errors="replace") as fh:
                if "held on" in fh.read():
                    return True
        except OSError:
            pass
        time.sleep(1.0)
    kill("hold-preloader")
    return False


def connect():
    os.environ["MTK_SKIP_HANDSHAKE"] = "1"
    from mtkclient.config.mtk_config import MtkConfig
    from mtkclient.Library.mtk_class import Mtk
    from mtkclient.Library.DA.mtk_da_handler import DaHandler
    from mtkclient.Library.Partitions.gpt import GptSettings

    level = logging.INFO
    config = MtkConfig(loglevel=level, gui=None, guiprogress=None)
    config.gpt_settings = GptSettings('0', '0', 0)
    mtk = Mtk(config=config, loglevel=level, serialportname="DETECT")
    handler = DaHandler(mtk, level)
    try:
        mtk.port.wait_for_device(max_attempts=1, wait=False)
    except Exception:  # noqa: BLE001
        pass
    if mtk.config.target_config is None:
        try:
            mtk.preloader.init(directory=".")
        except Exception:  # noqa: BLE001
            pass
    if mtk.config.target_config is None:
        return None, None
    mtk = handler.configure_da(mtk)
    da = getattr(getattr(mtk, "daloader", None), "da", None)
    return da, mtk


def close(da, mtk):
    if da is not None:
        try:
            da.close()
        except Exception:  # noqa: BLE001
            pass
    port = getattr(mtk, "port", None) if mtk is not None else None
    for target in (port, getattr(port, "cdc", None) if port else None):
        if target is None:
            continue
        try:
            target.close()
        except Exception:  # noqa: BLE001
            pass


def sample(label):
    """One DA session -> {reg: value} plus the devctrl battery reading."""
    if not park():
        print(f"  {label}: could not park the preloader (retry after replug)")
        return None
    kill("hold-preloader")
    time.sleep(1)
    da, mtk = connect()
    if da is None:
        print(f"  {label}: no DA session")
        return None
    out = {"regs": {}, "mv": None}
    try:
        try:
            raw = da.send_devctrl(GET_BATTERY_VOLTAGE)
            if raw:
                data = bytes(raw)
                for width in (4, 2):
                    if len(data) >= width:
                        val = int.from_bytes(data[:width], "little")
                        if 2000 <= val <= 5000:
                            out["mv"] = val
                            break
                if out["mv"] is None:
                    out["mv_raw"] = data.hex()
        except Exception as exc:  # noqa: BLE001
            out["mv_raw"] = f"error: {str(exc)[:50]}"

        for reg in CHARGER_REGS:
            try:
                res = da.pwrap_read(reg)
                if isinstance(res, tuple):
                    status, value = res[0], res[1]
                else:
                    status, value = 0, res
                if status == 0 and value is not None:
                    out["regs"][reg] = value
            except Exception:  # noqa: BLE001
                pass
    finally:
        close(da, mtk)
    return out


def report(label, s):
    if s is None:
        return
    if s.get("mv"):
        print(f"  {label}: battery {s['mv']} mV ({s['mv'] / 1000:.3f} V)")
    else:
        print(f"  {label}: battery voltage unavailable "
              f"({s.get('mv_raw', 'no reply')})")
    regs = s.get("regs", {})
    if not regs:
        print(f"  {label}: PMIC charger block unreadable")
        return
    print(f"  {label}: charger block, {len(regs)} readable register(s)")
    for reg in sorted(regs):
        print(f"      0x{reg:04X} = 0x{regs[reg]:04X}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--minutes", type=float, default=5.0)
    ap.add_argument("--once", action="store_true")
    args = ap.parse_args()

    kill("charge-watchdog")
    print("[1/2] taking sample A", flush=True)
    a = sample("A")
    report("A", a)

    if args.once:
        return 0 if a else 1

    print(f"\n[2/2] waiting {args.minutes:g} min, then sample B "
          "(the phone charges meanwhile)", flush=True)
    time.sleep(args.minutes * 60)
    b = sample("B")
    report("B", b)

    if a is None or b is None:
        print("\nNot enough data: a DA session failed. Replug the cable and retry.")
        return 1

    print("\n----- verdict -----")
    if a.get("mv") and b.get("mv"):
        delta = b["mv"] - a["mv"]
        rate = delta / (args.minutes * 60) * 3600
        print(f"battery moved {delta:+d} mV in {args.minutes:g} min "
              f"({rate:+.0f} mV/hour)")
        if delta <= 0:
            print("NOT CHARGING: voltage is flat or falling while on the "
                  "charger. The cell is not receiving current.")
        else:
            print("CHARGING: voltage is rising.")
    else:
        changed = [r for r in set(a["regs"]) & set(b["regs"])
                   if a["regs"][r] != b["regs"][r]]
        if changed:
            print(f"{len(changed)} charger register(s) changed between samples "
                  f"({', '.join(hex(r) for r in sorted(changed)[:6])}): the "
                  "charger is active and regulating.")
        elif a["regs"]:
            print("charger block identical across both samples: either fully "
                  "steady or not switching. Compare against a known-good "
                  "charger before blaming the cell.")
        else:
            print("no usable readings")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
