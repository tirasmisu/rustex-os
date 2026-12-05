#!/usr/bin/env python3
"""Dump a partition to a file over the DA, using short verified reads.

Why a dedicated tool
--------------------
tools/da-flash-chunked.py writes; nothing here could simply *read* a partition
without going through mtk-run.py, which insists on either adb or a manual
power-cycle dance. Reading expdb is the only way to learn what the previous boot
actually did -- the kernel stashes its log there, and unlike pstore it survives a
power cycle -- so it needs to be a one-command operation.

Reads are done in small pieces with a progress line, because a long single read
can outlast the DA session on this phone.

Usage
-----
    python tools\\da-dump-part.py expdb device-dump\\expdb-now.bin
    python tools\\da-dump-part.py expdb out.bin --length 0x40000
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


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("partition")
    ap.add_argument("outfile")
    ap.add_argument("--length", type=lambda s: int(s, 0), default=0)
    ap.add_argument("--offset", type=lambda s: int(s, 0), default=0,
                    help="start this many bytes into the partition; expdb is a "
                         "ring buffer, so the newest boot log is near the end")
    ap.add_argument("--chunk", type=lambda s: int(s, 0), default=0x10000)
    args = ap.parse_args()

    kill("charge-watchdog")
    if not park():
        print("could not park the preloader; replug the cable and rerun")
        return 1
    kill("hold-preloader")
    time.sleep(1)
    da, mtk, handler = connect()
    if da is None:
        print("no DA session; replug the cable and rerun")
        return 1

    try:
        data, gpt = mtk.daloader.get_gpt()
        part = None
        for p in getattr(gpt, "partentries", []):
            if p.name == args.partition:
                part = p
                break
        if part is None:
            print(f"{args.partition} not in the partition table")
            return 1
        size = part.sectors * mtk.daloader.config.pagesize
        start = min(args.offset, size)
        total = args.length or (size - start)
        total = min(total, size - start)
        base = part.sector * mtk.daloader.config.pagesize + start
        print(f"{args.partition}: base {base:#x}, partition {size:,} bytes, "
              f"offset {start:#x}, reading {total:,}")

        # Write as we go. A 20 MiB read on this phone can lose its session at any
        # moment, and a truncated dump is still worth having.
        written = 0
        fh = open(args.outfile, "wb")
        try:
            for off in range(0, total, args.chunk):
                n = min(args.chunk, total - off)
                try:
                    got = da.readflash(addr=base + off, length=n, filename="")
                    got = bytes(got[0]) if isinstance(got, tuple) else bytes(got)
                except Exception as exc:  # noqa: BLE001
                    print(f"  session died at {off:#x}: {exc}")
                    break
                if not got:
                    print(f"  read returned nothing at {off:#x}")
                    break
                fh.write(got)
                fh.flush()
                written += len(got)
                print(f"  {written:,}/{total:,} "
                      f"({written / total * 100:.0f}%)", flush=True)
        finally:
            fh.close()
            out = open(args.outfile, "rb").read()
        print(f"wrote {written:,} bytes to {args.outfile}")

        # Quick look for the things worth knowing.
        for needle in (b"Booting Linux", b"Linux version", b"Kernel panic",
                       b"orange", b"Orange", b"vortex", b"VORTEX",
                       b"Unable to mount root", b"end Kernel panic"):
            c = out.count(needle)
            if c:
                print(f"  {needle.decode():22} x{c}")
        return 0
    finally:
        close(da, mtk)


if __name__ == "__main__":
    raise SystemExit(main())
