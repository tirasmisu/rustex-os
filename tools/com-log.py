#!/usr/bin/env python3
"""com-log.py -- capture the handset console continuously across reboots.

The console is the only instrument on this phone, and the interesting failures
(reboot, gadget drop, PID 1 panic) take the link away with them. This keeps the
port open, appends everything to one file, and re-opens the port when it
disappears so a reboot's own boot log lands in the same capture.

    python tools/com-log.py build/console.log
    # then read the tail; Ctrl-C or kill to stop.

Nothing is ever written to the phone here -- no command is sent -- because a
burst of traffic can itself trip the wedge watchdog and confuse the evidence.
"""
from __future__ import annotations

import sys
import time

try:
    import serial
except ImportError:
    sys.exit("pyserial required:  python -m pip install pyserial")

PORT = "COM9"
path = sys.argv[1] if len(sys.argv) > 1 else "build/console.log"

out = open(path, "ab", buffering=0)
port = None
was_up = False
while True:
    if port is None:
        try:
            port = serial.Serial(PORT, 115200, timeout=0.4)
            # A tick is printed into the capture so a reboot and a quiet period
            # are distinguishable when reading back.
            stamp = time.strftime("%H:%M:%S")
            out.write(f"\n===== port opened {stamp} =====\n".encode())
            was_up = True
        except Exception:
            if was_up:
                stamp = time.strftime("%H:%M:%S")
                out.write(f"\n===== port lost {stamp} =====\n".encode())
                was_up = False
            time.sleep(2)
            continue
    try:
        chunk = port.read(4096)
        if chunk:
            out.write(chunk)
    except Exception:
        if was_up:
            stamp = time.strftime("%H:%M:%S")
            out.write(f"\n===== port lost {stamp} =====\n".encode())
            was_up = False
        try:
            port.close()
        except Exception:
            pass
        port = None
        time.sleep(2)
