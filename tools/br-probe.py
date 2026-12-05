#!/usr/bin/env python3
"""Quick BROM/preloader handshake probe: does COM3 echo the inverted magic?"""
import sys
import time

import serial
from serial.tools import list_ports

MAGIC = b"\xa0\x0a\x50\x05"
INV = bytes(~b & 0xFF for b in MAGIC)


def main():
    ports = list(list_ports.comports())
    print("ports:", [(p.device, p.description, hex(p.vid or 0), hex(p.pid or 0))
                     for p in ports], flush=True)
    target = sys.argv[1] if len(sys.argv) > 1 else None
    names = [target] if target else [p.device for p in ports
                                     if p.vid == 0x0E8D]
    if not names:
        print("no MediaTek port present", flush=True)
        return 1
    for name in names:
        try:
            ser = serial.Serial(name, 115200, timeout=0.2)
        except Exception as exc:  # noqa: BLE001
            print(f"{name}: cannot open ({exc})", flush=True)
            continue
        with ser:
            ser.reset_input_buffer()
            ser.dtr = True
            ser.rts = True
            for i in range(30):
                ser.write(MAGIC)
                ser.flush()
                reply = ser.read(16)
                if reply:
                    hit = INV in reply
                    print(f"{name}: attempt {i} reply={reply.hex()} "
                          f"{'HANDSHAKE-OK' if hit else ''}", flush=True)
                    if hit:
                        return 0
                time.sleep(0.05)
        print(f"{name}: no inverted echo after 30 tries", flush=True)
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
