#!/usr/bin/env python3
"""
uitest.py -- exercise every shell screen on the device and assert each renders.

Screens are reached by keypad, exactly as a user would. Each check counts rows
that actually contain ink, because "the screen is not black" is a weak test: a
header alone would pass it. A list screen must show several distinct text rows.

    python tools/uitest.py
"""

from __future__ import annotations

import os
import subprocess
import sys
import time

from PIL import Image

ADB = os.environ.get("ADB", "adb")
PKG = "com.vortex.shell/.MainActivity"
OUT = "shots"


def sh(*args: str) -> None:
    subprocess.run([ADB, *args], check=False,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def out(*args: str) -> str:
    r = subprocess.run([ADB, *args], capture_output=True, text=True, check=False)
    return (r.stdout or "") + (r.stderr or "")


def key(code: str, wait: float = 0.45) -> None:
    """Send a named keycode. Never pass a bare digit: '2' means KEYCODE_HOME."""
    sh("shell", "input", "keyevent", code)
    time.sleep(wait)


def dkey(d: str, wait: float = 0.30) -> None:
    """Send a digit key, e.g. dkey('2') -> KEYCODE_2."""
    key(f"KEYCODE_{d}", wait)


def shot(name: str) -> str:
    os.makedirs(OUT, exist_ok=True)
    path = os.path.join(OUT, name)
    with open(path, "wb") as f:
        subprocess.run([ADB, "exec-out", "screencap", "-p"], stdout=f, check=False)
    return path


def row_count(path: str, top: int = 30, bottom: int = 280) -> int:
    """
    Count rows of the content area that contain ink.

    A row is a horizontal band; if any band has bright pixels it counts. This
    distinguishes an empty placeholder from a populated list.
    """
    im = Image.open(path).convert("RGB")
    px = im.load()
    w, h = im.size
    band = 8
    rows = 0
    for y0 in range(top, min(bottom, h), band):
        ink = 0
        for y in range(y0, min(y0 + band, h)):
            for x in range(4, w - 4, 3):
                if sum(px[x, y]) > 190:
                    ink += 1
                    break
            if ink > 3:
                break
        if ink > 3:
            rows += 1
    return rows


def logs() -> str:
    r = subprocess.run([ADB, "shell", "logcat", "-d", "-s", "VortexShell"],
                       capture_output=True, text=True, check=False)
    return r.stdout or ""


def reached(screen: str) -> bool:
    """True if the app logged a transition into this screen."""
    marker = f"-> {screen} (menu"
    return any(marker in line for line in logs().splitlines())


def foreground() -> bool:
    return "com.vortex.shell" in out("shell", "dumpsys", "activity", "activities")


def main() -> int:
    sh("shell", "input", "keyevent", "KEYCODE_WAKEUP")
    time.sleep(0.6)
    sh("shell", "wm", "dismiss-keyguard")
    time.sleep(0.4)
    sh("shell", "am", "force-stop", "com.vortex.shell")
    sh("shell", "am", "start", "-n", PKG)
    time.sleep(2.5)

    if not foreground():
        print("shell is not foreground -- cannot test")
        return 2

    results = []

    home = shot("ui-1-home.png")
    results.append(("home", row_count(home, 20, 280), 4))

    key("KEYCODE_2")              # Messages
    time.sleep(1.0)
    msg_ok = reached("MESSAGES")
    results.append(("messages", row_count(shot("ui-2-messages.png")), 3))
    print(f"  transition to MESSAGES: {msg_ok}")

    key("KEYCODE_BACK")
    key("KEYCODE_3")              # Contacts
    time.sleep(1.0)
    con_ok = reached("CONTACTS")
    results.append(("contacts", row_count(shot("ui-3-contacts.png")), 3))
    print(f"  transition to CONTACTS: {con_ok}")

    key("KEYCODE_BACK")
    key("KEYCODE_1")              # Dialer
    for d in "247":
        dkey(d, 0.30)
    time.sleep(0.8)
    dia_ok = reached("DIALER")
    results.append(("dialer", row_count(shot("ui-4-dialer.png")), 2))
    print(f"  transition to DIALER:   {dia_ok}")

    key("KEYCODE_BACK")           # clear the typed number
    key("KEYCODE_BACK")           # then leave the dialer
    key("KEYCODE_5")              # Recents
    time.sleep(1.0)
    rec_ok = reached("RECENTS")
    results.append(("recents", row_count(shot("ui-5-recents.png")), 3))
    print(f"  transition to RECENTS:  {rec_ok}")

    key("KEYCODE_BACK")

    print(f"{'screen':<10} {'rows':>5} {'min':>5}  verdict")
    print("-" * 40)
    ok = True
    for name, rows, minimum in results:
        good = rows >= minimum
        print(f"{name:<10} {rows:>5} {minimum:>5}  {'ok' if good else 'FAIL'}")
        if not good:
            ok = False

    for name, good in (("MESSAGES", msg_ok), ("CONTACTS", con_ok),
                       ("DIALER", dia_ok), ("RECENTS", rec_ok)):
        if not good:
            print(f"transition to {name} never logged")
            ok = False

    print("\nPASS" if ok else "\nFAIL")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
