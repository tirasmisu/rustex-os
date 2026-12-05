#!/usr/bin/env python3
"""Is AVB actually verifying boot_a on this device?

load_vfy_boot() tolerates a verification *error* only if slot_data still comes
back populated. It does not, so boot info is never loaded and LK asserts. That
means a custom boot image can only boot if AVB stops objecting to it - so first
establish whether AVB is genuinely hashing boot_a today.

Two things to check:
  1. an AVB0 footer at the end of the boot_a partition (that is what AVB hashes)
  2. the vbmeta partition's magic
"""
import struct

boot = open(r"device-dump\boot_a.live.bin", "rb").read()
vbmeta = open(r"device-dump\vbmeta_a.live.bin", "rb").read()

print(f"boot_a  {len(boot):,} bytes")
print(f"vbmeta  {len(vbmeta):,} bytes\n")

print("=== boot_a AVB footer (last 64 bytes of the partition) ===")
footer = boot[-64:]
print("  magic        :", footer[:4])
if footer[:4] == b"AVBf":
    ver_major, ver_minor = struct.unpack_from(">II", footer, 4)
    orig_size, vbmeta_off, vbmeta_sz = struct.unpack_from(">QQQ", footer, 12)
    print(f"  version      : {ver_major}.{ver_minor}")
    print(f"  orig size    : {orig_size:,}")
    print(f"  vbmeta offset: {vbmeta_off:,}  size {vbmeta_sz:,}")
    print(f"  -> AVB hashes the first {orig_size:,} bytes of boot_a")
    print(f"  -> our image is 25,088,000 bytes; stale bytes past it remain in the partition")
else:
    print("  no AVB footer -> boot_a is not AVB-verified")

print("\n=== vbmeta_a magic ===")
print("  first 4 bytes:", vbmeta[:4])
print("  all-zero?    :", not any(vbmeta[:4096]))
if vbmeta[:4] == b"AVB0":
    print("  -> valid vbmeta image present, AVB is live")
else:
    print("  -> vbmeta header is NOT an AVB0 image -> avb_slot_verify cannot verify anything")
