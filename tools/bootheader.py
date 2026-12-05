#!/usr/bin/env python3
"""Dump the Android boot image header, field by field.

Repacking has to reproduce this structure exactly: MTK's LK validates sizes and
will happily boot a garbage kernel if the header is merely self-consistent, so
every field is read and reported rather than assumed from platform defaults.
"""
import struct
import sys

path = sys.argv[1] if len(sys.argv) > 1 else r"device-dump\boot_a.live.bin"
d = open(path, "rb").read()

magic = d[:8]
if magic != b"ANDROID!":
    sys.exit(f"not a boot image (magic {magic!r})")

(kernel_size, kernel_addr, ramdisk_size, ramdisk_addr,
 second_size, second_addr, tags_addr, page_size,
 header_version, os_version) = struct.unpack_from("<10I", d, 8)

name = d[48:64].split(b"\0")[0]
cmdline = d[64:576].split(b"\0")[0]
img_id = d[576:608]
extra_cmdline = d[608:1632].split(b"\0")[0]

print(f"file            {path}  ({len(d):,} bytes)")
print(f"magic           {magic!r}")
print(f"kernel_size     {kernel_size:,}  @ {kernel_addr:#010x}")
print(f"ramdisk_size    {ramdisk_size:,}  @ {ramdisk_addr:#010x}")
print(f"second_size     {second_size:,}  @ {second_addr:#010x}")
print(f"tags_addr       {tags_addr:#010x}")
print(f"page_size       {page_size}")
print(f"header_version  {header_version}")
print(f"os_version      {os_version:#010x}")
print(f"name            {name!r}")
print(f"cmdline         {cmdline!r}")
print(f"extra_cmdline   {extra_cmdline!r}")
print(f"id              {img_id.hex()}")

# Header v1 adds the recovery_dtbo triple; v2 adds dtb_size/dtb_addr. These
# live past the 1632-byte v0 header, so a repack that ignores them silently
# drops a section.
if header_version >= 1:
    (recovery_dtbo_size,) = struct.unpack_from("<I", d, 1632)
    (recovery_dtbo_offset,) = struct.unpack_from("<Q", d, 1636)
    (header_size,) = struct.unpack_from("<I", d, 1644)
    print(f"recovery_dtbo   size={recovery_dtbo_size:,} off={recovery_dtbo_offset:#x}")
    print(f"header_size     {header_size}")
if header_version >= 2:
    (dtb_size,) = struct.unpack_from("<I", d, 1648)
    (dtb_addr,) = struct.unpack_from("<Q", d, 1652)
    print(f"dtb             size={dtb_size:,} addr={dtb_addr:#x}")


off = page_size
print(f"\nsections (page-aligned at {page_size}):")
for label, size in (("kernel", kernel_size), ("ramdisk", ramdisk_size),
                    ("second", second_size)):
    print(f"  {label:8} {off:#010x} .. {off + size:#010x}")
    off += (size + page_size - 1) // page_size * page_size
print(f"  end      {off:#010x}   trailing {len(d) - off:,} bytes")
if len(d) - off > 0:
    tail = d[off:]
    print(f"  trailing magic {tail[:8]!r}")
