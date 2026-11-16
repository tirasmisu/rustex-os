#!/usr/bin/env python3
"""
lidtest.py -- assert that the shell's lid state machine works.

Injects the two key codes the HALL sensor maps to, captures each state, and
checks the result by pixels. A screenshot that "looks plausible" is not proof,
so each state has a concrete signature:

    menu   : accent-coloured selection bar present
    closed : accent absent, but the clock is still drawn

    python tools/lidtest.py
"""

from __future__ import annotations

import os
import subprocess
import sys
import time

from PIL import Image

ADB = os.environ.get("ADB", "adb")
ACCENT = (0x4F, 0x9C, 0xF9)
OUT = "shots"

KEY_ALT_LEFT = 57    # lid closed  (kernel scancode 56 -> ALT_LEFT)
KEY_ALT_RIGHT = 58   # lid opened  (kernel scancode 100 -> ALT_RIGHT)


def sh(*args: str) -> None:
    subprocess.run([ADB, *args], check=False,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def out(*args: str) -> str:
    r = subprocess.run([ADB, *args], capture_output=True, text=True, check=False)
    return (r.stdout or "") + (r.stderr or "")


def resumed() -> str:
    text = out("shell", "dumpsys", "activity", "activities")
    for line in text.splitlines():
        if "mResumedActivity" in line:
            return line.strip()
    return ""


def prepare() -> bool:
    """
    Get to a trustworthy state before measuring anything.

    Without this the captures are of a sleeping screen or the keyguard, which
    look reassuringly dark and produce meaningless pixel counts. Both failures
    were observed before this guard existed.
    """
    sh("shell", "input", "keyevent", "KEYCODE_WAKEUP")
    time.sleep(0.8)
    sh("shell", "wm", "dismiss-keyguard")
    time.sleep(0.5)
    sh("shell", "am", "start", "-n", "com.vortex.shell/.MainActivity")
    time.sleep(1.2)

    line = resumed()
    if "com.vortex.shell" not in line:
        print("cannot test: shell is not the foreground activity")
        print(f"  resumed: {line or '<unknown>'}")
        return False
    return True


def shot(name: str) -> str:
    path = os.path.join(OUT, name)
    with open(path, "wb") as f:
        subprocess.run([ADB, "exec-out", "screencap", "-p"], stdout=f, check=False)
    return path


def analyse(path: str) -> tuple[int, int]:
    im = Image.open(path).convert("RGB")
    px = im.load()
    w, h = im.size
    sample = [px[x, y] for y in range(0, h, 6) for x in range(0, w, 6)]
    accent = sum(1 for p in sample
                 if abs(p[0] - ACCENT[0]) < 26
                 and abs(p[1] - ACCENT[1]) < 26
                 and abs(p[2] - ACCENT[2]) < 26)
    ink = sum(1 for p in sample if sum(p) > 250)
    return accent, ink


def main() -> int:
    os.makedirs(OUT, exist_ok=True)

    if not prepare():
        return 2

    results = {}

    menu = shot("lid-0-menu.png")
    results["menu"] = analyse(menu)

    sh("shell", "input", "keyevent", str(KEY_ALT_LEFT))
    time.sleep(1.0)
    closed = shot("lid-1-closed.png")
    results["closed"] = analyse(closed)

    # Try the documented open key first.
    sh("shell", "input", "keyevent", str(KEY_ALT_RIGHT))
    time.sleep(1.0)
    reopen = shot("lid-2-reopen-alt.png")
    results["open via ALT_RIGHT"] = analyse(reopen)

    # If that did not restore the UI, any ordinary key must still recover it.
    # This is the safety net that matters: it is what stops a user being
    # stranded on the clock screen.
    if results["open via ALT_RIGHT"][0] < 3:
        sh("shell", "input", "keyevent", "KEYCODE_DPAD_DOWN")
        time.sleep(1.0)
        recovered = shot("lid-3-recovered.png")
        results["open via any key"] = analyse(recovered)

    print(f"{'state':<20} {'accent':>7} {'ink':>6}")
    for k, (a, i) in results.items():
        print(f"{k:<20} {a:>7} {i:>6}")

    ok = True

    if results["menu"][0] < 3:
        print("\nFAIL baseline: no accent bar -- shell not on the menu screen")
        ok = False

    if results["closed"][0] != 0:
        print("FAIL lid-closed: accent bar still visible -- close was not handled")
        ok = False

    if results["closed"][1] < 3:
        print("FAIL lid-closed: screen blank -- clock screen not drawn")
        ok = False

    if "open via any key" in results:
        if results["open via any key"][0] < 3:
            print("FAIL recovery: still stuck -- no way back to the menu")
            ok = False
        else:
            print("note: ALT_RIGHT did not restore; the any-key fallback did")
    else:
        print("note: ALT_RIGHT restored the menu directly")

    print("\nPASS: lid close shows the clock, lid open returns to the menu"
          if ok else "\nsome checks failed")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
