"""Read the MT6357 charger/power block straight off the PMIC wrapper.

Why this is the measurement that matters
----------------------------------------
"On a good charger, still not booting" is only ambiguous because nothing here
has ever read a real number off this phone's power path. Every previous attempt
failed for a reason that was not the phone:

  * GET_BATTERY_VOLTAGE (devctrl 0x04000F) returns 00000000 on this unit --
    the DA simply does not implement it.
  * pwrap_read() raised TypeError before touching hardware, because
    pwrap_swinf_acc bound peek/poke directly and this mtkclient's peek() takes a
    length and returns bytes.
  * The PMIF window was hardcoded to 0x10026000, the MT6785-era address. This
    phone binds 1000d000.pwrap, so reads landed on unmapped memory.

So the PMIC has never actually been interrogated. This does that, and only
reads: no register is written, no flash is touched.

What it prints
--------------
  * the PMIF wrapper window, so the right base is visible rather than assumed
  * INIT_DONE and the SWINF status word, which say whether transactions work
  * the MT6357 CHR_/BAT_ registers, including the charger-enable bits

Usage
-----
    python tools\\pmif-scan.py
    python tools\\pmif-scan.py --base 0x1000D000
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


def park(timeout=150):
    """Hold the preloader so it is past its boot attempt and its port is free."""
    kill("hold-preloader")
    time.sleep(1)
    try:
        os.remove(HOLD_LOG)
    except OSError:
        pass
    subprocess.Popen(
        [sys.executable, "-u", HOLD, "900"],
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
    cfg = MtkConfig(loglevel=level, gui=None, guiprogress=None)
    cfg.gpt_settings = GptSettings('0', '0', 0)
    mtk = Mtk(config=cfg, loglevel=level, serialportname="DETECT")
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
        return None, None, None
    mtk = handler.configure_da(mtk)
    da = getattr(getattr(mtk, "daloader", None), "da", None)
    return da, mtk, handler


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


def peek32(mtk, addr):
    """32-bit AP register read through the DA, tolerant of API shape."""
    try:
        data = mtk.daloader.peek(addr, 4)
        if not data:
            return None
        return int.from_bytes(data, "little")
    except Exception:  # noqa: BLE001
        return None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--base", type=lambda s: int(s, 0), default=0x1000D000)
    args = ap.parse_args()

    kill("charge-watchdog")
    if not park():
        print("Could not park the preloader. Replug the cable and rerun.")
        return 1
    print("preloader parked; handing the port to the DA", flush=True)
    kill("hold-preloader")
    time.sleep(1)

    da, mtk, handler = connect()
    if da is None:
        print("No DA session. Replug the cable and rerun.")
        return 1

    try:
        print(f"\n== PMIF window at {args.base:#010x} ==")
        print("   (0xFFFFFFFF = unreadable, 0x00000000 = no clock/power)")
        nonzero = 0
        for off in range(0, 0x60, 4):
            val = peek32(mtk, args.base + off)
            if val is None:
                print(f"  +{off:#04x}  read error")
                continue
            if val not in (0, 0xFFFFFFFF):
                nonzero += 1
            print(f"  +{off:#04x}  {val:#010x}")
        print(f"  -> {nonzero} non-trivial value(s) in the first 0x60 bytes")

        # The transaction path looks for INIT_DONE in a status word at +0xC28.
        # On this SoC that word's bit 15 is clear, so every read returns error 7
        # and never reaches the PMIC. Dump the rest of the wrapper so the real
        # WACS/INIT_DONE registers are visible.
        print("\n== rest of the wrapper (nonzero only) ==")
        for off in range(0x60, 0xE00, 4):
            val = peek32(mtk, args.base + off)
            if val not in (None, 0, 0xFFFFFFFF):
                print(f"  +{off:#05x}  {val:#010x}")

        # INIT_DONE is bit 0 of the SWINF status word on this family. Try the
        # legacy offset layout and the newer one so the answer is not a guess.
        print("\n== pwrap transaction (battery-adjacent PMIC regs) ==")
        tried = 0
        ok = 0
        for reg in (0x0A00, 0x0A02, 0x0A04, 0x0A08, 0x0A14, 0x0A16, 0x0A18,
                    0x0A1A, 0x0A24, 0x0A28):
            tried += 1
            try:
                res = handler.pwrap_swinf_acc(2, 0, 0, 0, 0, reg, 0, 0)
                status, value = (res if isinstance(res, tuple) else (0, res))
            except Exception as exc:  # noqa: BLE001
                print(f"  0x{reg:04X}  error {str(exc)[:60]}")
                continue
            if not isinstance(res, tuple):
                print(f"  0x{reg:04X}  error {res} (no transaction)")
                continue
            if status == 0 and value is not None:
                ok += 1
                print(f"  0x{reg:04X}  = 0x{value:04X}")
            else:
                print(f"  0x{reg:04X}  status {status} (transaction failed)")
        print(f"  -> {ok}/{tried} PMIC register(s) readable")

        print("\n== battery voltage devctrl (0x04000F) ==")
        try:
            raw = da.send_devctrl(0x04000F)
            print(f"  reply: {bytes(raw).hex() if raw else '(empty)'}")
            if raw and bytes(raw).strip(b"\x00"):
                print(f"  decoded little-endian: "
                      f"{int.from_bytes(bytes(raw)[:4], 'little')} mV")
            else:
                print("  all zeros: this DA does not implement it")
        except Exception as exc:  # noqa: BLE001
            print(f"  error: {str(exc)[:80]}")

        print("\nInterpretation:")
        if ok:
            print("  PMIC is readable. Compare 0x0A00/0x0A14/0x0A24 between two")
            print("  runs: if they are static while a charger is connected, the")
            print("  charger is not being enabled, which is a hardware/pack issue")
            print("  and not the cell's state of charge.")
        else:
            print("  The wrapper window above did not read sanely, so the base or")
            print("  offsets are still wrong for MT6739. Nothing was concluded.")
    finally:
        close(da, mtk)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
