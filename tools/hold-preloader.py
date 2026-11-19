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
# "vid_0e8d" is matched against the hwid string, which survives a change of
# device *description*. Windows renames this node between preloader stages, and
# matching only the description made the holder declare a live device dead.
MARKERS = ("mtk", "mediatek", "preloader", "vid_0e8d", "vid:pid=0e8d")

# GET_TARGET_CONFIG. Read-only, idempotent, and every preloader implements it:
# the payload is six bytes of capability flags that nothing here acts on. Its
# only job is to be a command, so the preloader's watchdog sees traffic.
KEEPALIVE = b"\x00\x00\x00\xd8"
KEEPALIVE_EVERY = 15.0

# How many consecutive failed opens before telling the user the port is wedged.
MISSES_BEFORE_WARNING = 40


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


def _ascii(data):
    """Printable rendering of a short reply, for diagnosing banners."""
    return "".join(chr(b) if 32 <= b < 127 else "." for b in data)


def keepalive(ser):
    """Send one harmless command so the preloader's watchdog stays fed.

    A hold that is merely *open* is not a hold that lasts: measured on this unit
    the link dropped after 208 s with no traffic, which is the preloader timing
    out and handing off -- i.e. exactly the boot the hold exists to prevent.

    Returns True if the device echoed the command, False if it did not, but a
    False is not proof of death (the preloader echoes anything once it is past
    the handshake); the caller only uses True to refresh its own bookkeeping.
    """
    try:
        ser.write(KEEPALIVE)
        ser.flush()
        reply = ser.read(4)
        if reply != KEEPALIVE:
            return False
        # Swallow the six-byte target-config payload so it cannot be mistaken
        # for a handshake reply later.
        ser.read(6)
        return True
    except Exception:  # noqa: BLE001
        return False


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
        # Retry the magic inside the window. The preloader announces itself with
        # the ASCII banner "READY" before it listens for the magic, so a single
        # write usually lands on that banner instead of the handshake and gets
        # 52 45 41 44 59 back. Giving up there meant the holder never took a
        # phone that was resetting every ~23 s even though it *was* catching the
        # port in time -- mtk-run.py retries for the same reason.
        last_reply = b""
        for _ in range(10):
            ser.write(MAGIC)
            ser.flush()
            reply = ser.read(8)
            if reply.startswith(INVERTED):
                return ser
            # A plain echo of the magic is not a failure: it means this preloader
            # is already past the handshake and sitting in download mode waiting
            # for a download agent. Holding the link open in that state prevents
            # the boot exactly the same way.
            if reply.startswith(MAGIC):
                return ser
            last_reply = reply or last_reply
            # Drop any banner text so the next attempt starts clean.
            try:
                ser.reset_input_buffer()
            except Exception:  # noqa: BLE001
                pass
            time.sleep(0.02)
        if last_reply:
            print(f"    {port}: reply {last_reply.hex()} ({_ascii(last_reply)}) "
                  "-> no match", flush=True)
    except Exception as exc:  # noqa: BLE001
        print(f"    {port}: handshake io failed: {exc}", flush=True)
    try:
        ser.close()
    except Exception:  # noqa: BLE001
        pass
    return None


def present_ports():
    """Ports whose PnP device is *currently* present.

    Deliberately built only from list_ports.comports(), which enumerates live PnP
    devices: unlike _reg_ports(), it does not report a COM number that has
    outlived its device. That distinction is the whole point -- see
    still_alive().
    """
    return [p.device for p in list_ports.comports()
            if any(m in (p.description or "").lower() for m in MARKERS)
            or any(m in (p.hwid or "").lower() for m in MARKERS)]


def still_alive(ser, port, cache):
    """True only while the *device* is present, not merely the handle.

    An earlier version checked ser.is_open and "is any MTK port listed". Both
    lie after a reset on Windows:

      * the handle stays open on a vanished CDC device, and read() returns
        empty bytes rather than raising, so a probe never errors;
      * the COM number lingers in the registry after the device is gone, so a
        registry-based port list still shows it.

    Together those made the holder report "0 resets" for 11 minutes while the
    phone was in fact resetting every ~80 s and gaining nothing -- the log said
    it was holding, so the broken duty cycle went unnoticed. Liveness therefore
    comes from PnP presence, which is the only signal that tracks the device.
    """
    if not ser.is_open:
        return False

    now = time.monotonic()
    if now >= cache.get("next_check", 0.0):
        # PnP enumeration costs a few hundred ms; checking it every poll would
        # starve the loop, so it is sampled and cached.
        cache["present"] = port in present_ports()
        cache["next_check"] = now + 3.0
    if not cache.get("present"):
        return False

    try:
        ser.read(1)  # returns immediately (timeout=0.15)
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
    liveness = {}
    last_ping = time.monotonic()
    pings = 0
    ping_fail = 0
    down_since = None      # when the preloader last vanished, for boot-attempt time
    boot_times = []        # seconds each failed boot survived before the reset
    held_total = [0.0]  # accumulated seconds actually held, for a real duty cycle
    misses = 0          # consecutive failed open attempts, for backoff
    try:
        while time.monotonic() - start < duration:
            if ser is None:
                for name in mtk_ports():
                    got = open_and_handshake(name)
                    if got is not None:
                        ser, port = got, name
                        holds += 1
                        held_since = time.monotonic()
                        gap = (held_since - down_since) if down_since else None
                        note = ""
                        if gap is not None:
                            # How long the phone was away is how long its
                            # *failed boot attempt* lasted (LK plus the kernel
                            # up to the reset). That duration is a proxy for
                            # cell health that needs no DA session: a flatter
                            # cell collapses earlier, so if this number grows
                            # over the night, charge is accumulating.
                            boot_times.append(gap)
                            note = f", last boot attempt lasted {gap:.1f}s"
                        print(f"[{(held_since - start):7.1f}s] held on {port} "
                              f"(hold #{holds}{note})", flush=True)
                        down_since = None
                        break
                else:
                    # If the port will not open at all, retrying at full speed
                    # just floods the log without changing the outcome. The usual
                    # cause is a wedged USB stack after a DA session
                    # (PermissionError 13 / "cannot configure port"), which only
                    # a physical replug clears -- so back off and say so once.
                    misses += 1
                    if misses == MISSES_BEFORE_WARNING:
                        print("    cannot open the port; if this persists, the "
                              "USB stack is wedged -- replug the cable",
                              flush=True)
                    time.sleep(min(0.02 * (1 + misses // 20), 0.5))
                    continue
                misses = 0
            else:
                if not still_alive(ser, port, liveness):
                    held = time.monotonic() - (held_since or time.monotonic())
                    held_total[0] += held
                    resets += 1
                    print(f"[{(time.monotonic() - start):7.1f}s] device reset after "
                          f"{held:.1f}s held -> re-catching "
                          f"({resets} reset(s), "
                          f"duty {held_total[0] / (time.monotonic() - start) * 100:.0f}%)",
                          flush=True)
                    try:
                        ser.close()
                    except Exception:  # noqa: BLE001
                        pass
                    ser, port = None, None
                    down_since = time.monotonic()
                    time.sleep(0.05)
                    continue
                # Feed the watchdog. Without this the preloader times out after
                # a few minutes and hands off to LK, which is the boot we are
                # holding it back from.
                now = time.monotonic()
                if now - last_ping >= KEEPALIVE_EVERY:
                    last_ping = now
                    if keepalive(ser):
                        pings += 1
                        ping_fail = 0
                    else:
                        ping_fail += 1
                        if ping_fail in (5, 20):
                            print(f"    keep-alive not echoed ({ping_fail}x) -- "
                                  "device may be past the command state",
                                  flush=True)
                time.sleep(0.25)

            now = time.monotonic()
            if now - last_report >= 60:
                last_report = now
                held = now - held_since if held_since else 0.0
                duty = (held_total[0] + held) / (now - start) * 100
                if boot_times:
                    lo, hi = min(boot_times), max(boot_times)
                    trend = f", boot attempt {lo:.1f}-{hi:.1f}s ({len(boot_times)}x)"
                else:
                    trend = ""
                print(f"[{(now - start):7.1f}s] still holding {port} "
                      f"for {held:.0f}s, {resets} reset(s), {pings} ping(s), "
                      f"duty {duty:.0f}%{trend}", flush=True)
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
