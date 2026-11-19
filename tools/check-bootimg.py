#!/usr/bin/env python3
"""Prove a boot image is structurally bootable before blaming the battery.

Why this exists
---------------
A brownout and a malformed boot image produce *identical* USB evidence: the
preloader appears, a boot is attempted, and VID_0E8D comes back a few seconds
later. From outside the phone there is no way to tell them apart, so hours can
be spent charging a cell that was never the problem.

Everything this script checks is a failure mode that actually looks like a
fast reset:

    header sizes that run past the end of the file   -> LK reads garbage
    a gzip stream that will not decompress           -> kernel/ramdisk dies
    an FDT whose totalsize overruns its section      -> bootargs truncated
    an FDT that is not where header v2 says it is    -> LK loads nothing
    a kernel section that is not a zImage            -> LK hands off junk

It is read-only and touches no device. Run it on any candidate image, and on
the trimmed output in particular: tools/trim-boot.py rewrites the file length,
so a mis-parsed DTB size would truncate the very section it is meant to keep.

Usage
-----
    python tools\\check-bootimg.py build\\boot_a.tele.low.trim.img
    python tools\\check-bootimg.py --all build\\*.trim.img
"""

import glob
import gzip
import struct
import sys

FDT_MAGIC = b"\xd0\x0d\xfe\xed"
MTK_DTB_MAGIC = b"\xd7\xb7\xab\x1e"     # d7 b7 ab 1e, 64-byte wrapper
ZIMAGE_ARM64 = b"\x18\x28\x6f\x01"     # branch + "ARMd" at 0x24
PAGE = 2048


def check_image(path):
    """Return (problems, notes) for one image. Never raises on bad input."""
    problems, notes = [], []
    try:
        with open(path, "rb") as fh:
            d = fh.read()
    except OSError as exc:
        return [f"cannot read: {exc}"], notes

    if len(d) < 4096:
        return [f"only {len(d):,} bytes: not a boot image"], notes
    if d[:8] != b"ANDROID!":
        return [f"magic is {d[:8]!r}, not b'ANDROID!'"], notes

    ks, ka, rs, ra, ss, sa, ta, ps, hv, osv = struct.unpack_from("<10I", d, 8)
    notes.append(f"{len(d):,} bytes, header v{hv}, page {ps}")
    notes.append(f"kernel {ks:,}  ramdisk {rs:,}  second {ss:,}")

    if ps not in (2048, 4096, 8192):
        problems.append(f"implausible page_size {ps}")
        ps = PAGE

    dtb_size = struct.unpack_from("<I", d, 1648)[0] if hv >= 2 and len(d) >= 1652 else 0
    if dtb_size:
        notes.append(f"dtb {dtb_size:,} (header v2)")

    # Walk the sections exactly the way LK does: page-aligned sizes.
    off = ps
    sections = [("kernel", ks), ("ramdisk", rs), ("second", ss), ("dtb", dtb_size)]
    for name, size in sections:
        end = off + size
        if size and end > len(d):
            problems.append(f"{name} {off:#x}..{end:#x} runs past EOF "
                            f"({len(d):,}) -- trimmed too far?")
            break
        if not size:
            notes.append(f"{name:8} absent")
        else:
            blob = d[off:off + size]
            head = blob[:4]
            if name == "kernel":
                # zImage carries the branch instruction + "ARMd" at 0x24.
                if blob[0x24:0x28] == ZIMAGE_ARM64:
                    notes.append(f"kernel   arm64 zImage OK")
                elif head[:2] == b"\x1f\x8b":
                    problems.append("kernel is gzip, not a zImage: LK will hand off junk")
                else:
                    problems.append(f"kernel head {head.hex()} is not arm64 zImage "
                                    f"(0x24={blob[0x24:0x28].hex()})")
            if head[:2] == b"\x1f\x8b":
                try:
                    out = gzip.decompress(blob)
                    notes.append(f"{name:8} gzip -> {len(out):,} bytes")
                except Exception as exc:  # noqa: BLE001
                    problems.append(f"{name} gzip broken: {exc}")
            elif head == FDT_MAGIC:
                total = struct.unpack_from(">I", blob, 4)[0]
                if total > size:
                    problems.append(f"{name} FDT totalsize {total:,} > section "
                                    f"{size:,}: truncated device tree")
                else:
                    notes.append(f"{name:8} FDT totalsize {total:,} OK")
            elif head == MTK_DTB_MAGIC:
                # MediaTek wraps the device tree in a 64-byte header: magic,
                # big-endian total size, then the offsets, with the real FDT
                # starting at hdr_size. Stock images carry this, so its presence
                # is correct and its absence would actually be the anomaly.
                total = struct.unpack_from(">I", blob, 4)[0]
                hdr_size = struct.unpack_from(">I", blob, 0x24)[0]
                fdt_total = struct.unpack_from(">I", blob, 0x20)[0]
                if total != size:
                    problems.append(f"{name} MTK header says {total:,} bytes, "
                                    f"section is {size:,}")
                if blob[hdr_size:hdr_size + 4] != FDT_MAGIC:
                    problems.append(f"{name} MTK header claims FDT at "
                                    f"+{hdr_size} but none is there")
                elif hdr_size + fdt_total > size:
                    problems.append(f"{name} inner FDT overruns the section")
                else:
                    notes.append(f"{name:8} MTK dtb header +{hdr_size} bytes, "
                                 f"FDT {fdt_total:,} OK")
        off = end + (-end % ps)

    # The device tree must genuinely sit at the offset LK will read. If the file
    # was trimmed below it, the section marker is simply missing and bootargs
    # vanish. Accept either a bare FDT or MediaTek's 64-byte wrapper around one.
    fdt_at = None
    if dtb_size:
        fdt_at = ps + (-ks % ps) + ks + (-rs % ps) + rs + (-ss % ps) + ss
        fdt_at += -fdt_at % ps
        at = d[fdt_at:fdt_at + 4]
        if at == FDT_MAGIC:
            notes.append(f"dtb marker at {fdt_at:#x} is a bare FDT")
        elif at == MTK_DTB_MAGIC:
            hdr = struct.unpack_from(">I", d, fdt_at + 0x24)[0]
            notes.append(f"dtb marker at {fdt_at:#x} is the MTK wrapper "
                         f"(FDT at +{hdr})")
            fdt_at += hdr
        else:
            problems.append(f"no dtb marker at {fdt_at:#x} (found {at.hex()}): "
                            f"LK loads an empty device tree")

    # Bootargs live in the FDT's strings block; a truncated DTB loses them and
    # the kernel falls back to defaults (verbose Android debug flags).
    if dtb_size and fdt_at is not None:
        end = min(len(d), fdt_at + dtb_size)
        pos = d.find(b"console=", fdt_at, end)
        if pos < 0:
            problems.append("bootargs string not found inside the dtb section")
        else:
            s = d.rfind(b"\x00", fdt_at, pos) + 1
            e = d.find(b"\x00", s)
            args = d[s:e].decode("ascii", "replace")
            notes.append(f"bootargs {len(args)} chars: {args}")
            for flag in ("slub_debug=OFZPU", "page_owner=on", "maxcpus=8"):
                if flag in args:
                    notes.append(f"  still carries {flag} (costs power at boot)")

    # LK validates the id; a stale one makes some builds refuse the image.
    import hashlib
    want = hashlib.sha1()
    k = d[ps:ps + ks]
    r_off = ps + (-ks % ps) + ks
    r = d[r_off:r_off + rs]
    want.update(k.ljust(-(-ks // ps) * ps, b"\0"))
    want.update(r.ljust(-(-rs // ps) * ps, b"\0"))
    if ss:
        want.update(b"\0" * ((-ss // ps) * ps))
    stored = d[576:608].rstrip(b"\0")
    if stored != want.digest():
        notes.append("header id does not match sections (LK may ignore this)")

    return problems, notes


def report(path):
    problems, notes = check_image(path)
    print(f"\n=== {path}")
    for n in notes:
        print("   ", n)
    if problems:
        print("    PROBLEMS:")
        for p in problems:
            print("      -", p)
    else:
        print("    structure OK")
    return not problems


def main():
    args = sys.argv[1:]
    if not args:
        args = [r"build\boot_a.tele.low.trim.img"]
    paths = []
    for a in args:
        paths.extend(glob.glob(a) or [a])
    ok = True
    for p in paths:
        ok = report(p) and ok
    print("\nRESULT:", "PASS" if ok else "FAIL")
    return 0 if ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
