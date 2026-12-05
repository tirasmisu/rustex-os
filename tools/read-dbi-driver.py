#!/usr/bin/env python3
"""Read the stock kernel's `ddp_driver_dbi`, located via its module descriptor.

Descriptor found at file 0x13c9e64 (VA 0xc0e10664 area) matching the reference
layout exactly:

    module = 33 (DISP_MODULE_DBI)   type = 13 (DISP_T_DBI)   reg_num = 1
    name, dtname = "mediatek,dbi0", base = 0x14013000, irq = 242
    drv -> 0xc13d0ea0

Dumping that struct field by field gives the real addresses of the DBI engine's
init/config/start/set_lcm_utils, which the strings could never provide.
"""
import struct
import sys

VMLINUX = sys.argv[1] if len(sys.argv) > 1 else r"device-dump\kernel\vmlinux.bin"
BASE = 0xC0008000
DRV = 0xc13d0ea0
NPtr = 23

d = open(VMLINUX, "rb").read()
off = DRV - BASE
print(f"ddp_driver_dbi at VA {DRV:#x} (file {off:#08x})\n")

module = struct.unpack_from("<I", d, off)[0]
print(f"module = {module}  ({'DISP_MODULE_DBI' if module == 33 else '?'})\n")

names = ["init", "deinit", "config", "start", "trigger", "stop", "reset",
         "power_on", "power_off", "suspend", "resume", "is_idle", "is_busy",
         "dump_info", "bypass", "build_cmdq", "set_lcm_utils", "set_listener",
         "cmd", "ioctl", "enable_irq", "connect", "switch_to_nonsec"]

ptrs = struct.unpack_from(f"<{NPtr}I", d, off + 4)
for n, p in zip(names, ptrs):
    print(f"  {n:16} {p:#010x}  file {p - BASE:#08x}")

# How big is each function? Measure to the next distinct entry point, which is
# enough to know whether a body is real code or a one-instruction stub.
sizes = {}
uniq = sorted(set(ptrs))
for i, p in enumerate(uniq):
    nxt = uniq[i + 1] if i + 1 < len(uniq) else p + 0x200
    sizes[p] = nxt - p
print("\napproximate sizes (to next distinct entry point):")
for n, p in zip(names, ptrs):
    print(f"  {n:16} {sizes.get(p, 0):#6x} bytes")

print("\nfirst instructions:")
for n, p in zip(names, ptrs):
    if n not in ("config", "start", "set_lcm_utils", "init"):
        continue
    b = d[p - BASE:p - BASE + 32]
    print(f"  {n:14} {p:#010x}: {' '.join(f'{x:02x}' for x in b[:16])}")
