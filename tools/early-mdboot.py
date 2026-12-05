"""Fire mdboot the instant the VortexOS console enumerates.

Every modem start we have tried so far happened ~70 s into boot. Stock's mdinit
starts the modem at 11.8 s on a cold baseband, and a *restart* of mdinit on stock
reproduces our exact failure (stuck at wait-hs2). So the start moment is a real
variable. This script minimises it: it polls COM9 and writes the command on the
first successful open, with no draining delay first.
"""
import sys
import time

import serial

sys.path.insert(0, "tools")
from vxconsole import clean  # noqa: E402

PORT, BAUD = "COM9", 115200


def main() -> int:
    deadline = time.time() + 120
    while time.time() < deadline:
        try:
            ser = serial.Serial(PORT, BAUD, timeout=0.3)
        except Exception:
            time.sleep(0.2)
            continue
        # Opened: send immediately, before any draining.
        t0 = time.time()
        ser.dtr = True
        ser.rts = True
        ser.write(b"mdboot\n")
        ser.flush()
        print(f"sent mdboot at t+{t0:.1f}s after open", flush=True)

        buf = bytearray()
        last = time.time()
        while time.time() < t0 + 75:
            data = ser.read(8192)
            if data:
                buf += data
                last = time.time()
        text = buf.decode("utf-8", "replace")
        for ln in clean(text):
            s = ln.strip()
            if s:
                print("  " + s[:190])
        ser.close()
        return 0
    print("console never enumerated")
    return 1


if __name__ == "__main__":
    sys.exit(main())
