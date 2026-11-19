#!/usr/bin/env python3
"""Keep exactly one preloader holder running, and log its progress.

Why this exists
---------------
The holder is the only thing standing between this phone and a brownout boot
loop, and it has died silently three times in one evening: twice from bugs in
its own port handling, and once because a hand-run command killed it. Every
death looked identical from the outside -- the phone stayed on the cable,
reporting nothing, while it went back to resetting every ~20 s and lost charge
instead of gaining it.

Nothing else in this repo watches the holder. tools/hold-preloader.py reports
every 60 s *while it is alive*, so its silence is ambiguous: it means either
"holding fine" or "dead 40 minutes ago". This supervisor removes that ambiguity
by checking the process itself and restarting it, and by recording a heartbeat
that a human can read.

What it deliberately does not do
--------------------------------
It never opens the COM port. The holder owns that port exclusively, and two
readers would fight over the ~2.6 s window. This process only inspects the
process table and restarts the child, so the hold itself stays in one place.

Usage
-----
    python tools\\charge-watchdog.py                 # 2 hours, 3 min checks
    python tools\\charge-watchdog.py --hours 8
    python tools\\charge-watchdog.py --check --once   # report state and exit
"""

import argparse
import subprocess
import sys
import time

ROOT = r"C:\Users\edu09\Documents\VortexOS"
HOLD_SCRIPT = "tools\\hold-preloader.py"
LOG = ROOT + r"\hold.log"
WATCH_LOG = ROOT + r"\watchdog.log"

PS_LIST = ("Get-CimInstance Win32_Process -Filter \"Name='python.exe'\" | "
           "Where-Object { $_.CommandLine -match 'hold-preloader' } | "
           "ForEach-Object { $_.ProcessId }")


def holders():
    """PIDs of running holder processes."""
    try:
        out = subprocess.run(["powershell", "-NoProfile", "-Command", PS_LIST],
                             capture_output=True, text=True, timeout=25).stdout
    except Exception:  # noqa: BLE001
        return []
    return [int(x) for x in out.split() if x.strip().isdigit()]


def hold_log_tail(n=3):
    """Last meaningful lines of the holder's log, for the heartbeat."""
    try:
        with open(LOG, "r", encoding="utf-8", errors="replace") as fh:
            lines = [ln.rstrip() for ln in fh if ln.strip()]
    except OSError:
        return "(no log)"
    keep = [ln for ln in lines if "still holding" in ln or "held on" in ln
            or "reset" in ln]
    return " | ".join(keep[-n:]) if keep else "(log has no progress lines)"


def spawn():
    """Start a detached holder with its output captured to hold.log."""
    return subprocess.Popen(
        [sys.executable, "-u", HOLD_SCRIPT, "7200"],
        cwd=ROOT,
        stdout=open(LOG, "a", encoding="utf-8"),
        stderr=open(ROOT + r"\hold-err.log", "a", encoding="utf-8"),
        creationflags=getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0)
        | getattr(subprocess, "DETACHED_PROCESS", 0),
        close_fds=True,
    )


def say(msg):
    stamp = time.strftime("%H:%M:%S")
    line = f"[{stamp}] {msg}"
    print(line, flush=True)
    try:
        with open(WATCH_LOG, "a", encoding="utf-8") as fh:
            fh.write(line + "\n")
    except OSError:
        pass


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--hours", type=float, default=2.0)
    ap.add_argument("--interval", type=float, default=180,
                    help="seconds between checks")
    ap.add_argument("--check", action="store_true",
                    help="report state without changing anything")
    ap.add_argument("--once", action="store_true",
                    help="with --check, exit after one report")
    args = ap.parse_args()

    if args.check:
        pids = holders()
        print(f"holders: {pids or 'none'}")
        print(f"last: {hold_log_tail()}")
        if args.once:
            return 0
        hours = args.hours
    else:
        hours = args.hours
        say(f"watchdog starting for {hours:g}h, checking every "
            f"{args.interval:.0f}s")

    end = time.monotonic() + hours * 3600
    restarts = 0
    while time.monotonic() < end:
        pids = holders()
        if not pids:
            restarts += 1
            say(f"no holder running -> restarting (#{restarts})")
            try:
                proc = spawn()
                say(f"spawned pid {proc.pid}")
            except Exception as exc:  # noqa: BLE001
                say(f"spawn failed: {exc}")
        elif len(pids) > 1:
            # More than one holder fights over the same port and both lose.
            keep = pids[0]
            say(f"{len(pids)} holders running {pids}; keeping {keep}")
            for pid in pids[1:]:
                subprocess.run(["taskkill", "/F", "/PID", str(pid)],
                               capture_output=True)
        else:
            say(f"holder {pids[0]} alive: {hold_log_tail(1)}")
        time.sleep(args.interval)

    say(f"watchdog finished after {hours:g}h, {restarts} restart(s)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
