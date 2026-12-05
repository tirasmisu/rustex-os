#!/usr/bin/env python3
"""Turn the Android chime assets into WAVs this image can carry.

`~/Downloads/vortex_flip_chime/app/src/main/res/raw/` holds the two sounds the
Android service played. They are not in a form the handset can just hand to a
player: `flip_open.wav` is 32-bit float stereo at 48 kHz (433 KB), and
`flip_close.wav` is 16-bit stereo at 48 kHz (150 KB). Float samples are not a
format every tiny ALSA player accepts, and both are far larger than a flip
chime needs to be.

This writes S16_LE mono at 24 kHz into build/chime/, which is about a quarter
of the original size and plays anywhere. Downmixing and resampling are plain
box averages: the sources are already clean, and a proper filter would be
more code for no audible gain on a 1.1 s doorbell.

    python tools/make-chime.py
"""

import os
import struct
import sys
import wave

SRC = os.path.expanduser(
    "~/Downloads/vortex_flip_chime/app/src/main/res/raw")
OUT = os.path.join("build", "chime")
RATE = 24000


def read_samples(path):
    """Return (rate, mono floats in [-1, 1]).

    Parsed by hand rather than with `wave`, which refuses WAVE_FORMAT_IEEE_FLOAT
    and that is exactly what flip_open.wav uses.
    """
    data = open(path, "rb").read()
    if data[:4] != b"RIFF" or data[8:12] != b"WAVE":
        raise SystemExit(f"{path}: not a RIFF/WAVE file")
    pos = 12
    fmt = None
    body = None
    while pos + 8 <= len(data):
        tag = data[pos:pos + 4]
        size = struct.unpack("<I", data[pos + 4:pos + 8])[0]
        chunk = data[pos + 8:pos + 8 + size]
        if tag == b"fmt ":
            fmt = chunk
        elif tag == b"data":
            body = chunk
        pos += 8 + size + (size & 1)
    if fmt is None or body is None:
        raise SystemExit(f"{path}: missing fmt/data chunk")
    tag, ch, rate = struct.unpack("<HHI", fmt[:8])
    width = struct.unpack("<H", fmt[14:16])[0] // 8
    if tag == 3 or width == 4 and tag != 1:
        vals = struct.unpack("<%df" % (len(body) // 4), body)
    elif width == 2:
        vals = struct.unpack("<%dh" % (len(body) // 2), body)
        vals = [v / 32768.0 for v in vals]
    elif width == 1:
        vals = [(v - 128) / 128.0 for v in body]
    else:
        raise SystemExit(f"{path}: unsupported tag {tag} width {width}")
    if ch > 1:
        vals = [sum(vals[i:i + ch]) / ch for i in range(0, len(vals) - ch + 1, ch)]
    return rate, list(vals)


def resample(rate, vals):
    if rate == RATE:
        return vals
    step = rate / RATE
    out = []
    i = 0.0
    n = len(vals)
    while i < n:
        lo = int(i)
        hi = min(lo + 1, n - 1)
        f = i - lo
        out.append(vals[lo] * (1 - f) + vals[hi] * f)
        i += step
    return out


def write_wav(path, vals):
    pcm = bytearray()
    for v in vals:
        s = int(round(max(-1.0, min(1.0, v)) * 32767))
        pcm += struct.pack("<h", s)
    with wave.open(path, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(bytes(pcm))


def main():
    os.makedirs(OUT, exist_ok=True)
    for name in ("flip_open", "flip_close"):
        src = os.path.join(SRC, name + ".wav")
        if not os.path.exists(src):
            raise SystemExit(f"missing {src}")
        rate, vals = read_samples(src)
        vals = resample(rate, vals)
        dst = os.path.join(OUT, name + ".wav")
        write_wav(dst, vals)
        secs = len(vals) / RATE
        print(f"{name:11s} {rate} Hz -> {RATE} Hz mono "
              f"{secs:.2f}s  {os.path.getsize(dst):,} bytes")


if __name__ == "__main__":
    main()
