#!/usr/bin/env python3
"""Build a gzipped cpio (newc) ramdisk containing our own /init.

The kernel's rootfs is whatever this archive holds, and it executes /init from
it. So a ramdisk with exactly one executable in it is a complete, if extremely
minimal, Android-free userspace.

Only what PID 1 needs to start is included. /proc, /sys, /dev and /tmp are made
as directory entries so they exist before mount(2) runs and so the archive looks
like something a normal ramdisk unpacker will accept; vortex-init mounts over
them at startup.

Usage:
    python tools/mk-init-ramdisk.py --init os/target/.../vortex-init \
                                    --out build/ramdisk-init.cpio.gz
"""
import argparse
import gzip
import os
import struct
import sys
import time

# newc header: magic + 13 fields, each 8 hex digits, then the NUL-terminated name.
NEWC_MAGIC = b"070701"
HEADER = 110


def pad_to4(b):
    """Pad so the running total is 4-byte aligned.

    Critical subtlety: the header is 110 bytes, and 110 is *not* a multiple of 4.
    Aligning the name on its own is wrong by 2 bytes, which is exactly what makes
    GNU cpio report "skipped 2 bytes of junk" and then fail on the next entry.
    """
    return b + b"\0" * ((4 - len(b) % 4) % 4)


def entry(name, mode, data=b"", ino=1, nlink=1, rdevmajor=0, rdevminor=0):
    name_b = name.encode() + b"\0"
    fields = (
        ino, mode, 0, 0, nlink, int(time.time()),
        len(data), 0, 0, rdevmajor, rdevminor, len(name_b), 0,
    )
    out = NEWC_MAGIC + b"".join(b"%08X" % f for f in fields)
    out = pad_to4(out + name_b)
    out = pad_to4(out + data)
    return out


def trailer():
    return entry("TRAILER!!!", 0, b"", ino=0, nlink=1)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--init", required=True, help="static ARM binary for /init")
    ap.add_argument("--out", required=True)
    ap.add_argument("--ramdisk-name", default="init",
                    help="name of the PID 1 binary inside the archive")
    args = ap.parse_args()

    if not os.path.isfile(args.init):
        sys.exit(f"missing init binary: {args.init}")
    blob = open(args.init, "rb").read()

    # Guard against the mistakes that would waste a flash: a dynamically linked
    # binary finds no loader in an empty rootfs and dies before printing anything.
    #
    # Program headers are not the signal -- every binary has PT_LOAD segments.
    # The signal is the presence of PT_INTERP (a request for an ELF interpreter)
    # or PT_DYNAMIC (a need for runtime relocation), neither of which exists in
    # an empty ramdisk.
    if blob[:4] != b"\x7fELF":
        sys.exit(f"{args.init} is not an ELF file")
    if blob[4] != 1:
        sys.exit(f"{args.init} is not a 32-bit ELF (class {blob[4]})")
    if struct.unpack_from("<H", blob, 18)[0] != 40:
        sys.exit(f"{args.init} is not ARM (e_machine "
                 f"{struct.unpack_from('<H', blob, 18)[0]})")
    phoff, = struct.unpack_from("<I", blob, 0x1C)
    phentsize, phnum = struct.unpack_from("<HH", blob, 0x2A)
    if not phoff or not phnum:
        sys.exit(f"{args.init} has no program headers; not loadable")
    for i in range(phnum):
        p_type, = struct.unpack_from("<I", blob, phoff + i * phentsize)
        if p_type == 3:
            sys.exit(f"{args.init} has PT_INTERP: it is dynamically linked and "
                     "would fail to start in an empty rootfs")
        if p_type == 2:
            sys.exit(f"{args.init} has PT_DYNAMIC: it needs a dynamic loader")

    out = bytearray()
    out += entry(".", 0o040755, ino=1, nlink=3)
    out += entry("proc", 0o040755, ino=2, nlink=2)
    out += entry("sys", 0o040755, ino=3, nlink=2)
    out += entry("dev", 0o040755, ino=4, nlink=2)
    out += entry("tmp", 0o040755, ino=5, nlink=2)
    # 0o100755: a regular file, rwxr-xr-x. PID 1 has to be executable by the
    # kernel, and 0755 is what a real ramdisk uses.
    out += entry(args.ramdisk_name, 0o100755, data=blob, ino=6)
    out += entry("init.rc", 0o100644, data=b"# unused: vortex-init is PID 1\n",
                 ino=7)
    out += trailer()

    # gzip: the kernel sniffs the magic and decompresses a compressed cpio.
    # mtime=0 keeps the archive byte-identical across builds, so a rebuild that
    # changes nothing produces the same sha256 and can be detected as a no-op.
    with gzip.GzipFile(args.out, "wb", compresslevel=9, mtime=0) as f:
        f.write(out)

    print(f"init      {args.init}  ({len(blob):,} bytes)")
    print(f"cpio      {len(out):,} bytes ({len(out)//512} x 512)")
    print(f"wrote     {args.out}  ({os.path.getsize(args.out):,} bytes gz)")


if __name__ == "__main__":
    main()
