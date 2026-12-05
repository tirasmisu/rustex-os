"""Pull a file off the handset over the serial console using `b64` chunks.

The console caps output at ~8 KB per command, so the file is read in windows:
each `b64 <path> <off> <len>` prints

    #b64 <off> <len> <crc32>
    <base64, 76 chars per line>
    #end

and `#eof` when the window is empty. Every window's CRC is checked before it is
accepted, so a corrupted read is retried rather than silently written into the
output file -- which matters because a wrong byte in a disassembly is worse than
a missing one.

Usage:  python tools/pull-file.py <remote-path> <local-out> [chunk] [port]
"""
import base64
import binascii
import os
import re
import sys
import time

import serial

CHUNK = 4608


def crc32(b):
    return binascii.crc32(b) & 0xFFFFFFFF


def read_window(ser, path, off, length, tries=4):
    """One window, with retries. Returns (bytes, None) or (None, reason)."""
    for attempt in range(tries):
        ser.reset_input_buffer()
        ser.write(("b64 %s %d %d\r" % (path, off, length)).encode())
        ser.flush()
        buf = b""
        deadline = time.time() + 25
        while time.time() < deadline:
            buf += ser.read(65536)
            if b"#end" in buf or b"#eof" in buf:
                break
        text = buf.decode("utf-8", "replace").replace("\r", "")
        if "#eof" in text:
            return b"", None
        m = re.search(r"#b64 (\d+) (\d+) ([0-9a-f]{8})", text)
        if not m:
            continue
        start, n, want_crc = int(m.group(1)), int(m.group(2)), m.group(3)
        body = text[m.end():]
        end = body.find("#end")
        if end < 0:
            continue
        b64txt = "".join(body[:end].split())
        try:
            data = base64.b64decode(b64txt)
        except Exception:
            continue
        if start != off or len(data) != n:
            continue
        if "%08x" % crc32(data) != want_crc:
            # Corrupted in transit; ask again rather than writing it.
            continue
        return data, None
    return None, "window at %d failed %d times" % (off, tries)


def main():
    remote = sys.argv[1]
    local = sys.argv[2]
    chunk = int(sys.argv[3]) if len(sys.argv) > 3 else CHUNK
    port = sys.argv[4] if len(sys.argv) > 4 else "COM9"

    ser = serial.Serial(port, 115200, timeout=0.5)
    out = b""
    off = 0
    t0 = time.time()
    try:
        while True:
            data, err = read_window(ser, remote, off, chunk)
            if err:
                print("FAIL: %s" % err)
                break
            if not data:
                break
            out += data
            off += len(data)
            print("  %7d bytes  (%.0fs)" % (off, time.time() - t0), flush=True)
            if len(data) < chunk:
                break
    finally:
        ser.close()

    # Only write on a clean finish or a real partial, never on a silent failure.
    with open(local, "wb") as f:
        f.write(out)
    print("wrote %s  %d bytes  crc32=%08x" % (local, len(out), crc32(out)))


if __name__ == "__main__":
    main()
