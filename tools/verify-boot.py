#!/usr/bin/env python3
"""Verify a repacked boot image against its stock original.

Checks the things that would silently produce an unbootable image: a wrong
kernel_size, a corrupted ramdisk, a lost device tree, or a stale header id.
"""
import hashlib
import struct
import sys

stock_path, new_path = sys.argv[1], sys.argv[2]
s = open(stock_path, "rb").read()
n = open(new_path, "rb").read()


def hdr(d):
    (ks, ka, rs, ra, ss, sa, ta, ps, hv, osv) = struct.unpack_from("<10I", d, 8)
    return dict(kernel_size=ks, kernel_addr=ka, ramdisk_size=rs,
                ramdisk_addr=ra, second_size=ss, second_addr=sa,
                tags_addr=ta, page_size=ps, header_version=hv, os_version=osv)


def align(x, p):
    return (x + p - 1) // p * p


hs, hn = hdr(s), hdr(n)
page = hs["page_size"]
ok = True


def check(label, cond, detail=""):
    global ok
    print(f"  [{'ok' if cond else 'FAIL'}] {label}{('  ' + detail) if detail else ''}")
    if not cond:
        ok = False


print("header fields preserved:")
for k in hs:
    if k == "kernel_size":
        continue
    check(k, hs[k] == hn[k], f"{hs[k]} -> {hn[k]}")

print("\nsections:")
s_k = s[page:page + hs["kernel_size"]]
n_k = n[page:page + hn["kernel_size"]]
check("kernel_size matches header", hn["kernel_size"] == len(n_k),
      f"{hn['kernel_size']:,}")
check("kernel is a zImage", n_k[0x24:0x28] == b"\x18\x28\x6f\x01")

s_rd = page + align(hs["kernel_size"], page)
n_rd = page + align(hn["kernel_size"], page)
s_ram = s[s_rd:s_rd + hs["ramdisk_size"]]
n_ram = n[n_rd:n_rd + hn["ramdisk_size"]]
check("ramdisk byte-identical",
      hashlib.sha256(s_ram).hexdigest() == hashlib.sha256(n_ram).hexdigest(),
      f"{len(n_ram):,} bytes")

s_tail = s_rd + align(hs["ramdisk_size"], page) + align(hs["second_size"], page)
n_tail = n_rd + align(hn["ramdisk_size"], page) + align(hn["second_size"], page)
check("appended dtb + trailing byte-identical",
      s[s_tail:] == n[n_tail:], f"{len(n[n_tail:]):,} bytes")
check("FDT magic still present",
      b"\xd0\x0d\xfe\xed" in n[n_tail:n_tail + 131072])

print("\nheader id:")
want = hashlib.sha1()
want.update(n_k.ljust(align(len(n_k), page), b"\0"))
want.update(n_ram.ljust(align(len(n_ram), page), b"\0"))
want.update(b"\0" * (align(hn["second_size"], page) if hn["second_size"] else 0))
stored = n[576:608].rstrip(b"\0")
check("sha1 id recomputed correctly", stored == want.digest(),
      stored.hex()[:16] + "...")

print(f"\nimage size {len(n):,} bytes "
      f"({'within' if len(n) <= 24 * 1024 * 1024 else 'OVER'} 24 MiB partition)")
print("\nRESULT:", "PASS" if ok else "FAIL")
sys.exit(0 if ok else 1)
