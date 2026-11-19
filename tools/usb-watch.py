#!/usr/bin/env python3
"""Log every USB appearance of the phone, so "it stayed up" is evidence.

Why this exists
---------------
Our charging stub compiles the USB gadget out on purpose: a phone that has
booted it presents *nothing* on USB. That makes silence the success signal, but
silence is also what a phone that is simply off looks like, so a one-off glance
cannot tell the two apart. A few minutes of silence after a boot that used to
reset every ~20 s is good evidence; a written record over hours is proof.

Anything that appears is a reset: the preloader (0E8D) coming back means the PMIC
dropped and the SoC restarted. So the log is a list of failures with timestamps,
and the gaps between them are uptime.

Usage
-----
    python tools\\usb-watch.py                  # 8 hours
    python tools\\usb-watch.py --hours 2
    python tools\\usb-watch.py --status         # summarise the existing log
"""

import argparse
import os
import time
from serial.tools import list_ports

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LOG = os.path.join(ROOT, "usb-watch.log")


def sample():
    seen = set()
    for p in list_ports.comports():
        hwid = (p.hwid or "").upper()
        if "VID:PID=0E8D" in hwid:
            seen.add("MTK")
        elif "VID:PID=0525" in hwid:
            seen.add("GADGET")
    return seen


def say(msg):
    line = f"[{time.strftime('%Y-%m-%d %H:%M:%S')}] {msg}"
    print(line, flush=True)
    try:
        with open(LOG, "a", encoding="utf-8") as fh:
            fh.write(line + "\n")
    except OSError:
        pass


def status():
    try:
        with open(LOG, "r", encoding="utf-8", errors="replace") as fh:
            lines = [ln.rstrip() for ln in fh if ln.strip()]
    except OSError:
        print("no usb-watch.log yet")
        return 0
    appears = [ln for ln in lines if "APPEARED" in ln]
    clear = [ln for ln in lines if "CLEAR" in ln]
    print(f"{len(appears)} appearance(s), {len(clear)} clear stretch(es)")
    for ln in lines[-12:]:
        print("  " + ln)
    return 0


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--hours", type=float, default=8.0)
    ap.add_argument("--interval", type=float, default=2.0)
    ap.add_argument("--status", action="store_true")
    args = ap.parse_args()
    if args.status:
        return status()

    say(f"watching USB for {args.hours:g}h (a phone on the stub is silent: "
        "no device is the good state)")
    end = time.monotonic() + args.hours * 3600
    last = sample()
    up_since = time.monotonic() if not last else None
    if last:
        say(f"starting PRESENT: {', '.join(sorted(last))}")
        up_since = time.monotonic()
    else:
        say("CLEAR at start: no MediaTek device (stub running or phone off)")

    while time.monotonic() < end:
        time.sleep(args.interval)
        now = sample()
        if now and not last:
            if up_since is not None:
                quiet = time.monotonic() - up_since
                say(f"APPEARED {', '.join(sorted(now))} after {quiet:.0f}s quiet "
                    "-> a reset")
            else:
                say(f"APPEARED {', '.join(sorted(now))} -> a reset")
            up_since = time.monotonic()
        elif not now and last:
            quiet = time.monotonic() - up_since if up_since else 0.0
            say(f"gone again after {quiet:.0f}s present")
            up_since = time.monotonic()
        elif not now and up_since is not None:
            quiet = time.monotonic() - up_since
            # One line every 30 minutes is enough to prove the stretch is real
            # without filling the file.
            if quiet > 60 and int(quiet) % 1800 < args.interval:
                say(f"CLEAR for {quiet / 60:.0f} min (no reset)")
        last = now
    say("watcher finished")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
