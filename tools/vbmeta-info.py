#!/usr/bin/env python3
"""Decode the vbmeta_a header enough to see whether verification is enforced.

avb_vbmeta_image header is big-endian. flags is at offset 120:
    bit 0 (1) = HASHTREE_DISABLED
    bit 1 (2) = VERIFICATION_DISABLED

If VERIFICATION_DISABLED is set, avb_slot_verify does not hash boot_a and our
custom image should boot - so seeing it clear tells us AVB really is gating.
"""
import struct

d = open(r"device-dump\vbmeta_a.live.bin", "rb").read()

magic = d[:4]
(two_maj, two_min) = struct.unpack_from(">II", d, 4)
auth_sz, aux_sz = struct.unpack_from(">QQ", d, 12)
algo = struct.unpack_from(">I", d, 28)[0]
hash_off, hash_sz = struct.unpack_from(">QQ", d, 32)
sig_off, sig_sz = struct.unpack_from(">QQ", d, 48)
pk_off, pk_sz = struct.unpack_from(">QQ", d, 64)
desc_off, desc_sz = struct.unpack_from(">QQ", d, 96)
rollback = struct.unpack_from(">Q", d, 112)[0]
flags = struct.unpack_from(">I", d, 120)[0]
ril = struct.unpack_from(">I", d, 124)[0]
release = d[128:176].split(b"\0")[0].decode("ascii", "replace")

print(f"magic      : {magic}")
print(f"libavb     : {two_maj}.{two_min}")
print(f"auth/aux   : {auth_sz} / {aux_sz}")
print(f"algorithm  : {algo}  (0 = NONE, unsigned)")
print(f"hash       : off {hash_off} size {hash_sz}")
print(f"signature  : off {sig_off} size {sig_sz}  <- {sig_sz} bytes of signature, if signed")
print(f"public key : off {pk_off} size {pk_sz}")
print(f"descriptors: off {desc_off} size {desc_sz}")
print(f"rollback   : {rollback}")
print(f"flags      : {flags:#x}  hashtree_disabled={bool(flags & 1)} "
      f"verification_disabled={bool(flags & 2)}")
print(f"release    : {release!r}")

if flags & 2:
    print("\n-> verification is DISABLED; AVB should not be gating boot_a")
else:
    print("\n-> verification is ENABLED; a modified boot_a cannot pass")
    print("   fix: write a vbmeta with flags=3 (hashtree+verification disabled)")
