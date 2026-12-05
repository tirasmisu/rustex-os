"""Small console driver for the Vortex USB CDC-ACM port.

The phone presents a bidirectional console on COM9 at 115200. Every diagnostic
tool here needs the same three things: open the port once, send a line, and
collect output until it goes quiet. Doing that inline in every script produced a
different timeout bug in each one.
"""

import sys
import time

import serial

PORT = "COM9"
BAUD = 115200


class Console:
    def __init__(self, port: str = PORT, baud: int = BAUD):
        self.ser = serial.Serial(port, baud, timeout=0.4)
        self.ser.dtr = True
        self.ser.rts = True
        time.sleep(0.3)
        self.drain()

    def drain(self, quiet: float = 1.2, limit: float = 30.0) -> int:
        """Discard whatever is already buffered.

        The tty keeps filling with the periodic status line while nobody is
        listening, so on open the port holds minutes of backlog. Reading a
        command's answer without draining first returns that backlog instead and
        makes every reply look empty and stale.

        Do NOT call `reset_input_buffer()` here. On Windows that is
        `PurgeComm(PURGE_RXCLEAR)`, and purging this CDC-ACM gadget a few times
        wedges the port for good:

            ClearCommError failed (PermissionError(13, 'The device does not
            recognize the command.'))

        The phone stays healthy and keeps painting, but every read and write
        fails until it power-cycles. Plain reads discard the backlog just as
        well, so that is all this does.
        """
        total = 0
        deadline = time.time() + limit
        last = time.time()
        while time.time() < deadline:
            data = self.ser.read(8192)
            if data:
                total += len(data)
                last = time.time()
            elif time.time() - last > quiet:
                break
        return total

    def cmd(self, line, wait: float = 3.0, settle: float = 0.8) -> str:
        if isinstance(line, str):
            line = line.encode()
        self.drain(quiet=0.5, limit=10.0)
        self.ser.write(line + b"\n")
        self.ser.flush()
        buf = bytearray()
        deadline = time.time() + wait
        last = time.time()
        while time.time() < deadline:
            data = self.ser.read(8192)
            if data:
                buf += data
                last = time.time()
            elif time.time() - last > settle:
                break
        return buf.decode("utf-8", "replace")

    def close(self):
        try:
            self.ser.close()
        except Exception:
            pass


def clean(text: str, echo: str = "") -> list:
    """Drop the command echo and the periodic VX battery lines."""
    out = []
    for ln in text.splitlines():
        s = ln.strip("\r")
        if echo and s.strip() == echo.strip():
            continue
        if s.startswith("VX ") and ("Charging" in s or "Discharging" in s):
            continue
        out.append(s)
    return out


def main() -> int:
    c = Console()
    for arg in sys.argv[1:]:
        print(f"### {arg}")
        for ln in clean(c.cmd(arg, wait=float(4)), echo=arg):
            if ln.strip():
                print("  " + ln)
    c.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
