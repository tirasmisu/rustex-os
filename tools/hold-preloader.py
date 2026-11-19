#!/usr/bin/env python3
"""Hold the preloader in download mode so the phone charges without booting.

Why this exists
---------------
On 2026-11-18 the stub build that charges fine (1 preloader reset in 170 s when
the cell had some charge left) began resetting every few seconds once the cell
was drained by repeated BROM sessions. The signature -- preloader appearing for
about 2 s, then gone, forever -- is a brownout boot loop: the preloader starts
the kernel, the current spike collapses VBUS, the PMIC resets, repeat. Each
attempt spends more than it gains, so the loop is self-defeating and a phone in
it never recovers.

The one state that does not attempt a boot is the preloader's own download mode.
After the magic-byte handshake the preloader waits for a download agent instead
of handing off to LK, and it stays there while the host keeps the link open.
Nothing else runs: no kernel, no Android, no display. The PMIC charges on its
own, so this is the lowest-draw state reachable without opening the phone.

Holding is only as good as the link: if the device resets anyway, this re-catches
it the moment it comes back, which is what keeps the duty cycle near 100% rather
than the ~5% a plain boot loop gives.

Measured on this unit on 2026-11-18, same battery, same flash contents:

    boot loop           6 resets in 110 s   (~18 s per reset)
    held in preloader   1 reset in 370 s    (re-caught, so ~0.3% downtime)

So holding cuts resets roughly 20x. The occasional reset still happens -- likely
the preloader's own watchdog, since nothing here disables it -- which is exactly
why the loop re-catches instead of assuming one clean hold.

Usage
-----
    python tools\\hold-preloader.py            # hold for 2 hours
    python tools\\hold-preloader.py 36000      # 10 hours, e.g. overnight

Stop with Ctrl+C. The phone is left in whatever state it is in: it will boot
normally on the next power cycle, so this changes nothing on flash.
"""

import sys
import time

import serial
from serial.tools import list_ports

MAGIC = b"\xa0\x0a\x50\x05"
INVERTED = bytes(~b & 0xFF for b in MAGIC)
MARKERS = ("mtk", "mediatek", "preloader")


def _reg_ports():
    """COM ports straight from the registry.

    list_ports.comports() enumerates PnP devices and can take hundreds of ms,
    which is most of the window this script is trying to catch. On a phone that
    is resetting every ~20 s the preloader is only up for a moment, so that
    latency is the difference between catching it and never catching it at all.
    Reading SERIALCOMM costs microseconds. (Same approach as tools/mtk-run.py.)
    """
    if sys.platform != "win32":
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
    ports = [p.device for p in list_ports.comports()
             if any(m in (p.description or "").lower() for m in MARKERS)
             or any(m in (p.hwid or "").lower() for m in MARKERS)]
    # The registry also lists ports whose PnP description does not look like
    # MediaTek, and returns them instantly. Opening a stale entry just raises.
    for name in _reg_ports():
        if name not in ports:
            ports.append(name)
    return ports


def open_and_handshake(port):
    """Claim the preloader. Returns the open port, or None if it did not answer."""
    try:
        ser = serial.Serial(port, 115200, timeout=0.15, write_timeout=0.15)
    except Exception as exc:  # noqa: BLE001
        print(f"    {port}: open failed: {exc}", flush=True)
        return None
    try:
        ser.dtr = True
        ser.rts = True
        ser.reset_input_buffer()
        ser.write(MAGIC)
        ser.flush()
        reply = ser.read(8)
        if reply.startswith(INVERTED):
            return ser
        # A plain echo of the magic is not a failure: it means this preloader is
        # already past the handshake and sitting in download mode waiting for a
        # download agent (another session got here first). Holding the link open
        # in that state prevents the boot exactly the same way, so it is a valid
        # hold -- refusing it leaves the holder spinning while the phone resets.
        if reply.startswith(MAGIC):
            return ser
        print(f"    {port}: reply {reply.hex() or '(nothing)'} -> no match", flush=True)
    except Exception as exc:  # noqa: BLE001
        print(f"    {port}: handshake io failed: {exc}", flush=True)
    try:
        ser.close()
    except Exception:  # noqa: BLE001
        pass
    return None


def still_alive(ser, port):
    """True while the device is still there and the link is open.

    A held preloader sends nothing, so silence is normal. Only a closed handle or
    a vanished COM node means the device reset.
    """
    if not ser.is_open:
        return False
    if not mtk_ports():
        return False
    try:
        ser.read(1)  # returns immediately (timeout=0.15); b'' means "no data"
    except Exception:  # noqa: BLE001
        return False
    return True


def main():
    duration = float(sys.argv[1]) if len(sys.argv) > 1 else 7200
    start = time.monotonic()
    holds = 0
    resets = 0
    held_since = None
    ser = None
    port = None

    print(f"holding the preloader for {duration:.0f}s "
          f"(Ctrl+C to stop; nothing is written to flash)", flush=True)

    last_report = start
    try:
        while time.monotonic() - start < duration:
            if ser is None:
                for name in mtk_ports():
                    got = open_and_handshake(name)
                    if got is not None:
                        ser, port = got, name
                        holds += 1
                        held_since = time.monotonic()
                        print(f"[{(held_since - start):7.1f}s] held on {port} "
                              f"(hold #{holds})", flush=True)
                        break
                else:
                    time.sleep(0.02)
                    continue
            else:
                if not still_alive(ser, port):
                    held = time.monotonic() - (held_since or time.monotonic())
                    resets += 1
                    print(f"[{(time.monotonic() - start):7.1f}s] device reset after "
                          f"{held:.1f}s held -> re-catching "
                          f"({resets} reset(s))", flush=True)
                    try:
                        ser.close()
                    except Exception:  # noqa: BLE001
                        pass
                    ser, port = None, None
                    time.sleep(0.05)
                    continue
                time.sleep(0.25)

            now = time.monotonic()
            if now - last_report >= 60:
                last_report = now
                held = now - held_since if held_since else 0.0
                print(f"[{(now - start):7.1f}s] still holding {port} "
                      f"for {held:.0f}s, {resets} reset(s)", flush=True)
    except KeyboardInterrupt:
        print("\nstopped by user", flush=True)
    finally:
        if ser is not None:
            try:
                ser.close()
            except Exception:  # noqa: BLE001
                pass

    elapsed = time.monotonic() - start
    print(f"done after {elapsed:.0f}s: {holds} hold(s), {resets} reset(s)", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
