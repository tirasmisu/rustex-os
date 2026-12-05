"""Reboot the phone out of download mode without writing anything.

Needed because a flash can end with the image fully written and the closing
reset dead: mtkclient's reset defaults to bootmode 0, which is *shutdown*, and a
shutdown on this unit immediately re-runs the preloader on a wedged COM port.
The image is on the eMMC at that point, so all that is missing is a reset with
bootmode 1 -- and reflashing 24 MB to get one is a five-minute detour.

Order of attempts, cheapest first:
  1. the preloader that is currently enumerated, addressed directly;
  2. the same, but after winning a fresh magic exchange;
  3. give up and say so, because anything else means a power cycle.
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


def mtk_ports():
    """0E8D devices: 2000 is the preloader, 2001 the DA."""
    out = []
    for p in list_ports.comports():
        hwid = (p.hwid or "").upper()
        if "0E8D" in hwid:
            out.append((p.device, "2001" in hwid))
    return out


def handshake(dev, tries=40):
    try:
        with serial.Serial(dev, 115200, timeout=0.2, write_timeout=0.2) as s:
            s.dtr = True
            s.rts = True
            s.reset_input_buffer()
            for _ in range(tries):
                s.write(MAGIC)
                s.flush()
                got = s.read(8)
                if INVERTED in got:
                    return "magic accepted"
                if got:
                    # An armed preloader echoes instead of complementing.
                    return "already armed (echo)"
                time.sleep(0.05)
    except Exception as exc:  # noqa: BLE001
        return "open failed: %s" % exc
    return None


def reset(dev, skips_handshake):
    env = dict(os.environ, MTK_RESET_BOOTMODE="1")
    if skips_handshake:
        env["MTK_SKIP_HANDSHAKE"] = "1"
    return subprocess.run([sys.executable, "-u", "mtk.py",
                           "--serialport", dev, "reset"],
                          cwd=MTK_DIR, env=env).returncode


ports = mtk_ports()
if not ports:
    print("no 0E8D device: the phone is not in download mode")
    raise SystemExit(1)
dev, is_da = ports[0]
print("device: %s (%s)" % (dev, "DA" if is_da else "preloader"))

state = handshake(dev)
print("handshake: %s" % (state or "no answer"))
if state is None:
    print("the port opened but said nothing; trying the session anyway")

rc = reset(dev, skips_handshake=True)
print("reset rc", rc)

for _ in range(20):
    time.sleep(2)
    if not mtk_ports():
        print("phone left download mode")
        break
else:
    print("still enumerated; a power cycle is the remaining option")
    raise SystemExit(1)

print("waiting for the OS console to appear...")
for _ in range(30):
    try:
        with serial.Serial("COM9", 115200, timeout=0.5) as s:
            s.write(b"\n")
            s.flush()
            data = s.read(4096)
            if data:
                print("console says:\n" + data.decode("latin-1"))
                break
    except Exception:  # noqa: BLE001
        pass
    time.sleep(2)
else:
    print("no console output yet")
