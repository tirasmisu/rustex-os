#!/usr/bin/env python3
"""Work out what the boot header's 20-byte `id` field is actually a hash of.

repack-boot.py assumes id = sha1(page-aligned kernel + ramdisk + second stage)
and verify-boot.py only proves that assumption reproduces itself. If LK uses a
different rule, our image is self-consistent but rejected on device.

The stock image's stored id is ground truth, so test candidate formulas against
it. Only the formula that reproduces the stock id can be trusted.
"""
import hashlib
import struct
import sys

path = sys.argv[1] if len(sys.argv) > 1 else r"device-dump\boot_a.live.bin"
d = open(path, "rb").read()

(kernel_size, kernel_addr, ramdisk_size, ramdisk_addr, second_size, second_addr,
 tags_addr, page_size, header_version, os_version) = struct.unpack_from("<10I", d, 8)

stored_id = d[0x240:0x254]
print(f"{path}")
print(f"  kernel {kernel_size:,}  ramdisk {ramdisk_size:,}  second {second_size:,}")
print(f"  page {page_size}  header_version {header_version}")
print(f"  stored id {stored_id.hex()}")

kp = (kernel_size + page_size - 1) // page_size * page_size
rp = (ramdisk_size + page_size - 1) // page_size * page_size
sp = (second_size + page_size - 1) // page_size * page_size

k_off = page_size
r_off = k_off + kp
s_off = r_off + rp

kernel = d[k_off:k_off + kernel_size]
ramdisk = d[r_off:r_off + ramdisk_size]
second = d[s_off:s_off + second_size]

cands = {
    "sha1(kernel)": hashlib.sha1(kernel).digest(),
    "sha1(kernel padded)": hashlib.sha1(d[k_off:k_off + kp]).digest(),
    "sha1(kernel+ramdisk)": hashlib.sha1(kernel + ramdisk).digest(),
    "sha1(kernelpad+ramdiskpad)": hashlib.sha1(d[k_off:k_off + kp] +
                                              d[r_off:r_off + rp]).digest(),
    "sha1(kpad+rpad+second)": hashlib.sha1(d[k_off:k_off + kp] +
                                           d[r_off:r_off + rp] +
                                           d[s_off:s_off + sp]).digest(),
    "sha1(all, unpadded)": hashlib.sha1(kernel + ramdisk + second).digest(),
    "sha1(page1 header+kernelpad)": hashlib.sha1(d[0:r_off]).digest(),
}

print("\n  candidate hashes:")
hit = None
for name, v in cands.items():
    ok = v == stored_id
    print(f"    {'MATCH ' if ok else '      '} {name:32} {v.hex()}")
    if ok:
        hit = name

print("\nRESULT:", f"id algorithm = {hit}" if hit else "no candidate matches")
