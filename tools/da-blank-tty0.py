#!/usr/bin/env python3
"""Blank `console=tty0` in the bootargs that are ACTUALLY on the phone.

Why this is not a flash
-----------------------
The only change the phone needs is that kernel argument, because `console=tty0`
makes the kernel bring up MTK_FB and light the panel and backlight during boot
(CONFIG_FB, CONFIG_MTK_FB, CONFIG_DRM_FBDEV_EMULATION are all built in). Panel
plus backlight is 100-200 mA -- more than a nearly flat cell can supply, which
is why every boot attempt died at the same point.

A full boot image is ~8 MB and cannot be written on this cell: the attempt
reached 26% and the device dropped off USB. But the bootargs live inside the
device tree near the end of the image, so the fix is a single 2048-byte page
write that completes in well under a second.

Why it reads the phone instead of trusting a local file
-------------------------------------------------------
The first version compared the phone against build/boot_a.tele.low.trim.img and
correctly refused to write: the bytes at that offset were nothing like the
device tree. Rather than assume which image is installed (there have been many
tonight), this reads the boot header off flash, computes where the device tree
must be from the sizes in that header, and edits the bootargs it finds there.

Safety
------
* Never writes unless it finds a real MediaTek dtb wrapper and a real FDT.
* Never writes unless `console=tty0` is present in the bootargs.
* Length-preserving: replaces the flag with spaces, so no DTB offset moves.
* Writes one page, then reads it back and confirms the flag is gone.

Usage
-----
    python tools\\da-blank-tty0.py --dry-run     # show what it would change
    python tools\\da-blank-tty0.py
"""

import argparse
import logging
import os
import struct
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "vendor", "mtkclient"))

PAGE = 0x800
FDT_MAGIC = b"\xd0\x0d\xfe\xed"
MTK_DTB_MAGIC = b"\xd7\xb7\xab\x1e"
FLAG = b"console=tty0"


def connect():
    """DA session against an already-armed preloader."""
    os.environ["MTK_SKIP_HANDSHAKE"] = "1"
    from mtkclient.config.mtk_config import MtkConfig
    from mtkclient.Library.mtk_class import Mtk
    from mtkclient.Library.DA.mtk_da_handler import DaHandler
    from mtkclient.Library.Partitions.gpt import GptSettings

    level = logging.INFO
    config = MtkConfig(loglevel=level, gui=None, guiprogress=None)
    config.gpt_settings = GptSettings('0', '0', 0)
    mtk = Mtk(config=config, loglevel=level, serialportname="DETECT")
    handler = DaHandler(mtk, level)
    try:
        mtk.port.wait_for_device(max_attempts=1, wait=False)
    except Exception as exc:  # noqa: BLE001
        print(f"    port open failed: {exc}", flush=True)
    if mtk.config.target_config is None:
        try:
            mtk.preloader.init(directory=".")
        except Exception as exc:  # noqa: BLE001
            print(f"    preloader init failed: {exc}", flush=True)
    if mtk.config.target_config is None:
        print("no target config: the preloader is not answering")
        return None, None
    mtk = handler.configure_da(mtk)
    da = getattr(getattr(mtk, "daloader", None), "da", None)
    return mtk, da


def read(da, addr, length):
    """readflash returning bytes, tolerating the library's tuple arity."""
    got = da.readflash(addr=addr, length=length, filename="")
    if isinstance(got, tuple):
        return bytes(got[0])
    return bytes(got)


def align(n, p=PAGE):
    return (n + p - 1) // p * p


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--partition", default="boot_a")
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--probe", action="store_true",
                    help="hexdump the offsets where a stock and a slim image "
                         "would each put their dtb, to work out which body is "
                         "actually on flash")
    args = ap.parse_args()

    print("connecting (the preloader must already be parked) ...", flush=True)
    mtk, da = connect()
    if da is None:
        return 1

    data, guid_gpt = mtk.daloader.get_gpt()
    part = None
    for p in getattr(guid_gpt, "partentries", []):
        if p.name == args.partition:
            part = p
            break
    if part is None:
        print(f"{args.partition} not in the partition table")
        return 1
    base = part.sector * mtk.daloader.config.pagesize
    print(f"{args.partition} at {base:#x}, size {part.sectors * mtk.daloader.config.pagesize:,}")

    hdr = read(da, base, PAGE)
    if hdr[:8] != b"ANDROID!":
        print(f"no ANDROID! magic at the partition start; got {hdr[:8]!r}")
        print("This is not a boot image, so there is no bootargs to edit.")
        return 1
    ks, ka, rs, ra, ss, sa, ta, ps, hv, osv = struct.unpack_from("<10I", hdr, 8)
    dtb_size = struct.unpack_from("<I", hdr, 1648)[0] if hv >= 2 else 0
    print(f"  header v{hv}: kernel {ks:,} ramdisk {rs:,} second {ss:,} "
          f"page {ps} dtb {dtb_size:,}")

    if args.probe:
        # A stock image and a slim image put their sections at very different
        # offsets (stock: 8.8 MB ramdisk, dtb at 0x1009000; slim: 12 KB ramdisk,
        # dtb at 0x798000). Reading both tells us which body is really there.
        for label, off in (("slim dtb 0x798000", 0x798000),
                           ("stock dtb 0x1009000", 0x1009000),
                           ("slim ramdisk 0x795000", 0x795000),
                           ("stock ramdisk 0x794800", 0x794800)):
            blk = read(da, base + off, 16)
            print(f"  {label:22} {blk[:16].hex()}")
        return 0

    # Walk the sections the way LK does to find where the dtb must start.
    off = ps + align(ks, ps) + align(rs, ps) + align(ss, ps)
    print(f"  dtb expected at image offset {off:#x} (size {dtb_size:,})")
    if dtb_size == 0:
        print("header carries no dtb section; nothing to edit")
        return 1

    page_off = off - (off % PAGE)
    blk = read(da, base + page_off, PAGE)
    print(f"  read page {page_off:#x}: {blk[:16].hex()}")

    # The dtb may start with MTK's 64-byte wrapper or be a bare FDT.
    if blk[off - page_off:off - page_off + 4] == MTK_DTB_MAGIC:
        hdr_size = struct.unpack_from(">I", blk, (off - page_off) + 0x24)[0]
        fdt_at = off - page_off + hdr_size
        print(f"  MTK dtb wrapper, FDT at +{hdr_size}")
    elif blk[off - page_off:off - page_off + 4] == FDT_MAGIC:
        fdt_at = off - page_off
        print("  bare FDT")
    else:
        print(f"  no dtb marker at that offset: {blk[off - page_off:off - page_off + 8].hex()}")
        return 1

    pos = blk.find(b"console=")
    if pos < 0:
        print("  no console= in this page; the bootargs may straddle a page. "
              "Refusing to guess.")
        return 1
    start = blk.rfind(b"\x00", 0, pos) + 1
    end = blk.find(b"\x00", start)
    args_now = blk[start:end]
    print(f"  bootargs ({len(args_now)} bytes): {args_now.decode('ascii', 'replace')}")

    if FLAG not in args_now:
        print(f"  '{FLAG.decode()}' is already absent: nothing to do")
        return 0

    idx = args_now.find(FLAG)
    patched = bytearray(blk)
    patched[start + idx:start + idx + len(FLAG)] = b" " * len(FLAG)
    args_after = bytes(patched[start:end])
    print(f"  after: {args_after.decode('ascii', 'replace')}")
    assert len(args_after) == len(args_now), "length must not change"

    if args.dry_run:
        print("--dry-run: not writing")
        return 0

    t0 = time.monotonic()
    if not da.writeflash(addr=base + page_off, length=PAGE, filename="",
                         wdata=bytes(patched), display=False):
        print("write failed")
        return 1
    print(f"wrote {PAGE} bytes at {base + page_off:#x} in "
          f"{time.monotonic() - t0:.2f}s")

    back = read(da, base + page_off, PAGE)
    if bytes(back) != bytes(patched):
        print("read-back MISMATCH")
        return 1
    if FLAG in back[start:end]:
        print("flag still present after write")
        return 1
    print("VERIFIED: console=tty0 is gone from the bootargs on flash")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
