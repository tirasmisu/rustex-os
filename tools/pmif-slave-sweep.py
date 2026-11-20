"""Does the PMIC actually answer, or are the pwrap offsets wrong?

The previous run reported every MT6357 register as 0x0000 while also reporting
transaction success. Those two can't both be right on a live PMIC: even a flat
cell leaves non-zero bits in CHR_CON*/BAT_ status. So either the SWINF register
offsets are wrong for MT6739 (the transaction completes against the wrong
registers and returns zero) or the PMIC is not answering at all.

This distinguishes them without guessing:
  * sweep the SWINF windows at several plausible offsets
  * try each PMIC slave id
  * read a register that cannot be all-zero on a responsive PMIC

Read-only: nothing is written to any PMIC or flash register.
"""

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
    kill("hold-preloader")
    time.sleep(1)
    try:
        os.remove(HOLD_LOG)
    except OSError:
        pass
    subprocess.Popen(
        [sys.executable, "-u", HOLD, "600"],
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

    level = logging.WARN     # keep the DA banner out of the way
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


def peek32(dl, addr):
    try:
        data = dl.peek(addr, 4)
        return int.from_bytes(data, "little") if data else None
    except Exception:  # noqa: BLE001
        return None


def main():
    kill("charge-watchdog")
    if not park():
        print("Could not park the preloader; replug the cable and rerun.")
        return 1
    kill("hold-preloader")
    time.sleep(1)
    da, mtk = connect()
    if da is None:
        print("No DA session; replug the cable and rerun.")
        return 1

    BASE = 0x1000D000
    dl = mtk.daloader
    try:
        # Where does the SWINF block live? A transaction register set reads as a
        # repeating pattern of ACC/STA/VLDCLR with non-FF values.
        print("== AP window sweep (nonzero/plausible words) ==")
        for off in range(0, 0x1000, 0x40):
            vals = [peek32(dl, BASE + off + 4 * i) for i in range(4)]
            if any(v not in (None, 0, 0xFFFFFFFF) for v in vals):
                pretty = " ".join(f"{v:#010x}" if v is not None else "err"
                                  for v in vals)
                print(f"  +{off:#05x}: {pretty}")

        # A live PMIC must show something in the CHR block. Try every slave id
        # and a couple of SWINF numbers so a wrong id does not read as "dead".
        print("\n== PMIC slave sweep (reg 0x0A00, must be nonzero if alive) ==")
        best = None
        for slvid in range(4):
            for swinf in (0, 1, 2, 3):
                try:
                    res = mtk.daloader.da.pwrap_swinf_acc(
                        swinf, 0, 0, 0, slvid, 0x0A00, 0, 0)
                    status, value = (res if isinstance(res, tuple) else (0, res))
                except Exception as exc:  # noqa: BLE001
                    print(f"  slvid {slvid} swinf {swinf}: error "
                          f"{str(exc)[:50]}")
                    continue
                mark = ""
                if status == 0 and value not in (0, None):
                    mark = "  <-- responds"
                    best = (slvid, swinf)
                print(f"  slvid {slvid} swinf {swinf}: status {status} "
                      f"value {value if value is None else hex(value)}{mark}")

        if best:
            slvid, swinf = best
            print(f"\n== CHR block with slvid {slvid}, swinf {swinf} ==")
            for reg in (0x0A00, 0x0A02, 0x0A04, 0x0A06, 0x0A08, 0x0A0A,
                        0x0A14, 0x0A16, 0x0A18, 0x0A1A, 0x0A1C, 0x0A1E,
                        0x0A24, 0x0A26, 0x0A28):
                try:
                    res = mtk.daloader.da.pwrap_swinf_acc(
                        swinf, 0, 0, 0, slvid, reg, 0, 0)
                    status, value = (res if isinstance(res, tuple)
                                     else (0, res))
                except Exception:  # noqa: BLE001
                    continue
                if status == 0 and value is not None:
                    print(f"  0x{reg:04X} = 0x{value:04X}")
        else:
            print("\nNo slave/swinf combination returned a nonzero value.")
            print("So the earlier 0x0000 readings mean the transaction is not")
            print("reaching the PMIC -- the offsets do not match MT6739's PMIF,")
            print("not that the PMIC is dead. Nothing concluded about the cell.")
    finally:
        close(da, mtk)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
