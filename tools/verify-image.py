"""Verify a packed boot image before it gets flashed.

Written after discovering that `zImage.k14` -- the kernel we had been flashing --
carried the DBI display engine but *neither* the outer-panel driver nor the
hinge driver, while an older `build/zImage` from the same dirty tree carried all
three. Same `Linux version` string, completely different capabilities. Flashing
the wrong one presents as "the lid does nothing and the outer screen is dead",
which reads like two UI bugs and is actually one incorrect file.

Checks, in the order they matter:

  1. kernel: DBI engine, outer panel driver (sub_lcm), hinge driver (lid)
  2. ramdisk: /init, /vortex, /chime/*.wav, /chime/vxplay
  3. dtb: the charger limits are the high-current ones, not 70 mA

Usage:
    python tools/verify-image.py build/boot_A.v6.img
"""

import importlib.util
import lzma
import os
import struct
import sys
import zlib

PAGE = 2048

KERNEL_GROUPS = {
    "DBI display": [b"mtkfb_dbi", b"dbi_engine", b"st7789p3"],
    "outer panel": [b"vortex_sub_lcm", b"vortex_subfb", b"sub_lcm"],
    "hinge (lid)": [b"vortex_lid", b"hall_switch_probe"],
    "audio card": [b"mt6739-sound", b"snd_soc_register_card"],
}

CHARGER_WANT = {
    "usb_charger_current_unconfigured": 500_000,
    "ac_charger_current": 1_500_000,
    "ac_charger_input_current": 2_000_000,
}


def decompress_any(blob):
    off = blob.find(b"\x1f\x8b")
    if off >= 0:
        try:
            return zlib.decompress(blob[off:], 16 + zlib.MAX_WBITS)
        except Exception:
            pass
    off = blob.find(b"\xfd7zXZ\x00")
    if off >= 0:
        try:
            return lzma.decompress(blob[off:])
        except Exception:
            pass
    return None


def parse_boot(img):
    magic = img[:8]
    if magic != b"ANDROID!":
        raise SystemExit(f"not an Android boot image: magic {magic!r}")
    # AOSP/MTK boot header, not a bare list of four sizes: each size is followed
    # by the address it loads to, so kernel_size is at 8, ramdisk_size at 16 and
    # page_size at 36. Reading them consecutively yields ksize = the whole image
    # and rsize = 0, i.e. "the ramdisk is missing" for a perfectly good image.
    ksize = struct.unpack_from("<I", img, 8)[0]
    rsize = struct.unpack_from("<I", img, 16)[0]
    page = struct.unpack_from("<I", img, 36)[0] or PAGE
    off = page
    kernel = img[off:off + ksize]
    off += (ksize + page - 1) // page * page
    ramdisk = img[off:off + rsize]
    return kernel, ramdisk


def cpio_names(archive):
    """Names in a newc cpio, enough to confirm what will exist at boot."""
    names = []
    i = 0
    while i + 110 <= len(archive):
        if archive[i:i + 6] != b"070701":
            break
        fields = [int(archive[i + 6 + 8 * n:i + 14 + 8 * n], 16) for n in range(13)]
        filesize = fields[6]
        namesize = fields[11]
        name = archive[i + 110:i + 110 + namesize - 1].decode("latin1")
        if name == "TRAILER!!!":
            break
        names.append(name)
        hdr_end = i + 110 + namesize
        hdr_end += (-hdr_end) % 4
        i = hdr_end + filesize
        i += (-i) % 4
    return names


def charger_limits(img):
    """Read the /charger integers out of the embedded FDT.

    Reuses the struct-block walker from `charger-dtb.py` rather than doing
    offset arithmetic on the property name: in a flattened DT the name lives in
    a separate strings block and the struct block refers to it by offset, so the
    bytes after the name are not the value. Guessing there yields plausible-sized
    nonsense, which is the worst kind of wrong for a current limit.
    """
    spec = importlib.util.spec_from_file_location(
        "charger_dtb",
        os.path.join(os.path.dirname(os.path.abspath(__file__)), "charger-dtb.py"),
    )
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)

    at = mod.find_fdt(img)
    if at < 0:
        return {k: None for k in CHARGER_WANT}

    found = {k: None for k in CHARGER_WANT}
    for node, name, data in mod.scan(img[at:]):
        if node.endswith("charger") and name in found and len(data) == 4:
            found[name] = struct.unpack(">I", data)[0]
    return found


def main():
    if len(sys.argv) < 2:
        raise SystemExit("usage: verify-image.py <boot.img>")
    path = sys.argv[1]
    img = open(path, "rb").read()
    kernel, ramdisk = parse_boot(img)
    body = decompress_any(kernel)

    ok = True
    print(f"{path}  ({len(img):,} bytes)")
    print(f"  kernel {len(kernel):,}  ramdisk {len(ramdisk):,}")

    print("  drivers:")
    if not body:
        print("    could not decompress kernel")
        ok = False
    else:
        for label, needles in KERNEL_GROUPS.items():
            hits = sum(body.count(n) for n in needles)
            print(f"    {label:12s} {'yes' if hits else 'MISSING'}")
            if not hits:
                ok = False

    print("  ramdisk:")
    names = cpio_names(ramdisk)
    for want in ("init", "vortex", "vxsuper", "chime/vxplay", "chime/flip_open.wav",
                 "chime/flip_close.wav"):
        present = want in names
        print(f"    {want:22s} {'yes' if present else 'MISSING'}")
        if not present:
            ok = False

    print("  charger:")
    lim = charger_limits(img)
    for prop, want in CHARGER_WANT.items():
        got = lim.get(prop)
        good = got == want
        print(f"    {prop:36s} {got if got is not None else 'absent'}"
              f"  {'ok' if good else 'CHECK'}")
        if not good:
            ok = False

    print("RESULT:", "ready" if ok else "NOT ready")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
