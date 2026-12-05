#!/usr/bin/env python3
"""Locate the shipped LCM_DRIVER structs and disassemble their backlight hooks.

LCM_DRIVER starts with `const char *name`, so a word pointing at the driver's
name string marks the struct. Slot order follows lcm_drv.h: set_backlight is
word 12, set_backlight_cmdq 13, suspend 4, resume 5.

    python tools/find-lcm-backlight.py [vmlinux.bin]
"""
import re
import struct
import subprocess
import sys

BASE = 0xC0008000
SLOTS = ["name", "set_util_funcs", "get_params", "init", "suspend", "resume",
         "init_power", "suspend_power", "resume_power", "update",
         "compare_id", "parse_dts", "set_backlight", "set_backlight_cmdq",
         "set_pwm", "get_pwm", "set_backlight_mode"]
DISASM = {"set_backlight", "set_backlight_cmdq", "suspend", "resume"}

path = sys.argv[1] if len(sys.argv) > 1 else "device-dump/kernel/vmlinux.bin"
d = open(path, "rb").read()


def disasm(va, length=0x180):
    off = va - BASE
    tmp = "/tmp/lcm-slice.bin"
    with open(tmp, "wb") as f:
        f.write(d[off:off + length])
    out = subprocess.run(
        ["arm-linux-gnueabi-objdump", "-D", "-b", "binary", "-m", "arm",
         f"--adjust-vma={va:#x}", tmp],
        capture_output=True, text=True, errors="replace").stdout
    lines = [l for l in out.splitlines() if re.match(r"\s*[0-9a-f]+:\t", l)]
    shown = []
    for l in lines:
        shown.append(l)
        if "pop\t" in l and "pc" in l or "bx\tlr" in l:
            break
    return "\n".join(shown)


for name in (b"st7789p3_dbi_4wire", b"gc9305_dbi_c_4wire"):
    i = 0
    while True:
        i = d.find(name + b"\0", i)
        if i < 0:
            break
        sva = BASE + i
        i += 1
        ptr = struct.pack("<I", sva)
        j = 0
        while True:
            j = d.find(ptr, j)
            if j < 0:
                break
            if j % 4:
                j += 1
                continue
            words = struct.unpack_from("<17I", d, j)
            fn = [w for w in words[1:6] if BASE <= w < BASE + len(d)]
            if len(fn) >= 3:
                print(f"\n##### {name.decode()} LCM_DRIVER @ {BASE + j:#x}")
                for k, w in enumerate(words):
                    print(f"  [{k:2}] {SLOTS[k]:<20} {w:#010x}")
                for k, w in enumerate(words):
                    if SLOTS[k] in DISASM and BASE <= w < BASE + len(d):
                        print(f"\n--- {name.decode()}.{SLOTS[k]} @ {w:#x}")
                        print(disasm(w))
            j += 4

for a in sys.argv[2:]:
    va = int(a, 16)
    print(f"\n--- helper @ {va:#x}")
    print(disasm(va))
