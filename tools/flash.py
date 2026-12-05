"""Flash a boot image in one step: ask the running OS for fastboot, wait, write boot_a.

    python tools/flash.py build/boot_A.v157.img

Why one script: the two halves fail in ways that look like each other. Asking the OS
for fastboot tears down the serial port (a ClearCommError mid-read), and a separate
flash step that then finds no fastboot device reports a bootloader problem when the
real story is "the reboot never happened". Keeping them together lets the wait be
generous and the errors be specific.

The image path is required and normalised: a Windows path passed through bash loses
its backslashes, and fastboot then reports "cannot load", which reads like a corrupt
image rather than a mangled argument.
"""
import os
import subprocess
import sys
import time

sys.path.insert(0, "tools")

FB = r"C:\CMDLINETOOLSANDROID\fastboot.exe"


def fastboot(*args, timeout=300):
    p = subprocess.run([FB] + list(args), capture_output=True, text=True, timeout=timeout)
    out = ((p.stdout or "") + (p.stderr or "")).strip()
    print("$ fastboot %s\n%s" % (" ".join(args), out), flush=True)
    return p.returncode


def wait_fastboot(seconds=120):
    end = time.time() + seconds
    while time.time() < end:
        p = subprocess.run([FB, "devices"], capture_output=True, text=True, timeout=60)
        if p.stdout and p.stdout.strip():
            print("fastboot saw: %s" % p.stdout.strip(), flush=True)
            return True
        time.sleep(2)
    return False


def main():
    if len(sys.argv) < 2:
        sys.exit("usage: flash.py <boot image> [--no-reboot-request]")
    img = os.path.abspath(sys.argv[1]).replace("\\", "/")
    if not os.path.isfile(img):
        sys.exit("no such image: %s" % img)

    if "--no-reboot-request" not in sys.argv:
        # Imported late: the serial stack is only needed for this half, and a fastboot
        # session that is already up should not require the port to be free.
        from vxconsole import Console

        try:
            c = Console()
            c.cmd("fb", wait=6)
        except Exception as e:
            # Expected: the phone reboots out from under the read.
            print("console went away (reboot requested): %s" % type(e).__name__, flush=True)

    if not wait_fastboot():
        sys.exit("no fastboot device appeared")

    if fastboot("flash", "boot_a", img) != 0:
        sys.exit("flash FAILED; still in fastboot so it can be retried")
    fastboot("reboot")


main()
