#!/usr/bin/env python3
"""Turn the Android chime assets into WAVs this image can carry.

`~/Downloads/vortex_flip_chime/app/src/main/res/raw/` holds the two sounds the
Android service played. They are not in a form the handset can just hand to a
player: `flip_open.wav` is 32-bit float stereo at 48 kHz (433 KB), and
`flip_close.wav` is 16-bit stereo at 48 kHz (150 KB). Float samples are not a
format every tiny ALSA player accepts, and both are far larger than a flip
chime needs to be.

This writes S16_LE stereo at 48 kHz into build/chime/, which is about a quarter
of the original size and is the format the phone's playback PCM accepts.
Downmixing and resampling are plain box averages: the sources are already clean,
and a proper filter would be more code for no audible gain on a 1.1 s doorbell.

48 kHz because that is what the PCM takes. These files used to be 24 kHz, and
`SNDRV_PCM_IOCTL_HW_PARAMS` rejected that rate on `/dev/snd/pcmC0D0p` -- so the
chime had never played at all (`vxplay: no usable PCM device`). Stereo for the
same reason: the PCM is an interleaved two-channel path.

    python tools/make-chime.py
"""

import os
import struct
import sys
import wave

SRC = os.environ.get(
    "CHIME_SRC",
    os.path.expanduser("~/Downloads/vortex_flip_chime/app/src/main/res/raw"))
OUT = os.path.join("build", "chime")
RATE = 48000
CHANNELS = 2
# Peak of the written file. See write_wav(): with the loudspeaker route's -2 dB
# line-out this is about 4 dB under the ringtone, which is "the same sound the
# original phone makes", not "a doorbell in your hand".
TARGET_PEAK = 0.40

# Leading silence, in the recordings, that must not reach the phone.
#
# MEASURED in build/chime/flip_open.wav: the first sample above -34 dBFS sits at
# 410 ms. These are captures of the mechanism and the capture started early, so
# the open sound arrived four hundred milliseconds after the hand moved --
# reported as "when you open it, there's no sound", and as a second click that
# read like another close. The close recording has 20 ms of the same.
#
# Trimming is done here rather than by editing the files, so regenerating the
# chime from the Android assets cannot put the delay back.
LEAD_THRESHOLD = 0.02	# fraction of peak that counts as sound
LEAD_KEEP = 0.005	# pre-roll kept in front of the attack, in seconds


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


def trim_lead(vals):
    """Drop the silence before the first sound, keeping a few ms of pre-roll.

    Idempotent: a file that already starts on its attack has no silence to drop
    and comes back unchanged, which is what lets `--trim-only` run over an
    already-trimmed build/chime/.
    """
    peak = max((abs(v) for v in vals), default=0.0)
    if peak <= 0.0:
        return vals
    thr = peak * LEAD_THRESHOLD
    for i, v in enumerate(vals):
        if abs(v) >= thr:
            keep = max(0, i - int(LEAD_KEEP * RATE))
            return vals[keep:]
    return vals


def write_wav(path, vals):
    # LEVEL. These are the same recordings the Android chime service played, but
    # they were mixed for a codec whose line-out sat at its +8 dB default, ten dB
    # hotter than the -2 dB every route here uses since v372. At 8 dB the attack
    # of a 0.68-peak recording drove the amplifier into its rail -- heard as
    # crackle, not as loudness -- which is the same thing that made the ringtone
    # crackle until its route was fixed.
    #
    # The route is now the ring's (-2 dB, loudspeaker), so the file is normalised
    # to 0.40 peak: about 4 dB under the ring, which is the level the original
    # phone's flip sound sat at. Doing it here rather than in the mixer means the
    # flap never has to touch the codec gains beyond the four the route owns.
    peak = max(1e-9, max(abs(v) for v in vals))
    scale = TARGET_PEAK / peak
    vals = [v * scale for v in vals]

    # Fades at each end, so neither edge is a step into the amplifier -- the
    # sources are not faded and flip_close ends mid-clip.
    #
    # The fade IN is short. The head of the file is now the pre-roll kept by
    # trim_lead() rather than silence, and a 10 ms ramp there would round off the
    # attack of the very click the sound is made of.
    n = len(vals)
    fin = int(0.002 * RATE)
    fout = int(0.010 * RATE)
    for i in range(min(fin, n // 2)):
        vals[i] *= i / fin
    for i in range(min(fout, n // 2)):
        vals[n - 1 - i] *= i / fout

    pcm = bytearray()
    for v in vals:
        s = int(round(max(-1.0, min(1.0, v)) * 32767))
        pcm += struct.pack("<hh", s, s)
    with wave.open(path, "wb") as w:
        w.setnchannels(CHANNELS)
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
        vals = trim_lead(resample(rate, vals))
        dst = os.path.join(OUT, name + ".wav")
        write_wav(dst, vals)
        secs = len(vals) / RATE
        print(f"{name:11s} {rate} Hz -> {RATE} Hz {CHANNELS} ch "
              f"{secs:.2f}s  {os.path.getsize(dst):,} bytes")


def trim_only():
    """Rewrite the already-built build/chime WAVs with the lead silence gone.

    For a build tree where the Android assets the conversion starts from are not
    to hand. It runs the same trim_lead() the conversion does, and it is
    idempotent, so it is equivalent to converting again from source.
    """
    for name in ("flip_open", "flip_close"):
        dst = os.path.join(OUT, name + ".wav")
        if not os.path.exists(dst):
            raise SystemExit(f"missing {dst} -- run the conversion first")
        before = os.path.getsize(dst)
        rate, vals = read_samples(dst)
        write_wav(dst, trim_lead(vals))
        print(f"{name:11s} {before:,} -> {os.path.getsize(dst):,} bytes")


if __name__ == "__main__":
    if "--trim-only" in sys.argv[1:]:
        trim_only()
    else:
        main()
