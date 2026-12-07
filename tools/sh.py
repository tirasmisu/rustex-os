#!/usr/bin/env python3
"""sh.py -- run one or more shell commands on the handset over the USB-serial console.

The console is the only instrument on this phone and it is fragile: a burst of
output can trip the wedge watchdog, so this prints at most a few hundred lines and
never loops. Keep each call to a handful of short commands.

    python tools/sh.py "wc -l /tmp/logd.log" "grep -c 10011 /tmp/logd.log"
    python tools/sh.py --wait 12 "grep -n network_change /tmp/logd.log"

Why pyserial rather than com.ps1: PowerShell's -File array binding joins the
commands with commas, which the device shell then treats as one bad command.
"""
from __future__ import annotations

import argparse
import sys
import time

try:
    import serial
except ImportError:
    sys.exit("pyserial required:  python -m pip install pyserial")

MARK = "VX"


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("commands", nargs="+")
    ap.add_argument("--port", default="COM9")
    ap.add_argument("--wait", type=float, default=6.0)
    ap.add_argument("--max-lines", type=int, default=120)
    args = ap.parse_args(argv)

    s = serial.Serial(args.port, 115200, timeout=0.3)
    try:
        time.sleep(0.8)
        s.reset_input_buffer()
        s.write(b"\r")
        s.flush()
        time.sleep(0.6)
        s.reset_input_buffer()

        for c in args.commands:
            s.write(c.encode() + b"\r")
            s.flush()
            t0 = time.time()
            out = b""
            while time.time() - t0 < args.wait:
                out += s.read(8192)
            text = out.decode("utf8", "replace").replace("\r", "")
            # The console alternately echoes the command as the prompt prefix
            # "VX> cmd"; drop the echo and the periodic battery line, keep the rest.
            lines = []
            for line in text.split("\n"):
                t = line.strip()
                if not t or t.endswith(c) and len(t) <= len(c) + 6:
                    continue
                if t.startswith(MARK + " ") and " cap=" in t:
                    continue
                lines.append(t)
            print("$ " + c)
            for t in lines[: args.max_lines]:
                print("   " + t[:200])
            if len(lines) > args.max_lines:
                print(f"   ... ({len(lines) - args.max_lines} more lines suppressed)")
    finally:
        s.close()
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
