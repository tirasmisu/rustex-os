#!/usr/bin/env python3
"""Build a cpio (newc) ramdisk containing our own /init.

The kernel's rootfs is whatever this archive holds, and it executes /init from
it. So a ramdisk with exactly one executable in it is a complete, if extremely
minimal, Android-free userspace.

The archive is written *uncompressed* on purpose -- see the note near the write
at the end of main(): this kernel rejected a gzip stream with "read error",
which made it treat the initrd as an old-style RAM disk and panic.

Only what PID 1 needs to start is included. /proc, /sys, /dev and /tmp are made
as directory entries so they exist before mount(2) runs and so the archive looks
like something a normal ramdisk unpacker will accept; vortex-init mounts over
them at startup.

Usage:
    python tools/mk-init-ramdisk.py --init os/target/.../vortex-init \
                                    --out build/ramdisk-init.cpio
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


def check_static_elf(path, blob):
    """Refuse a binary that cannot be PID 1 or the UI in an empty rootfs."""
    if blob[:4] != b"\x7fELF":
        sys.exit(f"{path} is not an ELF file")
    if blob[4] != 1:
        sys.exit(f"{path} is not a 32-bit ELF (class {blob[4]})")
    if struct.unpack_from("<H", blob, 18)[0] != 40:
        sys.exit(f"{path} is not ARM (e_machine "
                 f"{struct.unpack_from('<H', blob, 18)[0]})")
    phoff, = struct.unpack_from("<I", blob, 0x1C)
    phentsize, phnum = struct.unpack_from("<HH", blob, 0x2A)
    if not phoff or not phnum:
        sys.exit(f"{path} has no program headers; not loadable")
    for i in range(phnum):
        p_type, = struct.unpack_from("<I", blob, phoff + i * phentsize)
        if p_type == 3:
            sys.exit(f"{path} has PT_INTERP: it is dynamically linked and "
                     "would fail to start in an empty rootfs")
        if p_type == 2:
            sys.exit(f"{path} has PT_DYNAMIC: it needs a dynamic loader")


def trailer():
    return entry("TRAILER!!!", 0, b"", ino=0, nlink=1)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--init", required=True, help="static ARM binary for /init")
    ap.add_argument("--out", required=True)
    ap.add_argument("--ramdisk-name", default="init",
                    help="name of the PID 1 binary inside the archive")
    ap.add_argument("--ui", default=None,
                    help="static ARM binary started by init as /vortex")
    ap.add_argument("--chime", default=None,
                    help="directory of flip_open.wav/flip_close.wav for /chime")
    ap.add_argument("--player", default=None,
                    help="static ARM PCM player installed as /chime/vxplay")
    ap.add_argument("--route", default=None,
                    help="static ARM mixer batch writer installed as /chime/vxroute")
    ap.add_argument("--cap", default=None,
                    help="static ARM PCM recorder installed as /chime/vxcap "
                         "(the chime measurement instrument)")
    ap.add_argument("--mix", default=None,
                    help="static ARM mixer dumper installed as /chime/vxmix "
                         "(every control and its live value)")
    ap.add_argument("--vxsuper", default=None,
                    help="static ARM binary installed as /vxsuper (maps the "
                         "logical partitions inside the super partition)")
    ap.add_argument("--gzip", action="store_true",
                    help="compress with gzip (default is a plain, uncompressed cpio)")
    args = ap.parse_args()

    if not os.path.isfile(args.init):
        sys.exit(f"missing init binary: {args.init}")
    blob = open(args.init, "rb").read()
    check_static_elf(args.init, blob)
    ui = None
    if args.ui:
        ui = open(args.ui, "rb").read()
        check_static_elf(args.ui, ui)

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
    if ui is not None:
        out += entry("vortex", 0o100755, data=ui, ino=8)
    if args.chime:
        out += entry("chime", 0o040755, ino=9, nlink=2)
        for i, name in enumerate(("flip_open.wav", "flip_close.wav", "ring.wav",
                                  "click.wav", "sms.wav", "ringback.wav")):
            path = os.path.join(args.chime, name)
            if not os.path.isfile(path):
                sys.exit(f"missing chime asset: {path}")
            out += entry("chime/" + name, 0o100644,
                         data=open(path, "rb").read(), ino=10 + i)
        if args.player:
            player = open(args.player, "rb").read()
            check_static_elf(args.player, player)
            out += entry("chime/vxplay", 0o100755, data=player, ino=20)
        if args.route:
            rt = open(args.route, "rb").read()
            check_static_elf(args.route, rt)
            out += entry("chime/vxroute", 0o100755, data=rt, ino=21)
        if args.cap:
            cap = open(args.cap, "rb").read()
            check_static_elf(args.cap, cap)
            out += entry("chime/vxcap", 0o100755, data=cap, ino=22)
        if args.mix:
            mix = open(args.mix, "rb").read()
            check_static_elf(args.mix, mix)
            out += entry("chime/vxmix", 0o100755, data=mix, ino=23)
        # The ringtone set. The UI lists this directory, so a tone missing from
        # the archive is a tone missing from the menu rather than a broken image
        # -- but it still has to ship, or the picker has exactly one entry.
        rdir = os.path.join(args.chime, "ringtones")
        if os.path.isdir(rdir):
            out += entry("chime/ringtones", 0o040755, ino=40, nlink=2)
            for i, name in enumerate(sorted(os.listdir(rdir))):
                path = os.path.join(rdir, name)
                if not name.endswith(".wav") or not os.path.isfile(path):
                    continue
                out += entry("chime/ringtones/" + name, 0o100644,
                             data=open(path, "rb").read(), ino=41 + i)
    if args.vxsuper:
        blob = open(args.vxsuper, "rb").read()
        check_static_elf(args.vxsuper, blob)
        out += entry("vxsuper", 0o100755, data=blob, ino=24)
    out += trailer()

    # Uncompressed by default, and that is not a style choice. This device's
    # kernel refused a perfectly valid gzip cpio with
    #
    #   rootfs image is not initramfs (read error); looks like an initrd
    #
    # then fell back to mounting the initrd as a RAM disk, found no filesystem in
    # it, and panicked ("VFS: Unable to mount root fs on unknown-block(1,0)").
    # A plain cpio carries its own 070701 magic, so the unpacker never has to
    # decompress anything and that failure mode cannot happen. --gzip exists for
    # comparison only.
    if args.gzip:
        # mtime=0 keeps the archive byte-identical across builds, so a rebuild
        # that changes nothing produces the same sha256 and is detectable.
        with gzip.GzipFile(args.out, "wb", compresslevel=9, mtime=0) as f:
            f.write(out)
        form = "gzip"
    else:
        open(args.out, "wb").write(out)
        form = "raw cpio"

    # Report init's real size. `blob` is reused for vxsuper below, so printing
    # len(blob) here claimed init was 626 KB when it was 292 KB -- a build log
    # that misreports the one file it exists to verify.
    print(f"init      {args.init}  ({os.path.getsize(args.init):,} bytes)")
    print(f"cpio      {len(out):,} bytes ({len(out)//512} x 512)")
    print(f"wrote     {args.out}  ({os.path.getsize(args.out):,} bytes, {form})")


if __name__ == "__main__":
    main()
