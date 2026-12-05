#!/usr/bin/env python3
"""Capture both halves of the expdb boot proof in one DA session.

Why two ranges
--------------
`expdb` holds two unrelated logs and they answer different questions:

    offset 0x000000  kernel `ram_console`. Written only by a *running* kernel.
                     If this does not change between two dumps, no kernel ran.
                     The ramdisk size in `Freeing initrd memory` says which
                     ramdisk actually got unpacked.

    offset 0x1300000 bootloader log ring. Every LK boot appends
                     "booting linux @ <addr>, ramdisk @ <addr> (<size>)".
                     That size is the ground truth for *which* image LK loaded,
                     independent of what fastboot claimed it wrote.

One session matters because this phone's DA drops after a single chunked
operation; a second CLI run needs a fresh preloader and usually a cable replug.

Usage
-----
    python tools\\expdb-boot-proof.py                    # both ranges
    python tools\\expdb-boot-proof.py --kernel-only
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

# (label, offset into expdb, length)
RANGES = [
    ("kernel", 0x000000, 0xC0000),
    ("lk", 0x1300000, 0x100000),
]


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


def park(timeout=180):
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


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--kernel-only", action="store_true")
    ap.add_argument("--chunk", type=lambda s: int(s, 0), default=0x40000)
    ap.add_argument("--prefix", default="device-dump\\proof")
    args = ap.parse_args()

    ranges = RANGES[:1] if args.kernel_only else RANGES

    kill("charge-watchdog")
    if not park():
        print("could not park the preloader; replug the cable and rerun")
        return 1
    kill("hold-preloader")
    time.sleep(1)
    da, mtk, _ = connect()
    if da is None:
        print("no DA session; replug the cable and rerun")
        return 1

    try:
        _data, gpt = mtk.daloader.get_gpt()
        part = None
        for p in getattr(gpt, "partentries", []):
            if p.name == "expdb":
                part = p
                break
        if part is None:
            print("expdb not in the partition table")
            return 1
        base = part.sector * mtk.daloader.config.pagesize

        for label, off, length in ranges:
            path = f"{args.prefix}-{label}.bin"
            written = 0
            fh = open(path, "wb")
            try:
                for pos in range(0, length, args.chunk):
                    n = min(args.chunk, length - pos)
                    try:
                        got = da.readflash(addr=base + off + pos, length=n,
                                           filename="")
                        got = bytes(got[0]) if isinstance(got, tuple) else bytes(got)
                    except Exception as exc:  # noqa: BLE001
                        print(f"  {label}: session died at {pos:#x}: {str(exc)[:80]}")
                        break
                    if not got:
                        print(f"  {label}: read returned nothing at {pos:#x}")
                        break
                    fh.write(got)
                    fh.flush()
                    written += len(got)
                    print(f"  {label}: {written:,}/{length:,}", flush=True)
            finally:
                fh.close()
            print(f"wrote {written:,} bytes to {path}")

        # The two questions this dump exists to answer.
        try:
            k = open(f"{args.prefix}-kernel.bin", "rb").read()
            i = k.rfind(b"Linux version")
            if i >= 0:
                end = k.find(b"\x00", i)
                print(f"\n  kernel banner: {k[i:end].decode('ascii', 'replace')}")
            else:
                print("\n  no kernel banner: this region holds no kernel log")
        except OSError:
            pass
        if not args.kernel_only:
            try:
                l = open(f"{args.prefix}-lk.bin", "rb").read()
                import re
                sizes = re.findall(rb"ramdisk @ 0x[0-9a-f]+ \((\d+)\)", l)
                seen = sorted({s.decode() for s in sizes})
                print(f"  LK booted ramdisk sizes: {seen or 'none found'}")
            except OSError:
                pass
        return 0
    finally:
        for target in (da, getattr(getattr(mtk, "port", None), "cdc", None)):
            if target is None:
                continue
            try:
                target.close()
            except Exception:  # noqa: BLE001
                pass


if __name__ == "__main__":
    raise SystemExit(main())
