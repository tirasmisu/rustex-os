#!/usr/bin/env python3
"""Charge the phone overnight, unattended, and leave a readable record.

The shape of the problem
------------------------
The cell is too flat to survive a boot: the kernel's bring-up transient sags
the rail, the PMIC resets, and the preloader starts again. So there are only
two states worth being in:

    HELD      the preloader is parked in download mode: the CPU never runs, no
              display, no USB enumeration beyond the preloader itself, and the
              PMIC charges undisturbed. This is the only state that reliably
              adds charge on a flat cell.

    BOOTED    the cell finally has enough margin for the kernel. Charging is
              then handled by the kernel with the DTB limits (1500 mA
              configured), which is faster, but it must actually stay up.

Overnight we want HELD almost all of the time, with a few short probes to find
out when BOOTED becomes possible. Each probe costs ~90 s of charging, so a
handful across the night is cheap.

Why probing is safe here
------------------------
Releasing the hold does not replug anything. The preloader is already resident
and simply proceeds to hand off, so its USB device cannot legitimately
re-appear. If VID_0E8D comes back, the PMIC reset. That is the discriminator
this whole script rests on -- the same one tools/boot-survival-test.py uses.

Sampling without spawning PowerShell
------------------------------------
Presence is read from list_ports.comports(), which enumerates live PnP devices
and carries the VID/PID in .hwid. A PowerShell PnP query costs ~1 s per call,
which is far too much for a 0.5 s sampler held open for 90 s. list_ports is a
plain registry/SetupAPI read and costs microseconds.

What it deliberately does not do
--------------------------------
It never opens the COM port while holding: the holder owns it exclusively.
During a probe the holder is stopped first, and the probe only observes
enumeration, never the port itself. Nothing is ever written to flash.

Usage
-----
    python tools\\overnight-charge.py                  # 8 h, probes from 1 h
    python tools\\overnight-charge.py --hours 6
    python tools\\overnight-charge.py --status         # read the record, exit
"""

import argparse
import os
import subprocess
import sys
import time
from serial.tools import list_ports

ROOT = r"C:\Users\edu09\Documents\VortexOS"
HOLD_SCRIPT = "tools\\hold-preloader.py"
LOG = os.path.join(ROOT, "overnight.log")
STATUS = os.path.join(ROOT, "overnight-status.txt")
HOLD_LOG = os.path.join(ROOT, "hold.log")

# Probe at these minute marks. Front-loaded once an hour, then settling back:
# early probes only fail, and the cell needs uninterrupted charge more than it
# needs another data point.
SCHEDULE_MIN = [60, 120, 180, 240, 300, 360, 420, 480]

PROBE_WATCH = 90.0      # seconds to watch for a reset after releasing
SAMPLE_EVERY = 0.5
HOLD_CHUNK = 7200       # the holder's own lifetime argument


# --------------------------------------------------------------------------
# process control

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


def holders():
    return _pids("hold-preloader")


def kill(pids):
    for pid in pids:
        subprocess.run(["taskkill", "/F", "/PID", str(pid)],
                       capture_output=True)


def spawn_holder():
    """Start a detached holder whose output appends to hold.log."""
    return subprocess.Popen(
        [sys.executable, "-u", HOLD_SCRIPT, str(HOLD_CHUNK)],
        cwd=ROOT,
        stdout=open(HOLD_LOG, "a", encoding="utf-8"),
        stderr=open(os.path.join(ROOT, "hold-err.log"), "a", encoding="utf-8"),
        creationflags=getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0)
        | getattr(subprocess, "DETACHED_PROCESS", 0),
        close_fds=True,
    )


# --------------------------------------------------------------------------
# usb observation

def sample():
    """Which of our two devices are enumerated right now.

    "MTK" is the preloader (and BROM); "GADGET" is our own ACM gadget
    (0525:a4a7) which only appears once the kernel reaches configfs.
    """
    seen = set()
    for port in list_ports.comports():
        hwid = (port.hwid or "").upper()
        desc = (port.description or "").lower()
        if "VID:PID=0E8D" in hwid:
            seen.add("MTK")
        elif "VID:PID=0525" in hwid:
            seen.add("GADGET")
        elif "mediatek" in desc or "preloader" in desc:
            seen.add("MTK")
    return seen


def wait_MTK(timeout):
    """Block until the preloader enumerates, or time out. True if it did."""
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if "MTK" in sample():
            return True
        time.sleep(SAMPLE_EVERY)
    return False


# --------------------------------------------------------------------------
# logging

def say(msg, to_status=None):
    """Log a line, and optionally a plain-English one to the status record.

    A msg of None means "status only": the status file is the human-facing
    summary, so it gets terse one-liners while the log keeps the narration.
    """
    if msg is not None:
        line = f"[{time.strftime('%H:%M:%S')}] {msg}"
        print(line, flush=True)
        try:
            with open(LOG, "a", encoding="utf-8") as fh:
                fh.write(line + "\n")
        except OSError:
            pass
    if to_status:
        try:
            with open(STATUS, "a", encoding="utf-8") as fh:
                fh.write(to_status + "\n")
        except OSError:
            pass


def reset_status(header):
    try:
        with open(STATUS, "w", encoding="utf-8") as fh:
            fh.write(header + "\n" + "=" * len(header) + "\n\n")
    except OSError:
        pass


def show_status():
    try:
        with open(STATUS, "r", encoding="utf-8") as fh:
            print(fh.read(), end="")
    except OSError:
        print("no overnight-status.txt yet: the overnight run has not probed.")
    return 0


# --------------------------------------------------------------------------
# the two states

def _hold_log_size():
    try:
        return os.path.getsize(HOLD_LOG)
    except OSError:
        return 0


def holds_recorded_since(offset):
    """True if a new 'held on' line appeared in hold.log after byte `offset`.

    Presence of the preloader device is *not* proof of a hold: the phone
    enumerates whether or not anyone is holding it, and the wedge state leaves
    the node bound while the port refuses to open. Only the holder's own
    "held on <port>" line means the link was actually taken.
    """
    try:
        with open(HOLD_LOG, "r", encoding="utf-8", errors="replace") as fh:
            fh.seek(offset)
            fresh = fh.read()
    except OSError:
        return False
    return "held on" in fresh


def ensure_held(timeout=120):
    """Get to a single live holder that has really taken the port."""
    pids = holders()
    if len(pids) > 1:
        kill(pids[1:])
        pids = pids[:1]
    before = _hold_log_size()
    if not pids:
        try:
            proc = spawn_holder()
            say(f"holder spawned (pid {proc.pid})")
        except Exception as exc:  # noqa: BLE001
            say(f"holder spawn failed: {exc}")
            return False
    else:
        # A holder that is already running may have taken the port before we
        # looked, so accept its existing hold rather than waiting for a new line.
        if "held" in tail_hold_state():
            return True

    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if holds_recorded_since(before) or "holding" in tail_hold_state():
            return True
        time.sleep(1.0)
    return False


def tail_hold_state():
    """Last few lines of hold.log, for a coarse 'is it holding' read."""
    try:
        with open(HOLD_LOG, "r", encoding="utf-8", errors="replace") as fh:
            return "".join(fh.readlines()[-3:])
    except OSError:
        return ""


def probe():
    """Release the hold and see whether the cell can carry a boot.

    Returns ("booted"|"collapsed"|"absent", detail).
    """
    t0 = time.monotonic()
    kill(holders())
    time.sleep(3)          # let the OS release the port before the hand-off

    gadget_at = None
    reset_at = None
    first = sample()
    if "MTK" not in first:
        say("    released; preloader already gone -> hand-off in progress")

    end = t0 + PROBE_WATCH
    while time.monotonic() < end:
        seen = sample()
        if "GADGET" in seen and gadget_at is None:
            gadget_at = time.monotonic() - t0
            say(f"    +{gadget_at:.1f}s  gadget enumerated (0525:a4a7)")
        if "MTK" in seen:
            reset_at = time.monotonic() - t0
            break
        time.sleep(SAMPLE_EVERY)

    if reset_at is not None:
        return "collapsed", reset_at
    if gadget_at is not None:
        return "booted", gadget_at
    return "booted", None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--hours", type=float, default=8.0,
                    help="how long to run before reporting")
    ap.add_argument("--first-probe", type=float, default=60.0,
                    help="minutes of undisturbed charging before probe 1")
    ap.add_argument("--status", action="store_true",
                    help="print overnight-status.txt and exit")
    args = ap.parse_args()

    if args.status:
        return show_status()

    # The watchdog would fight this script for ownership of the holder: it
    # restarts one exactly when a probe stops it. Stand it down.
    kill(_pids("charge-watchdog"))

    reset_status(f"overnight charge run, started {time.strftime('%Y-%m-%d %H:%M')}"
                 f" for {args.hours:g}h")
    say(f"starting: hold {args.first_probe:.0f} min, then probes")

    start = time.monotonic()
    end = start + args.hours * 3600

    if not ensure_held():
        say("PHONE NOT PRESENT: plug it into the PC; retrying every 30 s")
        if not wait_MTK(30) and not ensure_held(30):
            say("still absent -- exiting so this does not fail silently")
            return 2
    say("held (preloader parked, charging)")
    say(f"    hold: {'present' if 'MTK' in sample() else 'NOT present'}",
        f"held from {time.strftime('%H:%M')}")

    schedule = [m for m in SCHEDULE_MIN if m >= args.first_probe]
    if not schedule or schedule[0] > args.first_probe:
        schedule = [args.first_probe] + schedule

    probes = 0
    outcome = "held"
    for mark in schedule:
        target = start + mark * 60
        if target > end:
            break
        # Sleep in chunks; if the phone disappears, say so but keep the hold.
        while time.monotonic() < target:
            nap = min(60.0, target - time.monotonic())
            time.sleep(max(0.5, nap))
        if "MTK" not in sample():
            if not ensure_held(30):
                say("    phone not enumerating at probe time; skipping probe")
                continue

        probes += 1
        p0 = time.monotonic()
        outcome, detail = probe()
        elapsed = time.monotonic() - p0

        if outcome == "collapsed":
            say(f"probe {probes} at +{mark:.0f} min: COLLAPSED after "
                f"{detail:.1f}s -> re-holding")
            say(None, f"probe {probes:2d}  +{mark:3.0f} min  "
                      f"reset after {detail:5.1f}s  (still short)")
            if not ensure_held(60):
                say("    re-hold FAILED: phone not enumerating", )
                say(None, "  !! re-hold failed -- phone is looping")
            else:
                say(f"    re-held ({elapsed:.0f}s of charging lost)")
        else:
            g = f" gadget at +{detail:.1f}s" if detail else " silent (gadget off)"
            say(f"probe {probes} at +{mark:.0f} min: BOOTED{g}")
            say(None, f"probe {probes:2d}  +{mark:3.0f} min  BOOTED{g}")
            say("  -> the cell is above the brownout threshold; kernel charging")
            break

    left = end - time.monotonic()
    if outcome == "booted":
        # Kernel is running. Watch that it stays up rather than assuming it.
        say("watching that the boot holds")
        while time.monotonic() < end:
            time.sleep(min(60.0, max(1.0, end - time.monotonic())))
            if "MTK" in sample():
                say("RESET: the preloader came back after booting -> re-holding")
                say(None, "  !! boot collapsed after surviving; re-held")
                ensure_held(60)
                break
        else:
            say("boot held to the end of the run")
            say(None, f"  final state: BOOTED at {time.strftime('%H:%M')}")
    else:
        say(f"run finished: {probes} probe(s), never booted -- still charging")
        say(None, f"  final state: HELD after {probes} probe(s) at "
                  f"{time.strftime('%H:%M')}")
        say(None, "  -> next: release the hold in the morning and read the battery")

    say("done")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
