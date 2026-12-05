"""One download-mode visit: save the modem's crash record, then flash v94.

Why combined: entering download mode costs a physical power cycle, and the phone
only offers the preloader for ~2.5 s. The expdb partition still holds whatever
the *last* dying boot wrote, which is the v93 boot where the modem asserted --
so the record has to be read before the next flash overwrites the story. Doing
both in one DA session means one power cycle instead of two.

Order matters: read first, write second. If the write fails, the expdb capture
is still on disk.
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
IMG = os.path.abspath("build/boot_A.v94.img")
EXPDB = os.path.abspath("device-dump/expdb.v93-crash.bin")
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


print("waiting up to %.0fs for the preloader window" % WAIT, flush=True)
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
    print("no preloader; the phone never reset")
    raise SystemExit(1)

print("handshake OK on %s" % dev, flush=True)
env = dict(os.environ, MTK_SKIP_HANDSHAKE="1", MTK_RESET_BOOTMODE="1")
cmd = "r expdb %s;w boot_a %s;reset" % (EXPDB, IMG)
print("  " + cmd, flush=True)
rc = subprocess.run([sys.executable, "-u", "mtk.py", "--serialport", dev,
                     "multi", cmd], cwd=MTK_DIR, env=env).returncode
print("mtkclient rc", rc)

size = os.path.getsize(EXPDB) if os.path.exists(EXPDB) else 0
print("expdb capture: %s (%d bytes)" % (EXPDB, size))

print("waiting for the phone to leave download mode...")
time.sleep(8)
for _ in range(20):
    if not mtk_ports():
        print("  phone rebooted")
        break
    time.sleep(3)
else:
    print("  still in download mode; the write landed, the reset did not")
    print("  run: python tools/reset-phone.py")
