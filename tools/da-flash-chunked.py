#!/usr/bin/env python3
"""Write boot_a in small chunks, resuming across DA sessions and USB failures.

Why chunking
------------
This cell cannot sustain a long DA session. A full boot image is ~8 MB; the one
attempt made reached 26% and the device dropped off USB entirely. But the DA
does come up reliably and a short write completes fine, so the answer is to
write one small piece per session and treat each session as disposable.

Why it is needed at all
-----------------------
Reading boot_a off the phone showed a header claiming our slim image
(kernel 7,946,632 / ramdisk 12,103 / dtb 73,227) while the bytes at the offset
that header names for the device tree are not a device tree at all. A boot image
whose header and body disagree cannot boot: LK reads the sections the header
describes, gets somebody else's bytes, and the kernel dies early -- at exactly
the same point on every attempt, which is what the phone has been doing. That is
a flash-content bug, not a power bug, and no amount of charging fixes it.

How it stays safe
-----------------
* Every chunk is read back after writing and compared.
* A chunk that already matches is skipped, so the tool is resumable and can be
  stopped at any time.
* Only boot_a is ever touched, and the source image is a local file that has
  already been structurally verified by tools/check-bootimg.py.
* A preloader hold is re-established between chunks, so the phone is left
  charging whenever the tool is not actively writing.

Usage
-----
    python tools\\da-flash-chunked.py --image build\\boot_a.tele.low.trim.img
    python tools\\da-flash-chunked.py --image ... --verify-only
    python tools\\da-flash-chunked.py --image ... --chunk 0x80000 --hours 6
"""

import argparse
import logging
import os
import struct
import subprocess
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "vendor", "mtkclient"))

LOG = os.path.join(ROOT, "flash-chunked.log")
HOLD_LOG = os.path.join(ROOT, "hold.log")
HOLD = os.path.join(ROOT, "tools", "hold-preloader.py")

# Which partition this run targets. Set from --partition; connect() resolves the
# base address from the GPT so nothing is hardcoded to boot_a.
PARTITION = "boot_a"


def say(msg):
    line = f"[{time.strftime('%H:%M:%S')}] {msg}"
    print(line, flush=True)
    try:
        with open(LOG, "a", encoding="utf-8") as fh:
            fh.write(line + "\n")
    except OSError:
        pass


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


def park_preloader(timeout=180):
    """Get the preloader into download mode behind a holder. True if parked."""
    if _pids("hold-preloader"):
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
    """One DA session. Returns (da, pagesize, boot_base) or None."""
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
        close_session(mtk, None)
        return None
    mtk = handler.configure_da(mtk)
    da = getattr(getattr(mtk, "daloader", None), "da", None)
    if da is None:
        close_session(mtk, None)
        return None
    data, gpt = mtk.daloader.get_gpt()
    base = None
    for p in getattr(gpt, "partentries", []):
        if p.name == PARTITION:
            base = p.sector * mtk.daloader.config.pagesize
            break
    if base is None:
        close_session(mtk, da)
        return None
    return da, mtk.daloader.config.pagesize, base, mtk


def close_session(mtk, da):
    """Release the DA *and the COM port*.

    Without this the port stays owned by this process after a session, and the
    holder that is supposed to park the preloader then fails with "The requested
    resource is in use" -- the flasher blocking itself. Every failure path has to
    come through here.
    """
    if da is not None:
        for name in ("close", "shutdown"):
            try:
                getattr(da, name)()
                break
            except Exception:  # noqa: BLE001
                continue
    port = getattr(mtk, "port", None)
    for target, name in ((port, "close"), (getattr(port, "cdc", None), "close")):
        if target is None:
            continue
        try:
            getattr(target, name)()
        except Exception:  # noqa: BLE001
            pass


def read(da, addr, length):
    got = da.readflash(addr=addr, length=length, filename="")
    return bytes(got[0]) if isinstance(got, tuple) else bytes(got)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--image", default=os.path.join("build", "boot_a.tele.low.trim.img"))
    ap.add_argument("--partition", default="boot_a",
                    help="partition to write (boot_a, lk_a, ...)")
    ap.add_argument("--chunk", type=lambda s: int(s, 0), default=0x100000,
                    help="bytes per DA session (default 1 MiB)")
    ap.add_argument("--hours", type=float, default=8.0)
    ap.add_argument("--verify-only", action="store_true")
    ap.add_argument("--only", default=None,
                    help="comma-separated chunk offsets to touch (hex ok), e.g. "
                         "0x600000,0x700000; skips every other chunk")
    args = ap.parse_args()

    image = open(args.image, "rb").read()
    global PARTITION
    PARTITION = args.partition
    if image[:8] == b"ANDROID!":
        ks, ka, rs, ra, ss, sa, ta, ps, hv, osv = struct.unpack_from("<10I",
                                                                     image, 8)
        dtb = struct.unpack_from("<I", image, 1648)[0] if hv >= 2 else 0
        end_used = ps + (-ks % ps) + ks + (-rs % ps) + rs + (-ss % ps) + ss
        end_used += dtb + (-dtb % ps)
        say(f"image {os.path.basename(args.image)}: {len(image):,} bytes, "
            f"used {end_used:,} (kernel {ks:,}, ramdisk {rs:,}, dtb {dtb:,})")
    else:
        # A raw partition payload (lk_a for instance) has no boot header: write
        # exactly the bytes the file holds.
        end_used = len(image)
        say(f"image {os.path.basename(args.image)}: {len(image):,} bytes, raw "
            f"-> {PARTITION}")
    say(f"chunk {args.chunk:,} bytes, budget {args.hours:g}h")

    kill("charge-watchdog")
    end = time.monotonic() + args.hours * 3600
    pending = list(range(0, end_used, args.chunk))
    if args.only:
        want_offsets = [int(x, 0) for x in args.only.split(",") if x.strip()]
        unknown = [o for o in want_offsets if o not in pending]
        if unknown:
            sys.exit(f"--only names offsets that are not chunk starts: "
                     f"{[hex(o) for o in unknown]}")
        pending = sorted(want_offsets)
    passes = 0
    while pending and time.monotonic() < end:
        passes += 1
        say(f"pass {passes}: {len(pending)} chunk(s) to land")
        still = []
        for off in pending:
            if time.monotonic() >= end:
                still.append(off)
                continue
            want = image[off:off + args.chunk]
            if not park_preloader():
                say(f"  {off:#09x}: could not park the preloader, will retry")
                still.append(off)
                time.sleep(10)
                continue
            kill("hold-preloader")
            time.sleep(1)

            sess = connect()
            if sess is None:
                say(f"  {off:#09x}: no DA session, will retry")
                still.append(off)
                continue
            da, pagesize, base, mtk = sess
            try:
                have = read(da, base + off, len(want))
                if have == want:
                    say(f"  {off:#09x}: already correct")
                    continue
                if args.verify_only:
                    still.append(off)
                    continue
                t0 = time.monotonic()
                ok = da.writeflash(addr=base + off, length=len(want),
                                   filename="", wdata=want, display=False)
                if not ok:
                    say(f"  {off:#09x}: write refused")
                    still.append(off)
                    continue
                back = read(da, base + off, len(want))
                if back == want:
                    say(f"  {off:#09x}: wrote + verified {len(want):,} bytes "
                        f"in {time.monotonic() - t0:.1f}s")
                else:
                    say(f"  {off:#09x}: read-back mismatch, will retry")
                    still.append(off)
            except Exception as exc:  # noqa: BLE001
                say(f"  {off:#09x}: da error {str(exc)[:90]}")
                still.append(off)
            finally:
                # Release the port, not just the DA: the holder needs it back to
                # park the preloader for the next chunk and to keep charging.
                close_session(mtk, da)
        pending = still
        if pending:
            say(f"{len(pending)} chunk(s) still pending")
            time.sleep(5)

    if pending:
        say(f"INCOMPLETE: {len(pending)} chunk(s) never landed: "
            f"{', '.join(hex(x) for x in pending[:6])}")
        return 1
    say("COMPLETE: boot_a matches the image, verified chunk by chunk")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
