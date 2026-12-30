#!/usr/bin/env python3
"""Synthesise the ringtone set this image carries: build/chime/ringtones/*.wav.

WHY SYNTHESISED. There is nothing to copy. The Android side had no ringtone
either -- the framework's MediaPlayer never ran on this phone -- and the vendor
`/system` ships no audio at all (`/system/media` holds only `bootanimation.zip`).
A Razr's factory tones ("Continental" and the rest) are Motorola's recordings and
are not part of any image this project has, so every file here is generated.

WHAT IS GENERATED. Five tones in the early-2000s flip-phone idiom, plus
`ring.wav`, which is what the phone rings with until a different one is picked:

    ring.wav        the default: a copy of continental.wav
    continental.wav the Razr's idea of a ring -- a warble between two electronic
                    tones, in "ring ring" groups. Not the recording; the shape.
    bell.wav        a real telephone bell: two gongs struck alternately by the
                    clapper, which is what makes the classic "brrring".
    marimba.wav     a marimba arpeggio -- wooden, bright, short decay.
    granvals.wav    the Gran Vals phrase (Tarrega, 1902 -- public domain), the
                    marimba tone everybody knows from a certain other phone.
    beep.wav        the old two-tone alternation this image used to carry, kept
                    because some people want exactly that.

FORMAT. 48 kHz stereo 16-bit. That is what this phone's playback PCM accepts:
24 kHz mono -- what these files used to be -- is refused outright by
`SNDRV_PCM_IOCTL_HW_PARAMS` on `/dev/snd/pcmC0D0p`. Every tone is under the 2.6 s
ring period (`RING_PERIOD_MS` in main.rs) so a pass plays out completely instead
of being cut, and peak amplitude is kept well under full scale: the loudspeaker
path is set for speech, and a ring at 0 dBFS is a distortion test.

    python tools/make-ringtones.py
"""

import math
import os
import struct
import wave

RATE = 48000
CHANNELS = 2
OUT = os.path.join("build", "chime")
SET = os.path.join(OUT, "ringtones")

# Two seconds and a half: under RING_PERIOD_MS (2.6 s) with room for the fade.
MAX_SECS = 2.45


# ---------------------------------------------------------------- building blocks
def noise(n, seed=12345):
    """Deterministic white noise. A marimba and a bell both need a hammer
    transient, and `random` would make every rebuild a different file."""
    out = [0.0] * n
    s = seed
    for i in range(n):
        s = (1103515245 * s + 12345) & 0x7FFFFFFF
        out[i] = (s / 0x3FFFFFFF) - 1.0
    return out


def add(buf, at, samples):
    """Mix `samples` into `buf` starting at index `at`, clipping nothing yet."""
    end = min(len(buf), at + len(samples))
    for i in range(at, end):
        buf[i] += samples[i - at]


def env_adsr(n, attack=0.004, decay_tau=None, sus=1.0):
    """A tiny attack and an optional exponential decay."""
    a = max(1, int(attack * RATE))
    out = [0.0] * n
    for i in range(n):
        v = 1.0
        if i < a:
            v = i / a
        if decay_tau:
            v *= math.exp(-((i - a) / RATE) / decay_tau) if i >= a else 1.0
        if sus != 1.0 and i >= a:
            v *= sus
        out[i] = v
    return out


def strike(freq, dur, partials, tau_scale=1.0):
    """One struck object: a sum of partials, each decaying at its own rate.
    `partials` is [(ratio, amplitude, decay_seconds), ...]."""
    n = int(dur * RATE)
    out = [0.0] * n
    for ratio, amp, tau in partials:
        w = 2.0 * math.pi * freq * ratio / RATE
        d = math.exp(-1.0 / (tau * tau_scale * RATE))
        e = amp
        for i in range(n):
            out[i] += e * math.sin(w * i)
            e *= d
    # A few milliseconds of hammer noise. Without it every strike sounds like a
    # tone generator: the ear reads the transient, not the partials.
    cl = noise(int(0.004 * RATE), seed=int(freq) * 7 + 1)
    a = max(out[i] for i in range(min(n, 64))) if n else 1.0
    a = a or 1.0
    for i, v in enumerate(cl):
        if i < n:
            out[i] += v * 0.12 * (1.0 - i / len(cl))
    return out


def bell_gong(freq, dur=0.55):
    """A telephone bell's gong: strongly inharmonic and short."""
    return strike(freq, dur, [
        (1.00, 0.55, 0.20),
        (2.00, 0.30, 0.13),
        (2.76, 0.26, 0.10),
        (5.40, 0.14, 0.06),
        (8.93, 0.07, 0.04),
    ])


def marimba(freq, dur=0.45, amp=0.6):
    """Wooden bar: the 4th and 9th partials are what make it a marimba."""
    s = strike(freq, dur, [
        (1.00, 1.00, 0.34),
        (3.93, 0.30, 0.11),
        (9.20, 0.10, 0.045),
    ])
    return [v * amp for v in s]


def tone(freq, dur, amp=0.35, harmonics=((1, 1.0), (3, 0.22), (5, 0.09))):
    """A soft electronic tone -- a sine with a little odd-harmonic edge, which is
    what gives an early-2000s ring its buzz without the harshness of a square."""
    n = int(dur * RATE)
    out = [0.0] * n
    for mult, a in harmonics:
        w = 2.0 * math.pi * freq * mult / RATE
        for i in range(n):
            out[i] += a * math.sin(w * i)
    return [v * amp for v in out]


# ---------------------------------------------------------------- the tones
def continental():
    """The Razr's idea of a ring: two electronic tones warped into each other in
    "ring ring" groups. Two bursts, a breath, two more."""
    buf = [0.0] * int(MAX_SECS * RATE)
    lo, hi = 784.0, 1046.5
    group_starts = (0.00, 0.93)
    for g in group_starts:
        for b in range(2):
            start = g + b * 0.42
            dur = 0.30
            n = int(dur * RATE)
            # The warble: alternate the two tones at 16 Hz, hard enough to read
            # as a trill but not so fast it turns into a tone of its own.
            seg = 1.0 / 32.0
            sw = [0.0] * n
            for i in range(n):
                t = i / RATE
                f = lo if int(t / seg) % 2 == 0 else hi
                ph = 2.0 * math.pi * f * t
                sw[i] = (math.sin(ph) + 0.22 * math.sin(3 * ph)
                         + 0.09 * math.sin(5 * ph))
            e = env_adsr(n, attack=0.006, decay_tau=0.13)
            add(buf, int(start * RATE), [sw[i] * e[i] * 0.34 for i in range(n)])
    return buf


def bell():
    """A real bell ringer: the clapper strikes the two gongs alternately, 11
    times a second, and that alternation is the trill."""
    buf = [0.0] * int(MAX_SECS * RATE)
    a, b = 1120.0, 1320.0
    for g in (0.0, 1.02):
        for i in range(9):                     # ~0.41 s of ringing
            at = int((g + i * 0.046) * RATE)
            add(buf, at, bell_gong(a if i % 2 == 0 else b))
    return buf


def marimba_arp():
    """Rising arpeggio, twice: bright and short, reads instantly as a ring."""
    buf = [0.0] * int(MAX_SECS * RATE)
    notes = (523.25, 659.25, 783.99, 1046.50, 1318.51)
    step = 0.115
    for bar in range(2):
        base = bar * 0.96
        for i, f in enumerate(notes):
            add(buf, int((base + i * step) * RATE), marimba(f, 0.42, 0.55))
    return buf


def granvals():
    """The Gran Vals phrase. The composition (Tarrega, 1902) is public domain;
    this is a marimba rendering of it, not a copy of anyone's recording."""
    # (frequency, length in beats)
    melody = [
        (659.25, 1), (587.33, 1), (369.99, 2), (415.30, 1),
        (554.37, 1), (493.88, 1), (293.66, 2), (329.63, 1),
        (493.88, 1), (440.00, 1), (277.18, 2), (329.63, 1),
        (440.00, 3),
    ]
    beat = 0.125
    buf = [0.0] * int(MAX_SECS * RATE)
    t = 0.0
    for f, beats in melody:
        add(buf, int(t * RATE), marimba(f, 0.40, 0.52))
        t += beats * beat
    return buf


def beep():
    """The old alternation: four pure sine notes, no character at all."""
    buf = [0.0] * int(MAX_SECS * RATE)
    notes = [(0.00, 0.40, 660.0), (0.46, 0.40, 880.0),
             (0.92, 0.40, 660.0), (1.38, 0.25, 880.0)]
    for start, length, freq in notes:
        n = int(length * RATE)
        w = 2.0 * math.pi * freq / RATE
        e = env_adsr(n, attack=0.025)
        fade = int(0.025 * RATE)
        add(buf, int(start * RATE),
            [math.sin(w * i) * e[i] * 0.34 *
             (1.0 if i < n - fade else (n - i) / fade) for i in range(n)])
    return buf


TONES = [
    ("continental.wav", continental),
    ("bell.wav", bell),
    ("marimba.wav", marimba_arp),
    ("granvals.wav", granvals),
    ("beep.wav", beep),
]


# ---------------------------------------------------------------- output
def write_wav(path, buf):
    # Trim the tail: every tone is built into a MAX_SECS buffer, and the ones
    # that finish early would otherwise ship as a third of a megabyte of silence
    # in a ramdisk. 50 ms of it is kept so the release is not at the very edge.
    quiet = 0.0008
    last = len(buf) - 1
    while last > 0 and abs(buf[last]) < quiet:
        last -= 1
    buf = buf[:min(len(buf), last + int(0.05 * RATE) + 1)]

    # A 6 ms fade at both ends. The ring is started and stopped by the UI, and a
    # stream that begins or ends on a step is a click through the speaker amp.
    n = len(buf)
    f = int(0.006 * RATE)
    for i in range(min(f, n)):
        g = i / f
        buf[i] *= g
        buf[n - 1 - i] *= g
    peak = max(1e-9, max(abs(v) for v in buf))
    # Headroom: the amp is linear here, and clipping in software is worse than
    # clipping anywhere else because it cannot be undone later. Every tone is
    # brought to the same peak so picking a different one does not change how
    # loud the phone is -- they differ in timbre, not in level.
    scale = 0.62 / peak
    pcm = bytearray()
    for v in buf:
        s = int(round(max(-1.0, min(1.0, v * scale)) * 32767))
        pcm += struct.pack("<hh", s, s)
    with wave.open(path, "wb") as w:
        w.setnchannels(CHANNELS)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(bytes(pcm))
    return os.path.getsize(path)


def write_ringback_wav(path):
    """Standard North American outgoing ringback: 440 Hz + 480 Hz pure dual
    sine, 2.00 s, smooth 15 ms fade-in / 20 ms fade-out, warm 0.22 peak so it
    sounds natural inside the earpiece."""
    dur = 2.00
    n = int(dur * RATE)
    w1 = 2.0 * math.pi * 440.0 / RATE
    w2 = 2.0 * math.pi * 480.0 / RATE
    fin = int(0.015 * RATE)
    fout = int(0.020 * RATE)
    pcm = bytearray()
    for i in range(n):
        env = 1.0
        if i < fin:
            env = i / fin
        elif n - 1 - i < fout:
            env = (n - 1 - i) / fout
        v = 0.5 * (math.sin(w1 * i) + math.sin(w2 * i)) * 0.22 * env
        s = int(round(max(-1.0, min(1.0, v)) * 32767))
        pcm += struct.pack("<hh", s, s)
    with wave.open(path, "wb") as w:
        w.setnchannels(CHANNELS)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(bytes(pcm))
    return os.path.getsize(path)


def main():
    os.makedirs(SET, exist_ok=True)
    made = {}
    for name, fn in TONES:
        dst = os.path.join(SET, name)
        size = write_wav(dst, fn())
        made[name] = size
        print(f"  {name:16s} {RATE} Hz {CHANNELS} ch "
              f"{size:,} bytes")
    # The default the phone rings with, in the same place it has always been:
    # /chime/ring.wav. It is a copy of the chosen tone so the ring path does not
    # need to know about the set until one is picked.
    src = os.path.join(SET, "continental.wav")
    dst = os.path.join(OUT, "ring.wav")
    with open(src, "rb") as s, open(dst, "wb") as d:
        d.write(s.read())
    print(f"  {'ring.wav':16s} default (copy of continental.wav), "
          f"{os.path.getsize(dst):,} bytes")
    rb = os.path.join(OUT, "ringback.wav")
    rb_size = write_ringback_wav(rb)
    print(f"  {'ringback.wav':16s} {RATE} Hz {CHANNELS} ch "
          f"{rb_size:,} bytes (440+480 Hz)")
    total = sum(made.values()) + os.path.getsize(dst) + rb_size
    print(f"ringtone set: {len(TONES)} tones + ring.wav + ringback.wav, {total:,} bytes")


if __name__ == "__main__":
    main()
