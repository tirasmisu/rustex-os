"""Parse an AVB vbmeta image and list its descriptors.

This answers one question: does verified boot carry a hash for the lk partition?
If it does, editing lk necessarily invalidates that hash, which is what produces
the "device is corrupt" screen. If it does not, the corruption report comes from
somewhere else and re-signing lk would fix nothing.

Two details that are easy to get wrong and produce nonsense output:

  * AVB is big-endian on the wire.
  * hash/signature/public-key offsets are relative to the start of their own
    block (authentication block for hash+signature, auxiliary block for the
    public key and the descriptors), not to the start of the file.

    python tools/avb-inspect.py device-dump/vbmeta_a.live.bin
"""

from __future__ import annotations

import argparse
import hashlib
import struct
import sys

HEADER_SIZE = 256

# (name, format) in on-wire order, big-endian.
HEADER_FIELDS = [
    ("magic", "4s"),
    ("version_major", "I"),
    ("version_minor", "I"),
    ("auth_block_size", "Q"),
    ("aux_block_size", "Q"),
    ("algorithm", "I"),
    ("hash_off", "Q"),
    ("hash_size", "Q"),
    ("sig_off", "Q"),
    ("sig_size", "Q"),
    ("pkey_off", "Q"),
    ("pkey_size", "Q"),
    ("pkmd_off", "Q"),
    ("pkmd_size", "Q"),
    ("desc_off", "Q"),
    ("desc_size", "Q"),
    ("rollback_index", "Q"),
    ("flags", "I"),
    ("rollback_location", "I"),
    ("release_string", "48s"),
    ("reserved", "80s"),
]

TAGS = {0: "PROPERTY", 1: "HASHTREE", 2: "HASH", 3: "KERNEL_CMDLINE", 4: "CHAIN_PARTITION"}

ALGOS = {
    0: "NONE", 1: "SHA256_RSA2048", 2: "SHA256_RSA4096", 3: "SHA256_RSA8192",
    4: "SHA512_RSA2048", 5: "SHA512_RSA4096", 6: "SHA512_RSA8192",
}


def parse_header(data: bytes, base: int) -> dict:
    out = {}
    off = base
    for name, fmt in HEADER_FIELDS:
        sz = struct.calcsize(fmt)
        out[name] = struct.unpack_from(">" + fmt, data, off)[0]
        off += sz
    return out


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("image")
    args = ap.parse_args()

    data = open(args.image, "rb").read()
    print(f"image {args.image}  ({len(data)} bytes)")

    base = data.find(b"AVB0")
    if base < 0:
        print("  no AVB0 magic in this image")
        return 1
    print(f"  AVB0 magic at 0x{base:x}")

    h = parse_header(data, base)
    auth = h["auth_block_size"]
    aux = h["aux_block_size"]
    auth_base = base + HEADER_SIZE
    aux_base = auth_base + auth

    print(f"  avb version     {h['version_major']}.{h['version_minor']}")
    print(f"  algorithm       {ALGOS.get(h['algorithm'], h['algorithm'])}")
    print(f"  auth block      {auth} bytes at 0x{auth_base:x}")
    print(f"  aux block       {aux} bytes at 0x{aux_base:x}")
    print(f"  hash            size {h['hash_size']}")
    print(f"  signature       size {h['sig_size']}")
    print(f"  public key      size {h['pkey_size']}")
    print(f"  descriptors     aux+0x{h['desc_off']:x}, {h['desc_size']} bytes")
    print(f"  rollback index  {h['rollback_index']}")
    print(f"  flags           0x{h['flags']:08x}")
    rel = h["release_string"].split(b"\0")[0].decode(errors="replace")
    print(f"  release         {rel!r}")

    if h["pkey_size"]:
        pk = data[aux_base + h["pkey_off"]: aux_base + h["pkey_off"] + h["pkey_size"]]
        print(f"  public key      {len(pk)} bytes, sha256 {hashlib.sha256(pk).hexdigest()}")

    # ---- descriptors ---------------------------------------------------
    ptr = aux_base + h["desc_off"]
    end = ptr + h["desc_size"]
    names: list[str] = []
    print(f"\ndescriptors ({h['desc_size']} bytes at 0x{ptr:x}):")
    while ptr + 16 <= end:
        tag, num = struct.unpack_from(">QQ", data, ptr)
        body = ptr + 16
        if tag == 2:
            img_sz = struct.unpack_from(">Q", data, body)[0]
            halg = data[body + 8:body + 40].split(b"\0")[0].decode(errors="replace")
            pn_len, salt_len, dig_len, df = struct.unpack_from(">IIII", data, body + 40)
            o = body + 56
            name = data[o:o + pn_len].decode(errors="replace")
            digest = data[o + pn_len + salt_len: o + pn_len + salt_len + dig_len]
            names.append(name)
            print(f"  HASH            {name!r}")
            print(f"                  image_size {img_sz}  hash_alg {halg!r}")
            print(f"                  digest {digest.hex()}")
            print(f"                  salt_len {salt_len}  digest_len {dig_len}  flags 0x{df:x}")
        elif tag == 1:
            halg = data[body + 16:body + 48].split(b"\0")[0].decode(errors="replace")
            pn_len, _sl, _dl = struct.unpack_from(">III", data, body + 48)
            name = data[body + 60:body + 60 + pn_len].decode(errors="replace")
            names.append(name)
            print(f"  HASHTREE        {name!r}  hash_alg {halg!r}")
        elif tag == 4:
            pn_len = struct.unpack_from(">I", data, body + 8)[0]
            name = data[body + 12: body + 12 + pn_len].decode(errors="replace")
            names.append(name)
            print(f"  CHAIN_PARTITION {name!r}")
        elif tag == 3:
            n = struct.unpack_from(">I", data, body)[0]
            print(f"  KERNEL_CMDLINE  {data[body + 4:body + 4 + n].decode(errors='replace')!r}")
        else:
            print(f"  {TAGS.get(tag, tag)}  {num} bytes")
        if num == 0:
            print("  (zero-length descriptor, stopping)")
            break
        ptr = body + num

    print(f"\npartitions covered: {', '.join(names) if names else '(none)'}")
    covered = [n for n in names if n == "lk" or n.startswith("lk")]
    print(f"is lk covered? {'YES ' + str(covered) if covered else 'NO'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
