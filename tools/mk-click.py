"""Write build/chime/click.wav: a 5-click train, 400 ms apart.

A chime cannot show a 100 ms copy: its own 135 ms burst overlaps the duplicate.
Five isolated clicks can. Any repeated audio appears as extra clicks between
the intended ones, and the distance between them is the repeat interval in
milliseconds -- measured off the microphone, so it includes whatever the codec
and the amplifier add.
"""
import struct
import wave

RATE = 48000
SECONDS = 2.4
CLICK_MS = (200, 600, 1000, 1400, 1800)
AMP = 26000

frames = bytearray(int(RATE * SECONDS) * 2)
for ms in CLICK_MS:
    at = RATE * ms // 1000
    for i, g in enumerate((AMP, AMP * 2 // 3, AMP // 3)):
        struct.pack_into('<h', frames, (at + i) * 2, g)

with wave.open(r'build/chime/click.wav', 'wb') as w:
    w.setnchannels(1)
    w.setsampwidth(2)
    w.setframerate(RATE)
    w.writeframes(bytes(frames))

print('clicks_ms', CLICK_MS, 'rate', RATE, 'bytes', len(frames))
