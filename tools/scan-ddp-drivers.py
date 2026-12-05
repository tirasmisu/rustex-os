#!/usr/bin/env python3
"""Find every `struct DDP_MODULE_DRIVER` in the stock kernel image by shape.

String references failed to locate the DBI engine: the `ddp_dbi_*` names live in
a merged, alphabetically sorted `__func__` blob rather than as directly
referenced literals. So identify the structs structurally instead:

    +0x00  enum DISP_MODULE_ENUM  -> a small integer (0 .. 64)
    +0x04  init                    \
    ...    23 function pointers     > every one inside .text, word aligned
    +0x5c  switch_to_nonsec        /

A small integer followed by 23 valid code pointers occurs only for these
tables. Printing them all in file order shows the module clustering (dsi/dbi/
pwm sit next to each other in the enum), which identifies DBI even if the
shipping build numbers its modules differently from our reference tree.
"""
import struct
import sys

VMLINUX = sys.argv[1] if len(sys.argv) > 1 else r"device-dump\kernel\vmlinux.bin"
BASE = 0xC0008000
NPtr = 23
STRUCT_SIZE = 4 + NPtr * 4
# .text is everything before .rodata; on this image that boundary is well under
# 1 MiB of .rodata, and code pointers never exceed this.
CODE_LO = BASE
CODE_HI = BASE + 0x0E00000

d = open(VMLINUX, "rb").read()


def code_va(off):
    return BASE + off


def main():
    # Scan only the data half of the image: text pointers are stored in .data /
    # .rodata, never inside .text itself.
    found = []
    for off in range(0x0E00000, len(d) - STRUCT_SIZE, 4):
        module = struct.unpack_from("<I", d, off)[0]
        if module > 64:
            continue
        ptrs = struct.unpack_from(f"<{NPtr}I", d, off + 4)
        if all(CODE_LO <= p < CODE_HI and (p & 3) == 0 for p in ptrs):
            found.append((off, module, ptrs))

    print(f"candidate DDP_MODULE_DRIVER structs: {len(found)}\n")
    names = ["init", "deinit", "config", "start", "trigger", "stop", "reset",
             "power_on", "power_off", "suspend", "resume", "is_idle",
             "is_busy", "dump_info", "bypass", "build_cmdq", "set_lcm_utils",
             "set_listener", "cmd", "ioctl", "enable_irq", "connect",
             "switch_to_nonsec"]
    for off, module, ptrs in found:
        print(f"@ file {off:#08x}  VA {code_va(off):#010x}  module={module}")
        for n, p in zip(names, ptrs):
            print(f"    {n:16} {p:#010x}")
        print()
    return 0


if __name__ == "__main__":
    sys.exit(main())
