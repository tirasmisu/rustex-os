#!/usr/bin/env python3
"""Pull a whole file off the phone over the serial console.

`cat` in the console stops at 512 bytes on purpose, and the files that matter
now -- /proc/ccci_dump, /dev/kmsg -- are hundreds of kilobytes. The console has
a `dump <path> [off] [len]` command that brackets a bounded slice with markers,
so this walks the file in slices and glues them together. The byte count in the
end marker is what says whether a short read was the end of the file or a lost
chunk.
"""
import argparse
import re
import sys
import time

import serial

PORT = "COM9"
BAUD = 115200
CHUNK = 32768

BEGIN = re.compile(rb"--- begin (\S+) ---\r?\n")
END = re.compile(rb"\r?\n--- end (\S+) (\d+) ---\r?\n")


def pull(ser, path, start=0, limit=None, chunk=CHUNK, verbose=True, sink=None):
    out = bytearray()
    off = start
    stalls = 0
    while limit is None or len(out) < limit:
        want = chunk if limit is None else min(chunk, limit - len(out))
        cmd = ("dump %s %d %d\n" % (path, off, want)).encode()
        ser.reset_input_buffer()
        ser.write(cmd)
        ser.flush()

        buf = bytearray()
        deadline = time.time() + 40 + want / 2500.0
        while time.time() < deadline:
            data = ser.read(65536)
            if data:
                buf += data
                if END.search(buf):
                    break
            else:
                time.sleep(0.05)
        m = BEGIN.search(buf)
        e = END.search(buf)
        if not m or not e:
            stalls += 1
            if verbose:
                print("  no markers @%d (%d bytes seen), %d/3" % (off, len(buf), stalls), file=sys.stderr)
            if stalls >= 3:
                break
            continue
        body = buf[m.end():e.start()]
        n = int(e.group(2))
        # The console echoes the command, and the periodic status line can land
        # inside the slice; neither is part of the file. A slice that came up short
        # is retried rather than spliced in, because one lost byte shifts the rest.
        if len(body) < n:
            stalls += 1
            if verbose:
                print("  short slice @%d (%d/%d), %d/3" % (off, len(body), n, stalls), file=sys.stderr)
            if stalls >= 3:
                break
            continue
        stalls = 0
        piece = bytes(body[:n])
        out += piece
        if sink is not None:
            sink.write(piece)
            sink.flush()
        off += n
        if verbose:
            print("  %s: %d bytes" % (path, len(out)), file=sys.stderr)
        if n < want:
            break
    return bytes(out)


def pull_oneshot(ser, path, limit, verbose=True, tries=3):
    """Ask the console for up to `limit` bytes in one command.

    This is the only correct way for `/proc/ccci_dump`: it is a seq_file that
    regenerates its whole contents on every open and silently ignores lseek, so
    slicing it by offset returns the first slice over and over. One command makes
    the kernel stop at its own EOF and report the true byte count.

    The expected size is checked exactly: the console turns each newline into
    CRLF, so a faithful slice is `n + newlines` bytes long, and anything longer
    means a status line landed in the middle and the slice has to be retried.
    """
    for attempt in range(1, tries + 1):
        cmd = ("dump %s 0 %d\n" % (path, limit)).encode()
        ser.reset_input_buffer()
        ser.write(cmd)
        ser.flush()
        buf = bytearray()
        deadline = time.time() + 120 + limit / 1200.0
        while time.time() < deadline:
            data = ser.read(65536)
            if data:
                buf += data
                if END.search(buf):
                    break
            else:
                time.sleep(0.05)
        m = BEGIN.search(buf)
        e = END.search(buf)
        if not m or not e:
            if verbose:
                print("  no markers (%d bytes seen), %d/%d" % (len(buf), attempt, tries), file=sys.stderr)
            continue
        body = bytes(buf[m.end():e.start()])
        n = int(e.group(2))
        expected = n + body.count(b"\n")
        if len(body) != expected:
            if verbose:
                print("  %d/%d bytes (want %d): noise in slice, %d/%d"
                      % (len(body), expected, n, attempt, tries), file=sys.stderr)
            continue
        return body, n
    raise SystemExit("dump %s: could not get a clean slice" % path)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("path")
    ap.add_argument("out")
    ap.add_argument("--port", default=PORT)
    ap.add_argument("--chunk", type=int, default=CHUNK)
    ap.add_argument("--limit", type=int, default=None)
    ap.add_argument("--oneshot", type=int, default=0,
                    help="single dump command for this many bytes (needed for seq_files)")
    a = ap.parse_args()

    ser = serial.Serial(a.port, BAUD, timeout=0.4)
    ser.dtr = True
    ser.rts = True
    time.sleep(0.3)
    ser.reset_input_buffer()
    if a.oneshot:
        data, n = pull_oneshot(ser, a.path, a.oneshot)
        ser.close()
        with open(a.out, "wb") as f:
            f.write(data)
        print("%s: %d bytes (kernel said %d) -> %s" % (a.path, len(data), n, a.out))
        return
    with open(a.out, "wb") as f:
        data = pull(ser, a.path, limit=a.limit, chunk=a.chunk, sink=f)
    ser.close()
    print("%s: %d bytes -> %s" % (a.path, len(data), a.out))


if __name__ == "__main__":
    main()
