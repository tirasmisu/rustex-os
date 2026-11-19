#!/usr/bin/env python3
"""Run any mtkclient command with no physical interaction.

The manual dance (unplug, hold Power 20s, plug in, catch a 2.6s window) exists
only because Windows cannot open the preloader's USB endpoints fast enough. Two
things make it unnecessary:

  * `adb reboot edl` puts the phone straight into download mode over ADB, so no
    buttons or cable work is needed while Android is running.
  * the preloader also exposes a COM port, which opens in milliseconds, and it
    answers the magic bytes as a burst.

This does the reboot, wins the handshake, then hands the armed port to
mtkclient. The DA session must start fresh each time, hence the reboot by
default -- a second session against a live DA fails with a struct error.

Usage:
    python tools/mtk-run.py printgpt
    python tools/mtk-run.py r lk_a backup.bin
    python tools/mtk-run.py w lk_a patched.bin
    python tools/mtk-run.py --no-edl printgpt      # phone already in download mode
"""

import os
import subprocess
import sys
import time

import serial
from serial.tools import list_ports

MAGIC = b"\xa0\x0a\x50\x05"
INVERTED = bytes(~b & 0xFF for b in MAGIC)
_busy_reported = set()
_hogs_cleared = False


def _kill_port_hogs():
    """A previous mtkclient/DA run can be left holding the preloader COM port,
    which makes every handshake fail with "resource is in use". Only our own
    helper processes are ever killed."""
    global _hogs_cleared
    if _hogs_cleared:
        return
    _hogs_cleared = True
    ps = ("Get-CimInstance Win32_Process -Filter \"Name='python.exe'\" | "
          "Where-Object { $_.ProcessId -ne " + str(os.getpid()) + " -and "
          "$_.CommandLine -match 'mtk\\.py|mtk-run|serial-catch|br-probe' } | "
          "ForEach-Object { $_.ProcessId }")
    try:
        out = subprocess.run(["powershell", "-NoProfile", "-Command", ps],
                             capture_output=True, text=True, timeout=25).stdout
    except (FileNotFoundError, subprocess.TimeoutExpired):
        return
    for line in out.split():
        if line.strip().isdigit():
            print(f"    clearing port hog pid {line.strip()}", flush=True)
            subprocess.run(["taskkill", "/F", "/PID", line.strip()],
                           capture_output=True)
MARKERS = ("mediatek", "preloader", "android")
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
MTK_DIR = os.path.join(ROOT, "vendor", "mtkclient")


def _reg_ports():
    """COM ports straight from the registry. list_ports() enumerates PnP
    devices and can take hundreds of ms, which is most of the preloader's
    ~2.6 s window; this read costs microseconds."""
    if os.name != "nt":
        return []
    try:
        import winreg
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE,
                            r"HARDWARE\DEVICEMAP\SERIALCOMM") as key:
            found, i = [], 0
            while True:
                try:
                    _name, value, _type = winreg.EnumValue(key, i)
                except OSError:
                    break
                i += 1
                if isinstance(value, str) and value.upper().startswith("COM"):
                    found.append(value.upper())
            return found
    except OSError:
        return []


def mtk_ports():
    ports = []
    for p in list_ports.comports():
        desc = (p.description or "").lower()
        hwid = (p.hwid or "").upper()
        if (any(m in desc for m in MARKERS) or "VID:PID=0E8D" in hwid
                or p.vid == 0x0E8D):
            ports.append(p.device)
    # The registry also lists ports whose PnP description does not look like
    # MediaTek (e.g. the bare BROM "MediaTek USB Port"), and returns them
    # instantly. Opening a stale entry just raises FileNotFoundError.
    for name in _reg_ports():
        if name not in ports:
            ports.append(name)
    return ports


def handshake(port):
    """Send the whole magic sequence and look for the inverted reply."""
    try:
        with serial.Serial(port, 115200, timeout=0.15, write_timeout=0.15) as ser:
            ser.dtr = True
            ser.rts = True
            ser.reset_input_buffer()
            for _ in range(6):
                ser.write(MAGIC)
                ser.flush()
                reply = ser.read(8)
                if INVERTED in reply:
                    return True
                # The preloader prints "READY" before it listens for magic.
                time.sleep(0.02)
    except serial.SerialException as exc:
        # "resource in use" means a previous mtkclient/DA session still holds
        # the port. Nothing can handshake until that process is gone.
        msg = str(exc)
        if port not in _busy_reported and ("in use" in msg or "拒绝" in msg
                                           or "Access" in msg):
            _busy_reported.add(port)
            print(f"    {port} is held by another process: {msg.splitlines()[0]}",
                  flush=True)
            _kill_port_hogs()
        return False
    except Exception:  # noqa: BLE001
        return False
    return False


def wait_for_handshake(seconds):
    deadline = time.monotonic() + seconds
    seen = set()
    start = time.monotonic()
    next_beat = start + 15
    while time.monotonic() < deadline:
        ports = mtk_ports()
        for port in ports:
            if handshake(port):
                print(f"    handshake OK on {port}", flush=True)
                return True
            if port not in seen:
                seen.add(port)
                print(f"    tried {port} (no echo yet)", flush=True)
        now = time.monotonic()
        if now >= next_beat:
            left = int(deadline - now)
            have = ", ".join(ports) if ports else "none"
            print(f"    ...still waiting, {left}s left, MediaTek port: {have}",
                  flush=True)
            next_beat = now + 15
        time.sleep(0.02)
    return False


def _adb_list():
    out = subprocess.run(["adb", "devices"], capture_output=True, text=True,
                         timeout=15).stdout
    for line in out.splitlines()[1:]:
        parts = line.split()
        if len(parts) >= 2 and parts[1] == "device":
            return True
    return False


def adb_present():
    try:
        if _adb_list():
            return True
        # After an EDL cycle the ADB interface re-enumerates but the running adb
        # server keeps its old transport and reports nothing. Restarting the
        # server picks the device up without needing a replug.
        subprocess.run(["adb", "kill-server"], capture_output=True, timeout=15)
        time.sleep(1.5)
        return _adb_list()
    except (FileNotFoundError, subprocess.TimeoutExpired):
        return False


def main():
    args = [a for a in sys.argv[1:]]
    use_edl = "--no-edl" not in args
    args = [a for a in args if a != "--no-edl"]

    # --wait N lets a human create the preloader window. The phone only exposes
    # one for ~2.6 s after a power-on, so when the device is stuck and adb is
    # gone, the caller has to unplug and hold Power; 6 s is not enough for that.
    wait_s = None
    for i, a in enumerate(list(args)):
        if a == "--wait" and i + 1 < len(args):
            wait_s = int(args[i + 1])
            args = [x for x in args if x not in ("--wait", args[i + 1])]
            break
        if a.startswith("--wait="):
            wait_s = int(a.split("=", 1)[1])
            args = [x for x in args if x != a]
            break

    if not args:
        print(__doc__)
        return 2

    have_adb = use_edl and adb_present()
    if have_adb:
        print("[1/3] reboot to download mode over adb")
        subprocess.run(["adb", "reboot", "edl"], check=False,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    else:
        print("[1/3] no adb device; assuming the phone is already in download mode")

    if wait_s is None:
        wait_s = 45 if have_adb else 6

    print(f"[2/3] waiting up to {wait_s}s for the preloader and handshaking")
    if wait_s > 20 and not have_adb:
        print("      >>> UNPLUG the cable, hold Power ~20s, then PLUG IT BACK IN <<<",
              flush=True)
    armed = wait_for_handshake(wait_s)
    if not armed:
        ports = mtk_ports()
        if ports and not have_adb:
            # Already past the magic exchange from an earlier session. The DA is
            # what cannot survive a process boundary, so try it anyway.
            print(f"    no echo, but {ports[0]} exists; trying it as already armed")
            armed = True
        else:
            print("    never got a handshake.")
            print("    Power-cycle the phone (hold Power ~20s, plug in) and rerun")
            print("    with --no-edl, or get it booted to Android so adb works.")
            return 1

    print(f"[3/3] mtkclient {' '.join(args)}")
    env = dict(os.environ, MTK_SKIP_HANDSHAKE="1")
    # MTK_RESET_BOOTMODE=1 => boot to the home screen. 0 would shut the phone down,
    # which restarts a wedged preloader and leaves nothing to talk to next time.
    env["MTK_RESET_BOOTMODE"] = "1"

    # A DA session cannot survive a process boundary and a stale one poisons the
    # next run ("Wrong magic"). So finish every session by rebooting the phone
    # from inside the same DA session; otherwise the next command starts against
    # a resident download agent and cannot be reset from software at all.
    # mtk.py runs with cwd=MTK_DIR, so any relative path meant for this repo
    # silently fails to resolve ("Filename doesn't exists") *after* the DA has
    # been uploaded. Absolutise every argument that names an existing file.
    args = [
        os.path.abspath(a) if (not a.startswith("-") and os.path.exists(a)) else a
        for a in args
    ]

    joined = " ".join(args)
    if "--no-reset" not in joined:
        joined = joined + ";reset"
    joined = joined.replace("--no-reset", "").strip()

    rc = subprocess.run([sys.executable, "-u", "mtk.py", "--serialport",
                         "DETECT", "multi", joined], cwd=MTK_DIR,
                        env=env).returncode

    # The closing reboot can throw while the USB device re-enumerates, so judge
    # success by whether Android comes back rather than by the exit code.
    print("waiting for the phone to return to Android...")
    for _ in range(25):
        if adb_present():
            print("phone is back in Android")
            return 0
        time.sleep(2)
    print("phone did not return to Android; it is probably in download mode")
    print("to continue: power-cycle it, boot Android, then rerun this command")
    return rc


if __name__ == "__main__":
    raise SystemExit(main())
