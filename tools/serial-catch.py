#!/usr/bin/env python3
"""Catch the preloader over its COM port inside the short boot window.

libusb setup on Windows can block for many seconds, which is hopeless when the
preloader only exists for about 2.6 seconds. Opening the COM port that Windows
creates for the preloader takes milliseconds, so this polls the port list
tightly and, the moment a MediaTek port appears, runs the magic-byte handshake.
If the handshake lands, the preloader stays in download mode and the link is
stable from then on.
"""

import sys
import time

import serial
from serial.tools import list_ports

MAGIC = b"\xa0\x0a\x50\x05"
INVERTED = bytes(~b & 0xFF for b in MAGIC)
MARKERS = ("mtk", "mediatek", "preloader")


def mtk_ports():
    return [p for p in list_ports.comports()
            if any(m in (p.description or "").lower() for m in MARKERS)
            or any(m in (p.hwid or "").lower() for m in MARKERS)]


def try_handshake(port):
    t0 = time.monotonic()
    try:
        with serial.Serial(port, 115200, timeout=0.15, write_timeout=0.15) as ser:
            ser.dtr = True
            ser.rts = True
            ser.reset_input_buffer()
            ser.write(MAGIC)
            ser.flush()
            reply = ser.read(8)
        dt = (time.monotonic() - t0) * 1000
        ok = reply.startswith(INVERTED)
        print(f"    {port}: reply {reply.hex() or '(nothing)'} in {dt:.0f}ms "
              f"-> {'MATCH' if ok else 'no'}", flush=True)
        return ok
    except Exception as exc:  # noqa: BLE001
        dt = (time.monotonic() - t0) * 1000
        print(f"    {port}: open/io failed in {dt:.0f}ms: {exc}", flush=True)
        return False


def main():
    duration = float(sys.argv[1]) if len(sys.argv) > 1 else 180
    start = time.monotonic()
    attempts = 0
    print(f"serial catch for {duration:.0f}s", flush=True)
    while time.monotonic() - start < duration:
        ports = mtk_ports()
        if ports:
            for p in ports:
                attempts += 1
                eager = time.monotonic() - start
                print(f"[{eager:6.2f}s] attempt {attempts} on {p.device}", flush=True)
                if try_handshake(p.device):
                    print("    HANDSHAKE OK - preloader is waiting for us now", flush=True)
                    return 0
                if not mtk_ports():
                    print(f"    port vanished", flush=True)
                    break
        time.sleep(0.02)
    print(f"gave up after {attempts} attempts", flush=True)
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
