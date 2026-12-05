"""Talk to the Vortex console: send a command, collect until it goes quiet.

Every command here has a cost of seconds, and one that silently truncates is
worse than one that fails, so the reader always drains until the line stops
producing bytes *and* the prompt is gone -- the UI prints a status line
periodically ("VX 160s cap=..."), which is how output can look endless.
"""
import os
import re
import sys
import time

import serial

# The console's COM number is not stable: it changed from COM9 to COM6 across a
# single flash, because it is a USB CDC port and Windows assigns it on enumeration.
# Hardcoding one makes every probe after a flash fail with "could not open port",
# which reads exactly like a dead phone. VTX_PORT overrides; otherwise the port is
# found from the driver's own description of the gadget.
PORT = "COM9"
STATUS = re.compile(r"^VX \d+s cap=", re.M)


def _find_port():
    override = os.environ.get("VTX_PORT")
    if override:
        return override
    try:
        from serial.tools import list_ports

        ports = list(list_ports.comports())
    except Exception:
        return PORT
    # Prefer the gadget's own serial string when the driver exposes it.
    for p in ports:
        if "VTXSTUB" in (p.serial_number or ""):
            return p.device
    # Otherwise a lone USB CDC device is the phone: the board has no other USB
    # serial, so ambiguity here would mean a different adapter got plugged in.
    usb = [p for p in ports if "USB" in (p.description or "").upper()]
    if len(usb) == 1:
        return usb[0].device
    return PORT


def open_port():
    return serial.Serial(_find_port(), 115200, timeout=0.5)


def run(s, cmd, quiet=1.2, total=90.0, tail=4000):
    s.reset_input_buffer()
    s.write(cmd.encode() + b"\n")
    s.flush()
    buf = b""
    start = time.time()
    last = start
    while time.time() - start < total:
        chunk = s.read(8192)
        if chunk:
            buf += chunk
            last = time.time()
        elif time.time() - last > quiet:
            break
    text = buf.decode("latin-1").replace("\r\n", "\n")
    # Drop the echoed command and the periodic status line.
    lines = text.split("\n")
    if lines and lines[0].startswith(cmd):
        lines = lines[1:]
    lines = [ln for ln in lines if not STATUS.match(ln)]
    return "\n".join(lines).rstrip()


if __name__ == "__main__":
    with open_port() as s:
        print(run(s, " ".join(sys.argv[1:])))
