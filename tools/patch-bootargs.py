#!/usr/bin/env python3
"""Cut the boot-time power demand by rewriting kernel bootargs in the DTB.

Why
---
The brownout is a *current* problem, not only a charge problem: the kernel's
boot transient on a flat cell sags VBUS below the PMIC's threshold and resets
the phone. Adding charge is one way to clear it. Lowering the transient is the
other, and it is free of waiting.

The stock bootargs shipped with this phone carry settings meant for Android
development, not for a stub whose entire job is to sleep and read sysfs:

    slub_debug=OFZPU     every slab allocation gets poisoned, sanity-checked and
                         traced. Enormous CPU and RAM cost during boot.
    page_owner=on        every page allocation records a stack trace.
    maxcpus=8            brings up all cores to run one mostly-idle process.

Dropping those shortens and flattens the boot transient, which is exactly the
spike that triggers the reset.

How the edit stays safe
-----------------------
A DTB is a packed structure of offset/length tables, so changing a string's
length would invalidate every offset after it. Every substitution here is
therefore length-preserving: a removed argument is replaced with the same
number of spaces (the kernel's argument splitter treats runs of whitespace as
separators), and maxcpus only changes its digit.

Nothing outside the bootargs string is touched, and the tool refuses to write
if the argued length does not match.

Usage
-----
    python tools\\patch-bootargs.py --report build/boot_a.tele.trim.img
    python tools\\patch-bootargs.py build/boot_a.stub.trim.img build/boot_a.low.img
"""

import argparse
import os
import sys

FDT_MAGIC = b"\xd0\x0d\xfe\xed"


def find_bootargs(data):
    """Locate the bootargs value. Returns (start, end) of the string."""
    dtb = data.find(FDT_MAGIC)
    if dtb < 0:
        raise ValueError("no FDT magic in this image")

    # The bootargs value is a NUL-terminated string inside the DTB's strings
    # block. Anchor on "console=" because every MTK bootargs line has it, then
    # walk back to the enclosing NUL.
    pos = data.find(b"console=", dtb)
    if pos < 0:
        raise ValueError("no console= string found; refusing to guess")
    start = data.rfind(b"\x00", 0, pos) + 1
    end = data.find(b"\x00", start)
    if end < 0:
        raise ValueError("bootargs string is not NUL-terminated")
    return start, end


# Each entry: (needle, replacement). Replacement must be the same length.
EDITS = [
    # Our init does not need eight cores; one is plenty and costs far less to
    # bring up.
    ("maxcpus=8", "maxcpus=1"),
    # Debug SLUB: poison + sanity checks + tracing on every allocation.
    ("slub_debug=OFZPU", " " * len("slub_debug=OFZPU")),
    # Page-owner tracking: a stack trace per page allocation.
    ("page_owner=on", " " * len("page_owner=on")),
    # THE BIG ONE. `console=tty0` binds the kernel console to the framebuffer,
    # which makes the kernel initialise MTK_FB and drive the panel and its
    # backlight during boot (CONFIG_FB=y, CONFIG_MTK_FB=y,
    # CONFIG_DRM_FBDEV_EMULATION=y in this build). Panel plus backlight is
    # 100-200 mA -- more than a nearly empty cell can give without sagging, and
    # it lands at a fixed point in boot, which is why every failed attempt died
    # after the same ~20 s. A charging stub has no reason to draw anything.
    ("console=tty0", " " * len("console=tty0")),
]


def patch(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("src")
    ap.add_argument("dst", nargs="?")
    ap.add_argument("--report", action="store_true")
    ap.add_argument("--keep-debug", action="store_true",
                    help="leave slub_debug/page_owner alone, only cap CPUs")
    ap.add_argument("--keep-panel", action="store_true",
                    help="leave console=tty0 so the framebuffer is up for /init to draw")
    args = ap.parse_args()

    data = bytearray(open(args.src, "rb").read())
    start, end = find_bootargs(data)
    original = bytes(data[start:end]).decode("ascii", "replace")

    print(f"{args.src}")
    print(f"  bootargs at {start:#x}..{end:#x} ({end - start} bytes)")
    print(f"  before: {original.strip()}")

    if args.keep_debug:
        edits = EDITS[:1]
    elif args.keep_panel:
        edits = [e for e in EDITS if e[0] != "console=tty0"]
    else:
        edits = EDITS
    applied = 0
    for needle, repl in edits:
        assert len(needle) == len(repl), f"{needle!r} changes string length"
        blob = bytes(data[start:end])
        if needle.encode() not in blob:
            print(f"  skip {needle!r}: not present")
            continue
        data[start:start + (end - start)] = blob.replace(needle.encode(),
                                                         repl.encode())
        applied += 1
        print(f"  edit {needle!r} -> {repl.strip() or '(spaces)'!r}")

    after_start, after_end = find_bootargs(data)
    if (after_end - after_start) != (end - start):
        print("length changed; refusing to write", file=sys.stderr)
        return 1
    print(f"  after:  {bytes(data[after_start:after_end]).decode('ascii', 'replace').strip()}")

    if args.report or not args.dst:
        return 0
    if applied == 0:
        print("nothing changed; not writing", file=sys.stderr)
        return 1
    open(args.dst, "wb").write(bytes(data))
    print(f"  wrote {args.dst} ({os.path.getsize(args.dst):,} bytes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(patch(sys.argv))
