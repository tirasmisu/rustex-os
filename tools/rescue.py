#!/usr/bin/env python3
"""Rescue the phone with the smallest possible amount of user effort.

Watches two doors at once and takes whichever opens first:

  ADB         (best) the phone reaches early Android with a root adbd, so the
              image is pushed and dd'ed straight onto boot_a, then rebooted.
  Preloader   the phone only makes it as far as the boot ROM/preloader, so the
              mtkclient BROM session writes boot_a instead.

Either way the same known-good image lands on boot_a and the phone reboots.

Usage:
    python tools/rescue.py                      # 20 min, ledfix image
    python tools/rescue.py --image build\\boot_a.stable.pad2.img
    python tools/rescue.py --seconds 600
"""

import argparse
import hashlib
import os
import subprocess
import sys
import time

import serial
from serial.tools import list_ports

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
MTK_DIR = os.path.join(ROOT, "vendor", "mtkclient")
MAGIC = b"\xa0\x0a\x50\x05"
INVERTED = bytes(~b & 0xFF for b in MAGIC)
MTK_MARKERS = ("mediatek", "preloader", "android")


def log(msg):
    print(msg, flush=True)


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def adb(serial, *args, timeout=90):
    cmd = ["adb"]
    if serial:
        cmd += ["-s", serial]
    return subprocess.run(cmd + list(args), capture_output=True, text=True,
                          timeout=timeout)


def adb_serials():
    try:
        out = subprocess.run(["adb", "devices"], capture_output=True, text=True,
                             timeout=15).stdout
    except (FileNotFoundError, subprocess.TimeoutExpired):
        return []
    found = []
    for line in out.splitlines()[1:]:
        parts = line.split()
        if len(parts) >= 2 and parts[1] in ("device", "recovery", "sideload"):
            found.append((parts[0], parts[1]))
    return found


def reg_ports():
    """COM names straight from the registry: microseconds instead of the
    ~300 ms a PnP enumeration costs, which matters inside a 2.6 s window."""
    if os.name != "nt":
        return []
    try:
        import winreg
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE,
                            r"HARDWARE\DEVICEMAP\SERIALCOMM") as key:
            names, i = [], 0
            while True:
                try:
                    _n, value, _t = winreg.EnumValue(key, i)
                except OSError:
                    break
                i += 1
                if isinstance(value, str) and value.upper().startswith("COM"):
                    names.append(value.upper())
            return names
    except OSError:
        return []


def mtk_ports():
    ports = []
    for p in list_ports.comports():
        desc = (p.description or "").lower()
        hwid = (p.hwid or "").upper()
        if (any(m in desc for m in MTK_MARKERS) or "VID:PID=0E8D" in hwid
                or p.vid == 0x0E8D):
            ports.append(p.device)
    for name in reg_ports():
        if name not in ports:
            ports.append(name)
    return ports


def handshake(port):
    try:
        with serial.Serial(port, 115200, timeout=0.12, write_timeout=0.12) as ser:
            ser.dtr = True
            ser.rts = True
            ser.reset_input_buffer()
            for _ in range(6):
                ser.write(MAGIC)
                ser.flush()
                if INVERTED in ser.read(8):
                    return True
                time.sleep(0.02)
    except Exception:  # noqa: BLE001
        return False
    return False


def flash_via_adb(serial, image, want_sha):
    log(f"    adb {serial}: pushing {os.path.basename(image)}")
    remote = "/data/local/tmp/vortexos_rescue.img"
    r = adb(serial, "push", image, remote, timeout=300)
    if r.returncode != 0:
        log(f"    push failed: {(r.stderr or r.stdout).strip()[:300]}")
        return False

    # Confirm the bytes that arrived match the bytes we built.
    r = adb(serial, "shell", f"sha256sum {remote} 2>/dev/null || md5sum {remote}")
    got = (r.stdout or "").strip().split(" ")[0].lower()
    if want_sha and got and got != want_sha:
        log(f"    hash mismatch after push: {got} != {want_sha}")
        return False
    log(f"    on-device hash: {got or 'unverified (no sha256sum)'}")

    r = adb(serial, "shell", "ls -l /dev/block/by-name/boot_a")
    if r.returncode != 0:
        log("    /dev/block/by-name/boot_a missing; not touching storage")
        return False

    log("    writing boot_a")
    r = adb(serial, "shell",
            f"dd if={remote} of=/dev/block/by-name/boot_a bs=1048576 "
            "conv=fsync 2>&1", timeout=300)
    log("    " + " ".join((r.stdout or "").split())[:200])
    if r.returncode != 0:
        log("    dd failed")
        return False

    # Read it back: a truncated write is the one failure mode that would leave
    # the phone unbootable with no way to retry from Android.
    r = adb(serial, "shell",
            "sha256sum /dev/block/by-name/boot_a 2>/dev/null | cut -c1-16")
    back = (r.stdout or "").strip()
    if want_sha and back and not want_sha.startswith(back):
        log(f"    read-back {back} does not match; retrying")
        return False
    log(f"    read-back prefix: {back or 'n/a'}")

    adb(serial, "shell", "sync", timeout=120)
    adb(serial, "shell", f"rm -f {remote}")
    log("    boot_a updated; rebooting")
    adb(serial, "reboot", timeout=30)
    return True


def flash_via_brom(image, seconds):
    log("    handing the armed preloader to mtkclient")
    env = dict(os.environ, MTK_SKIP_HANDSHAKE="1", MTK_RESET_BOOTMODE="1")
    cmd = [sys.executable, "-u", "mtk.py", "--serialport", "DETECT", "multi",
           f"w boot_a {image};reset"]
    r = subprocess.run(cmd, cwd=MTK_DIR, env=env)
    return r.returncode == 0


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--image", default=os.path.join(
        ROOT, "build", "boot_a.ledfix.pad.img"))
    ap.add_argument("--seconds", type=int, default=1200)
    args = ap.parse_args()

    image = os.path.abspath(args.image)
    if not os.path.exists(image):
        log(f"missing image: {image}")
        return 2
    want_sha = sha256_file(image)
    log(f"image : {image}")
    log(f"sha256: {want_sha}")
    log(f"window: {args.seconds}s -- unplug, hold Power ~20 s, plug back in\n")

    try:
        subprocess.run(["adb", "kill-server"], capture_output=True, timeout=20)
    except (FileNotFoundError, subprocess.TimeoutExpired):
        pass

    deadline = time.monotonic() + args.seconds
    next_beat = time.monotonic() + 15
    cooldown = {}  # port -> earliest time we may try it again

    while time.monotonic() < deadline:
        # 1. A live adbd is the easiest door: dd from inside the running system.
        for serial, state in adb_serials():
            log(f"    adb device {serial} ({state}) -- trying userspace flash")
            if flash_via_adb(serial, image, want_sha):
                return 0
            log("    userspace flash failed; falling back to the preloader")
            time.sleep(5)

        # 2. Otherwise the preloader's 2.6 s window is the only way in.
        for port in mtk_ports():
            now = time.monotonic()
            if cooldown.get(port, 0) > now:
                continue
            cooldown[port] = now + 20
            if not handshake(port):
                continue
            log(f"    preloader handshake OK on {port}")
            if flash_via_brom(image, args.seconds):
                log("    brom write finished")
                return 0
            log("    brom session failed; the cable needs another power cycle")

        now = time.monotonic()
        if now >= next_beat:
            left = int(deadline - now)
            log(f"    ...waiting {left}s  adb=none  mtk={mtk_ports() or 'none'}")
            next_beat = now + 15
        time.sleep(0.5)

    log("window expired; nothing was written")
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
