"""Flash a boot image over fastboot instead of BROM.

Why this exists: the preloader/DA path writes at ~90 KB/s, so 24 MB takes about
four and a half minutes, and its closing `reset` wedges the COM port on this unit
(PermissionError 13), which costs a manual power cycle and leaves the port dead
for a while. The same image over fastboot is done in under two seconds and the
reboot is clean.

The catch, and the reason BROM stays in the toolbox: fastboot needs stock LK plus
our init alive enough to run the `fb` command, which reboots with the "bootloader"
reason LK understands. When the image on the eMMC does not boot at all -- a kernel
that panics, a ramdisk the kernel rejects -- nothing can ask LK for fastboot, so
`tools/flash-v95.py` and friends remain the recovery path.

Measured 2026-11-23, same 24 MB image:
    BROM      ~315 s, then a wedged port and a manual power cycle
    fastboot   1.7 s, then `fastboot reboot`

Usage:
    python tools/flash-fastboot.py                 # newest build/boot_A.v*.img
    python tools/flash-fastboot.py build/boot_A.v96.img
    python tools/flash-fastboot.py --reboot-only    # leave fastboot, boot normally
"""
import glob
import os
import re
import subprocess
import sys

FASTBOOT = r"C:\CMDLINETOOLSANDROID\fastboot.exe"


def run(args, timeout=120):
    p = subprocess.run([FASTBOOT] + args, capture_output=True, text=True,
                       timeout=timeout)
    return p.returncode, (p.stdout or "") + (p.stderr or "")


def devices():
    rc, out = run(["devices"])
    return [line.split()[0] for line in out.splitlines()
            if re.match(r"^\S+\s+fastboot", line)]


def newest_image():
    imgs = glob.glob("build/boot_A.v*.img")
    if not imgs:
        raise SystemExit("no build/boot_A.v*.img; build one first")

    def ver(p):
        m = re.search(r"v(\d+)\.img$", p)
        return int(m.group(1)) if m else -1

    return max(imgs, key=ver)


def main():
    args = sys.argv[1:]
    reboot_only = "--reboot-only" in args
    args = [a for a in args if not a.startswith("--")]

    found = devices()
    if not found:
        raise SystemExit(
            "no fastboot device. If the phone is running:\n"
            "  python tools/console.py fb      (or type `fb` on the console)\n"
            "If the image on the eMMC does not boot, fastboot is unreachable by\n"
            "design; use the BROM script instead (tools/flash-v95.py)."
        )
    print("fastboot device: %s" % ", ".join(found))

    if reboot_only:
        print(run(["reboot"])[1].strip())
        return

    img = args[0] if args else newest_image()
    if not os.path.exists(img):
        raise SystemExit("missing %s" % img)
    print("flashing %s (%.1f MB)" % (img, os.path.getsize(img) / 1048576))

    rc, out = run(["flash", "boot", img])
    print(out.strip())
    if rc != 0:
        raise SystemExit("flash failed (rc=%d)" % rc)

    print(run(["reboot"])[1].strip())
    print("rebooting; the console should show up on COM9 in ~15 s")


if __name__ == "__main__":
    main()
