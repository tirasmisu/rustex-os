#!/usr/bin/env python3
"""
smstest.py -- open a message thread and type a reply, verifying the text.

Multi-tap input is easy to get subtly wrong (wrong cycling, dropped first
character, collapsing spaces), and the result is not visible in a screenshot in
a way a machine can check. So the app logs the composed text and this asserts
against that.

Nothing is sent: the test never presses OK on the compose screen.

    python tools/smstest.py
"""

from __future__ import annotations

import re
import subprocess
import sys
import time

ADB = "adb"
PKG = "com.vortex.shell/.MainActivity"


def sh(*args: str) -> None:
    subprocess.run([ADB, *args], check=False,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def logs() -> str:
    r = subprocess.run([ADB, "shell", "logcat", "-d", "-s", "VortexShell"],
                       capture_output=True, text=True, check=False)
    return r.stdout or ""


def key(code: str, wait: float = 0.30) -> None:
    """Send a named keycode. A bare digit would mean a different key entirely."""
    sh("shell", "input", "keyevent", code)
    time.sleep(wait)


def tap(d: str, wait: float = 0.12) -> None:
    """Fast digit press, inside the multi-tap cycle window."""
    sh("shell", "input", "keyevent", f"KEYCODE_{d}")
    time.sleep(wait)


def seq(*digits: str) -> None:
    """
    Send several key presses in ONE `input` invocation.

    Each `adb shell input` call costs hundreds of milliseconds to start on this
    handset, which is longer than the multi-tap window, so separate calls can
    never reproduce a fast double press. One invocation dispatches the events
    back to back, like a real finger.
    """
    codes = [f"KEYCODE_{d}" if d.isdigit() or d == "STAR" else d for d in digits]
    sh("shell", "input", "keyevent", *codes)


def main() -> int:
    sh("shell", "input", "keyevent", "KEYCODE_WAKEUP")
    time.sleep(0.5)
    sh("shell", "wm", "dismiss-keyguard")
    time.sleep(0.3)
    sh("shell", "am", "force-stop", "com.vortex.shell")
    sh("shell", "logcat", "-c")
    sh("shell", "am", "start", "-n", PKG)
    time.sleep(2.5)

    key("KEYCODE_2")                    # Messages
    time.sleep(1.0)
    key("KEYCODE_DPAD_CENTER")          # open first thread
    time.sleep(1.2)

    opened = [l for l in logs().splitlines() if "open thread" in l]
    if not opened:
        print("FAIL: no thread opened")
        return 1
    print(f"  {opened[-1].split('VortexShell:')[-1].strip()}")

    key("KEYCODE_DPAD_CENTER")  # begin reply
    time.sleep(0.6)

    # 2 twice -> 'b'; 4 once -> 'g'; 3 three times -> 'f'
    # (2=abc, 3=def, 4=ghi)
    seq("2", "2")
    time.sleep(1.1)             # let the cycle window lapse between letters
    seq("4")
    time.sleep(1.1)
    seq("3", "3", "3")
    time.sleep(1.1)

    lines = [l for l in logs().splitlines() if "compose=" in l]
    if not lines:
        print("FAIL: no compose activity logged")
        return 1

    final = lines[-1].split("compose=")[-1].strip().strip('"')
    print(f"  final composed text: {final!r}")

    ok = True
    if final != "bgf":
        print(f"  FAIL: expected 'bgf', got {final!r}")
        ok = False

    # backspace via '*'
    sh("shell", "input", "keyevent", "KEYCODE_STAR")
    time.sleep(0.8)
    after = [l for l in logs().splitlines() if "compose=" in l]
    if after:
        val = after[-1].split("compose=")[-1].strip().strip('"')
        print(f"  after backspace:     {val!r}")
        if val != "bg":
            print("  FAIL: backspace should leave 'bg'")
            ok = False
    else:
        print("  FAIL: backspace produced no log")
        ok = False

    print("\nPASS" if ok else "\nFAIL")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
