#!/usr/bin/env python3
"""Disassemble a VA range of the raw decompressed kernel image.

vmlinux.bin is a flat binary with no ELF headers, so objdump needs the binary
input format plus an adjusted VMA to make branch targets readable.
"""
import os
import subprocess
import sys

VMLINUX = os.environ.get(
    "VMLINUX", r"device-dump\kernel\vmlinux.bin").replace("\\", "/")
BASE = 0xC0008000
OBJDUMP = "arm-linux-gnueabi-objdump"


def disasm(va, length, label=""):
    d = open(VMLINUX, "rb").read()
    off = va - BASE
    if off < 0 or off + length > len(d):
        print(f"  [{label}] range outside image")
        return
    tmp = os.path.join(os.environ.get("TEMP", "/tmp"), "slice.bin")
    with open(tmp, "wb") as f:
        f.write(d[off:off + length])
    out = subprocess.run(
        [OBJDUMP, "-D", "-b", "binary", "-m", "arm",
         f"--adjust-vma={va:#x}", tmp],
        capture_output=True, text=True, errors="replace")
    print(f"\n===== {label}  {va:#010x} .. {va + length:#010x} "
          f"({length:#x} bytes) =====")
    for line in out.stdout.splitlines():
        if "Disassembly" in line or line.strip() == "":
            continue
        print(line)
    if out.stderr.strip():
        print("stderr:", out.stderr.strip()[:300])


if __name__ == "__main__":
    if len(sys.argv) >= 3:
        disasm(int(sys.argv[1], 16), int(sys.argv[2], 16),
               sys.argv[3] if len(sys.argv) > 3 else "")
    else:
        # Default: the DBI engine entry points found via the module descriptor.
        disasm(0xc085813c, 0x84, "ddp_dbi_init")
        disasm(0xc08581c0, 0x380, "ddp_dbi_deinit")
