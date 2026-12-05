"""Flash build/boot_A.v95.img over the preloader window.

The only part that needs a human is the power cycle; everything after that is
mechanical, so this waits for the preloader and then writes without further
input. MTK_RESET_BOOTMODE=1 is set because mtkclient's default of 0 means
*shutdown*, and a shutdown on this unit immediately re-runs the preloader on a
wedged port -- which has cost several cycles already.
"""
import os
import subprocess
import sys
import time

sys.path.insert(0, "tools")
import serial
from serial.tools import list_ports

MTK_DIR = os.path.abspath("vendor/mtkclient")
MAGIC = b"\xa0\x0a\x50\x05"
INVERTED = bytes(~b & 0xFF for b in MAGIC)
IMG = os.path.abspath("build/boot_A.v95.img")
WAIT = float(sys.argv[1]) if len(sys.argv) > 1 else 1800


def mtk_ports():
    return [p.device for p in list_ports.comports()
            if "0E8D" in (p.hwid or "").upper()]


def handshake(dev):
    try:
        with serial.Serial(dev, 115200, timeout=0.2, write_timeout=0.2) as s:
            s.dtr = True
            s.rts = True
            s.reset_input_buffer()
            for _ in range(20):
                s.write(MAGIC)
                s.flush()
                if INVERTED in s.read(8):
                    return True
                time.sleep(0.01)
    except Exception:  # noqa: BLE001
        pass
    return False


print("waiting up to %.0fs for the preloader" % WAIT, flush=True)
dev = None
end = time.time() + WAIT
while time.time() < end:
    for p in mtk_ports():
        if handshake(p):
            dev = p
            break
    if dev:
        break
    time.sleep(0.02)

if not dev:
    print("no preloader seen; nothing written")
    raise SystemExit(1)

print("handshake OK on %s, writing %s" % (dev, os.path.basename(IMG)), flush=True)
env = dict(os.environ, MTK_SKIP_HANDSHAKE="1", MTK_RESET_BOOTMODE="1")
rc = subprocess.run([sys.executable, "-u", "mtk.py", "--serialport", dev,
                     "multi", "w boot_a %s;reset" % IMG],
                    cwd=MTK_DIR, env=env).returncode
print("mtkclient rc", rc, flush=True)
