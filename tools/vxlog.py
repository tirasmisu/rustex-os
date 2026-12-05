#!/usr/bin/env python3
"""Read the Vortex boot log, and drive the phone, with no help from the OS.

Why this exists: every diagnostic so far depended on a 240x320 screen being
photographed, or on a USB gadget that the phone may never bring up. Both fail
exactly when the OS is the problem. This uses the one channel that is always
present -- the MediaTek bootrom -- so it works whether the kernel booted, hung,
or died in early storage bring-up.

Two channels, picked by what is available:

  live   The USB CDC-ACM console from vortex-init (a COM port). Bidirectional:
         it dumps the boot log on connect and accepts commands.
  ramoops  The log mirrored into the ramoops region (0x44410000) via /dev/pmsg0.
         Survives a reboot, and is readable over BROM without the OS running.

Usage:
    python tools/vxlog.py                 # auto: COM port, else ramoops
    python tools/vxlog.py --port COM7     # a specific console
    python tools/vxlog.py --brom          # force the ramoops route
    python tools/vxlog.py --fastboot      # put the phone into fastboot
    python tools/vxlog.py --send fb       # send a command to the console
"""
from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
import time

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
RAMOOPS_ADDR = 0x44410000
RAMOOPS_SIZE = 0xE0000  # 917504 bytes, per the kernel cmdline in the dts
MTKCLIENT = os.path.join(REPO, "vendor", "mtkclient")
MTK_RUN = os.path.join(REPO, "tools", "mtk-run.py")

# The devices this OS advertises on USB. 0x0525/0xa4a7 is the Linux serial
# gadget id, which Windows binds with its inbox usbser.sys.
GADGET_VID = 0x0525
GADGET_PID = 0xA4A7
GADGET_VID_STOCK = 0x0E8D  # MediaTek, if the stock gadget is still up


def find_console_port():
    """Return the COM port of the Vortex console, or None.

    Matches on the gadget's own id first. Falls back to any MediaTek port so that
    a stock-gadget leftover still gives us something to talk to.
    """
    try:
        from serial.tools import list_ports
    except ImportError:
        print("  (pyserial missing: pip install pyserial)", file=sys.stderr)
        return None

    cands = []
    for p in list_ports.comports():
        text = f"{p.description} {p.hwid}".lower()
        if "vortex" in text or "a4a7" in text:
            cands.insert(0, p.device)
        elif "0e8d" in text or "mediatek" in text:
            cands.append(p.device)
    return cands[0] if cands else None


def read_console(port, seconds=8.0, send=None):
    """Print everything the console says for a while, then optionally send a line."""
    try:
        import serial
    except ImportError:
        sys.exit("pyserial required:  python -m pip install pyserial")

    print(f"  console {port}: listening {seconds:g}s")
    try:
        s = serial.Serial(port, 115200, timeout=0.3)
    except Exception as e:  # noqa: BLE001 - any failure means "try the other route"
        print(f"  cannot open {port}: {e}")
        return False

    out = []
    deadline = time.time() + seconds
    with s:
        # DTR/RTS matter: many USB ACM stacks only start delivering data once the
        # host raises DTR, and a silent port is indistinguishable from a dead one.
        try:
            s.dtr = True
            s.rts = True
        except Exception:  # noqa: BLE001
            pass
        while time.time() < deadline:
            chunk = s.readline()
            if chunk:
                text = chunk.decode("utf-8", "replace")
                out.append(text)
                print(text.rstrip())
            elif send:
                s.write(send.encode() + b"\n")
                send = None
                deadline = time.time() + 4.0
    if not out:
        print("  (silence on the console)")
    return bool(out)


def brom_ramoops(dump_path, wait_s=90):
    """Pull the ramoops region over BROM and save it.

    wait_s is handed to the DA tool because the preloader only exposes its port
    for a couple of seconds after power-on; too short a window and the read fails
    with "never got a handshake" even though nothing is wrong.
    """
    if not os.path.exists(MTK_RUN):
        sys.exit(f"missing {MTK_RUN}")

    cmd = [
        sys.executable,
        MTK_RUN,
        "da",
        "peek",
        hex(RAMOOPS_ADDR),
        hex(RAMOOPS_SIZE),
        "--filename",
        os.path.abspath(dump_path),
        "--wait",
        str(wait_s),
    ]
    print("  BROM:", " ".join(cmd[1:]))
    print(f"  listening {wait_s}s for the preloader -- power off, then plug in")
    return subprocess.call(cmd, cwd=REPO)


def extract_log(blob):
    """Recover our log text from the raw ramoops bytes.

    pstore wraps pmsg writes in its own record headers, so the dump is not clean
    text. Everything this program writes is ASCII lines starting with
    "vortex-init:" or "VX ", so scanning for the first marker and taking the
    printable run after it is reliable and does not need the pmsg format.
    """
    text = blob.decode("latin-1")
    # Boot markers in order of appearance; the last one is the freshest boot.
    starts = [m.start() for m in re.finditer("new boot", text)]
    if starts:
        text = text[starts[-1]:]

    keep = []
    for ch in text:
        if ch in "\n\r\t" or 32 <= ord(ch) < 127:
            keep.append(ch)
        else:
            keep.append("\n")
    return "".join(keep)


# A kernel that dies after /init leaves no other trace: the panel is dark, USB
# never enumerates, and fastboot is gone. pstore still holds the oops text in the
# same region as our own log, so these words are the only evidence that separates
# "init ran and gave up" from "the kernel itself fell over".
CRASH_KEYS = (
    "Unable to handle",
    "Internal error",
    "Kernel panic",
    "Oops",
    "BUG:",
    "Call trace",
    "PC is at",
    "LR is at",
    "Synchronous External Abort",
    "Unhandled fault",
    "note: vortex-init",
)

# Lines that carry the diagnosis. Both a surviving kernel and a crashed one get
# screened for these, so one dump answers "who died and what was it waiting on".
DIAG_KEYS = (
    "deferred",
    "rails",
    "msdc",
    "mmcblk",
    "mmc_host",
    "block devices",
    "udc",
    "regulator",
    "vmmc",
    "vemc",
    "probe",
    "MISSING",
    "FAILED",
    "bind ",
)


def summarize(text):
    """Print the crash evidence and the diagnostic lines, with reasons."""
    lines = [ln.rstrip() for ln in text.splitlines()]

    crashes = [ln for ln in lines if any(k in ln for k in CRASH_KEYS)]
    print("\n== crash evidence")
    if crashes:
        for ln in crashes[:25]:
            print("  " + ln[:150])
    else:
        print("  none -- the kernel survived past /init")

    print("\n== storage / probe lines")
    seen = 0
    for ln in lines:
        if any(k in ln for k in DIAG_KEYS):
            print("  " + ln[:150])
            seen += 1
            if seen >= 40:
                print("  ... (truncated)")
                break
    if seen == 0:
        print("  (none -- no init diagnostics in ramoops)")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--port", help="serial port of the live console")
    ap.add_argument("--brom", action="store_true", help="read the ramoops dump via BROM")
    ap.add_argument("--dump", default=os.path.join(REPO, "build", "ramoops.bin"))
    ap.add_argument("--seconds", type=float, default=8.0)
    ap.add_argument("--send", help="send one command to the live console")
    ap.add_argument("--fastboot", action="store_true",
                    help="put the phone into fastboot")
    ap.add_argument("--flash", help="flash a partition over BROM, e.g. boot_a")
    ap.add_argument("--file", help="image to write with --flash")
    ap.add_argument("--wait", type=int, default=30,
                    help="seconds to wait for the power-cycle window")
    ap.add_argument("--raw", action="store_true",
                    help="also print the whole recovered ramoops text")
    args = ap.parse_args()

    # Flashing over BROM: the fallback that does not need fastboot, the OS, or a
    # working gadget. It does need the phone to be power-cycled, because the
    # preloader only exposes its port for a couple of seconds after power-on.
    if args.flash:
        if not args.file:
            sys.exit("--flash needs --file <image>")
        print("== flashing over BROM")
        print("   >>> UNPLUG the cable, hold Power ~20 s, then PLUG IT BACK IN <<<")
        rc = subprocess.call(
            [sys.executable, MTK_RUN, "--no-edl", "w", args.flash,
             os.path.abspath(args.file), "--wait", str(args.wait)],
            cwd=REPO,
        )
        print(f"  rc={rc}")
        return rc

    # Fastboot first: it is the request most likely to unblock the next step, and
    # it works from either channel.
    if args.fastboot:
        port = args.port or find_console_port()
        if port and not args.brom:
            print(f"== asking the console on {port} for fastboot")
            if read_console(port, seconds=3.0, send="fb"):
                return 0
            print("  console did not answer; falling back to BROM")
        print("== booting the phone into LK (fastboot) over BROM")
        # plstage with the lk partition boots the bootloader, which on this device
        # is the fastboot stub -- the same place VOLUME UP + POWER lands.
        rc = subprocess.call(
            [sys.executable, MTK_RUN, "plstage", "--startpartition", "lk"],
            cwd=REPO,
        )
        print(f"  rc={rc}; now check:  fastboot devices")
        return rc

    if args.brom:
        rc = brom_ramoops(args.dump, args.wait)
        if rc != 0:
            print(f"  BROM read failed (rc={rc})")
            return rc
        with open(args.dump, "rb") as f:
            blob = f.read()
        text = extract_log(blob)
        summarize(text)
        if args.raw:
            print("\n== raw extract")
            print(text)
        return 0

    port = args.port or find_console_port()
    if port:
        print(f"== live console: {port}")
        if read_console(port, seconds=args.seconds, send=args.send):
            return 0
        print("== console silent, trying ramoops")

    rc = brom_ramoops(args.dump, args.wait)
    if rc != 0:
        print("  no live console and BROM failed.")
        print("  Firmware-side options: hold VOLUME UP + POWER for fastboot.")
        return rc
    with open(args.dump, "rb") as f:
        blob = f.read()
    text = extract_log(blob)
    summarize(text)
    if args.raw:
        print("\n== raw extract")
        print(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
