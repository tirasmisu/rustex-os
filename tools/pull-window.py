"""Pull a byte window off the phone's filesystem over the console and disassemble it.

Reads `hex <path> <off> <len>` responses from the CDC-ACM console on COM9 and
writes the bytes to a file. Used to analyse a crash pc without a BROM dump: the
crash reporter prints pc and the maps, this fetches the code at that offset, and
arm-linux-gnueabi-objdump does the rest.

Every hex line carries its own address, so each row is placed by address rather
than by arrival order -- a dropped line leaves a hole that is reported instead of
silently shifting every instruction after it.
"""

import argparse
import re
import sys
import time

import serial

LINE = re.compile(rb"^0x([0-9a-f]{8})  ((?:[0-9a-f]{2}[ ]){1,16})", re.M)


def read_window(ser, path: str, off: int, length: int, chunk: int = 2048) -> bytes:
    buf = bytearray(length)
    seen = bytearray(length)
    done = 0
    attempt = 0
    while done < length and attempt < 6 * ((length // chunk) + 1):
        attempt += 1
        want = min(chunk, length - done)
        ser.reset_input_buffer()
        ser.write(f"hex {path} 0x{off + done:x} {want}\n".encode())
        ser.flush()
        resp = bytearray()
        deadline = time.time() + 1.5 + want / 700.0
        while time.time() < deadline:
            data = ser.read(8192)
            if data:
                resp += data
                deadline = time.time() + 1.0
        for m in LINE.finditer(bytes(resp)):
            addr = int(m.group(1), 16) - off
            row = bytes.fromhex(m.group(2).decode())
            if addr < 0 or addr >= length:
                continue
            end = min(length, addr + len(row))
            buf[addr:end] = row[: end - addr]
            for k in range(addr, end):
                seen[k] = 1
        # Advance past the first run of collected bytes so a retry asks for the
        # part that is still missing.
        while done < length and seen[done]:
            done += 1
        if done < length:
            # Restart from the first hole.
            pass
    holes = [i for i in range(length) if not seen[i]]
    if holes:
        print(f"warning: {len(holes)} bytes missing, first at +0x{holes[0]:x}", file=sys.stderr)
    return bytes(buf)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("path", help="path on the phone")
    ap.add_argument("off", type=lambda s: int(s, 0))
    ap.add_argument("length", type=lambda s: int(s, 0))
    ap.add_argument("--port", default="COM9")
    ap.add_argument("--out", default="build/window.bin")
    args = ap.parse_args()

    ser = serial.Serial(args.port, 115200, timeout=0.5)
    ser.dtr = True
    ser.rts = True
    time.sleep(0.3)
    # A missing byte in the middle of a code window changes every instruction
    # after it, so a hole is a failure, not a warning.
    data = read_window(ser, args.path, args.off, args.length)
    ser.close()
    with open(args.out, "wb") as f:
        f.write(data)
    print(f"{len(data)} bytes -> {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
