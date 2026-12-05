"""Minimal console access that never issues a USB control request it can't undo.

`vxconsole.Console.drain()` calls `serial.reset_input_buffer()`, which on Windows
becomes `PurgeComm(PURGE_RXCLEAR)`. Against a CDC-ACM gadget that is enough to
wedge the port: after a few purges the host reports

    ClearCommError failed (PermissionError(13, 'The device does not recognize
    the command.'))

even though the phone is healthy and still painting its UI. Once that happens
the port stays dead until the phone power-cycles (which re-enumerates USB).

So: read with plain `read()` and a timeout, throw the bytes away, and never call
reset_input_buffer / flush / PurgeComm. Everything here is just read+write.
"""
import time

import serial

PORT = "COM9"
BAUD = 115200


def _open(port=PORT, baud=BAUD):
    ser = serial.Serial()
    ser.port = port
    ser.baudrate = baud
    ser.timeout = 0.3
    ser.write_timeout = 2.0
    # Do NOT assign dtr/rts. Each open() with those toggled pokes the CDC line
    # state, and doing that on every command is what wedges this gadget: the
    # port starts failing with ClearCommError (error 31) after a handful of
    # open/close cycles while the phone is perfectly healthy. Open, talk, close.
    ser.open()
    return ser


class Session:
    """One port handle for many commands.

    Opening and closing a CDC-ACM port per command is both slow and the thing
    that kills it; a real terminal holds the handle. Every command here goes
    down the same open port.
    """

    def __init__(self, port=PORT, baud=BAUD):
        self.ser = _open(port, baud)
        quiet(self.ser, 0.3)

    def cmd(self, line, wait=4.0, settle=0.7):
        if isinstance(line, str):
            line = line.encode()
        self.ser.write(line + b"\r\n")
        self.ser.flush()
        buf = bytearray()
        deadline = time.time() + wait
        last = time.time()
        while time.time() < deadline:
            d = self.ser.read(8192)
            if d:
                buf += d
                last = time.time()
            elif time.time() - last > settle:
                break
        return buf.decode("utf-8", "replace").replace("\r", "")

    def value(self, path, wait=4.0):
        """First payload line of `cat <path>`, skipping the echo and status."""
        r = self.cmd("cat " + path, wait=wait)
        for ln in r.splitlines():
            s = ln.strip()
            if s and not s.startswith("cat ") and not s.startswith("VX "):
                return s
        return ""

    def close(self):
        try:
            self.ser.close()
        except Exception:
            pass

    def __enter__(self):
        return self

    def __exit__(self, *a):
        self.close()


def quiet(ser, secs=0.4):
    """Read and discard for `secs` using read() only -- no purging."""
    end = time.time() + secs
    while time.time() < end:
        ser.read(4096)


def cmd(line, wait=4.0, settle=0.7, port=PORT, baud=BAUD):
    ser = _open(port, baud)
    try:
        quiet(ser, 0.35)
        if isinstance(line, str):
            line = line.encode()
        ser.write(line + b"\r\n")
        ser.flush()          # flush() drains our own TX buffer only, no purge
        buf = bytearray()
        deadline = time.time() + wait
        last = time.time()
        while time.time() < deadline:
            d = ser.read(8192)
            if d:
                buf += d
                last = time.time()
            elif time.time() - last > settle:
                break
        return buf.decode("utf-8", "replace").replace("\r", "")
    finally:
        try:
            ser.close()
        except Exception:
            pass


def alive(port=PORT, baud=BAUD, secs=0.4):
    """True if any bytes are arriving (the VX status line prints every ~10 s)."""
    try:
        ser = _open(port, baud)
    except Exception:
        return None
    try:
        buf = bytearray()
        end = time.time() + secs
        while time.time() < end:
            d = ser.read(4096)
            if d:
                buf += d
                break
        return bytes(buf)
    except Exception:
        return None
    finally:
        try:
            ser.close()
        except Exception:
            pass


if __name__ == "__main__":
    import sys
    for a in sys.argv[1:]:
        print(f"### {a}")
        print(cmd(a))
