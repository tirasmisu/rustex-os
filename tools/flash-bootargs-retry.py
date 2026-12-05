#!/usr/bin/env python3
"""Land the bootargs fix in whatever USB window Windows gives us.

The problem this works around
-----------------------------
The change we need on flash is 12 bytes: blanking `console=tty0` so the kernel
stops powering the panel and backlight during boot. A full 8 MB boot_a write
cannot complete on this cell -- it reached 26% and the device vanished. So the
write is one 2048-byte page instead (tools/patch-bootargs-flash.py), which takes
well under a second.

The remaining obstacle is not the phone but Windows: after each DA session the
preloader COM port intermittently fails to open ("Cannot configure port", errno
13) for minutes at a time, then recovers on its own. A single-shot attempt
therefore fails at random, and a phone left un-held is a phone that is not
charging.

What this does
--------------
Loops: hold the preloader to confirm it is parked, stop the holder so the port
is free, try the single-page write, and on failure wait and try again. It stops
the moment the read-back matches. Every attempt is logged with a timestamp so
the overnight history is readable.

It never runs two holders at once and never leaves the phone un-held for longer
than a single attempt, so charging resumes between tries.

Usage
-----
    python tools\\flash-bootargs-retry.py                  # until it succeeds
    python tools\\flash-bootargs-retry.py --hours 8
    python tools\\flash-bootargs-retry.py --once
"""

import argparse
import os
import subprocess
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LOG = os.path.join(ROOT, "bootargs-retry.log")
HOLD_LOG = os.path.join(ROOT, "hold.log")
PAGE_LOG = os.path.join(ROOT, "flashpage.log")

HOLD = os.path.join(ROOT, "tools", "hold-preloader.py")
WRITE = os.path.join(ROOT, "tools", "patch-bootargs-flash.py")
IMAGE = os.path.join(ROOT, "build", "boot_a.nofb.img")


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
        subprocess.run(["taskkill", "/F", "/PID", str(pid)],
                       capture_output=True)


def hold_until_parked(timeout):
    """Run a holder and wait until it reports a real hold. True if it did."""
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
    return False


def attempt():
    """One hold-then-write cycle. Returns True if the page was written."""
    if not hold_until_parked(180):
        say("    could not park the preloader (port wedged); backing off")
        kill("hold-preloader")
        return False
    say("    preloader parked, handing the port to the DA")
    kill("hold-preloader")
    time.sleep(1.0)

    try:
        os.remove(PAGE_LOG)
    except OSError:
        pass
    proc = subprocess.run([sys.executable, "-u", WRITE, "--image", IMAGE],
                          cwd=ROOT, capture_output=True, text=True, timeout=420)
    out = (proc.stdout or "") + (proc.stderr or "")
    try:
        with open(PAGE_LOG, "w", encoding="utf-8") as fh:
            fh.write(out)
    except OSError:
        pass

    if "read-back matches" in out:
        return True
    tail = [ln for ln in out.strip().splitlines() if ln.strip()][-2:]
    say("    attempt failed: " + " | ".join(tail)[:160])
    return False


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--hours", type=float, default=8.0)
    ap.add_argument("--once", action="store_true")
    args = ap.parse_args()

    if not os.path.isfile(IMAGE):
        say(f"missing image {IMAGE}; build it with tools/patch-bootargs.py")
        return 2

    # One owner of the holder at a time.
    kill("charge-watchdog")
    kill("hold-preloader")

    end = time.monotonic() + args.hours * 3600
    n = 0
    say(f"retrying the {2048}-byte bootargs write until it lands "
        f"(up to {args.hours:g}h)")
    while time.monotonic() < end:
        n += 1
        say(f"attempt {n}")
        if attempt():
            say("WRITTEN: console=tty0 is blanked on flash; the kernel will stop "
                "powering the panel at boot")
            say("    next boot should survive and the kernel will charge at the "
                "full configured current")
            kill("hold-preloader")
            return 0
        if args.once:
            break
        time.sleep(20)

    say(f"gave up after {n} attempt(s); nothing was written")
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
