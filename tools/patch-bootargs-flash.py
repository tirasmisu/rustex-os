#!/usr/bin/env python3
"""Change kernel bootargs on a live phone with a single 2 KB write.

Why not just flash the image
----------------------------
A full boot_a write is ~8 MB and takes minutes. This phone's cell cannot
sustain three minutes of DA activity: a full-image flash reached 26% and then
the device vanished, twice. But the *only* difference between the old image and
the fixed one is twelve bytes of bootargs, at a known offset.

So write the one 2048-byte page that contains them. The DA upload is the
expensive part and it succeeds; the write itself is a fraction of a second, and
it commits before the rail can sag.

Safety
------
* Reads the page first and refuses to write unless it matches the expected
  "before" bytes, so a wrong offset or a stale partition map cannot scribble on
  something else.
* Writes one page, then reads it back and compares.
* Nothing else on flash is touched.
* The bootargs edit itself is length-preserving, so no DTB offset shifts.

Usage
-----
    python tools\\patch-bootargs-flash.py --image build\\boot_a.nofb.img
    python tools\\patch-bootargs-flash.py --image build\\boot_a.nofb.img --dry-run

The phone must be in preloader/download mode. Run tools\\hold-preloader.py
first to catch it, then stop the holder and run this immediately.
"""

import argparse
import os
import struct
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "vendor", "mtkclient"))
sys.path.insert(0, os.path.join(ROOT, "tools"))

PAGE = 0x800
FDT_MAGIC = b"\xd0\x0d\xfe\xed"
MTK_DTB_MAGIC = b"\xd7\xb7\xab\x1e"


def bootargs_span(data):
    """(start, end) of the bootargs string inside a boot image."""
    dtb = data.find(FDT_MAGIC)
    if dtb < 0:
        raise SystemExit("no FDT magic in the image")
    pos = data.find(b"console=", dtb)
    if pos < 0:
        raise SystemExit("no console= in the image's bootargs")
    start = data.rfind(b"\x00", 0, pos) + 1
    end = data.find(b"\x00", start)
    return start, end


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--image", default=os.path.join("build", "boot_a.nofb.img"),
                    help="the image whose bootargs should be installed")
    ap.add_argument("--source", default=os.path.join("build",
                                                     "boot_a.tele.low.trim.img"),
                    help="the image currently on the phone, for the pre-check")
    ap.add_argument("--partition", default="boot_a")
    ap.add_argument("--dry-run", action="store_true")
    args = ap.parse_args()

    new = open(args.image, "rb").read()
    old = open(args.source, "rb").read()

    s_new, e_new = bootargs_span(new)
    s_old, e_old = bootargs_span(old)
    if (s_new, e_new) != (s_old, e_old):
        raise SystemExit(f"bootargs moved ({s_old:#x} vs {s_new:#x}): refusing")

    page_off = s_new - (s_new % PAGE)
    want_before = old[page_off:page_off + PAGE]
    want_after = new[page_off:page_off + PAGE]
    if want_before == want_after:
        print("the two images are identical in that page; nothing to do")
        return 0

    print(f"bootargs at {s_new:#x}..{e_new:#x}")
    print(f"writing page {page_off:#x} ({PAGE} bytes) of {args.partition}")
    print(f"  before: {old[s_new:e_new].decode('ascii', 'replace')[:80]!r}")
    print(f"  after : {new[s_new:e_new].decode('ascii', 'replace')[:80]!r}")
    if args.dry_run:
        print("--dry-run: not connecting")
        return 0

    # The holder already completed the magic exchange, so the preloader is past
    # it and will only echo. mtk_battery's make_session deliberately clears
    # MTK_SKIP_HANDSHAKE (it is designed for a cold phone), which is exactly
    # wrong here -- so drive the session here and keep the flag set.
    os.environ["MTK_SKIP_HANDSHAKE"] = "1"

    import logging
    from mtkclient.config.mtk_config import MtkConfig
    from mtkclient.Library.mtk_class import Mtk
    from mtkclient.Library.DA.mtk_da_handler import DaHandler

    print("connecting and uploading the DA (skip-handshake: already armed) ...",
          flush=True)
    level = logging.INFO
    config = MtkConfig(loglevel=level, gui=None, guiprogress=None)
    # The CLI builds this from --gpt* arguments; without it get_gpt() dies on a
    # None attribute. The zeros are the "work it out from the table itself"
    # values, which is what we want.
    from mtkclient.Library.Partitions.gpt import GptSettings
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
        print("could not establish a DA session (no target config)")
        return 1
    mtk = handler.configure_da(mtk)
    da = getattr(getattr(mtk, "daloader", None), "da", None)
    if da is None:
        print("DA uploaded but no xflash object available")
        return 1

    mtk = da.mtk
    data, guid_gpt = mtk.daloader.get_gpt()
    if not guid_gpt:
        print("no GPT; cannot resolve the partition")
        return 1
    part = None
    for p in getattr(guid_gpt, "partentries", []):
        if p.name == args.partition:
            part = p
            break
    if part is None:
        print(f"{args.partition} not in the partition table")
        return 1
    base = part.sector * mtk.daloader.config.pagesize
    addr = base + page_off
    print(f"{args.partition} at {base:#x} -> target {addr:#x}")

    have = da.readflash(addr=addr, length=PAGE, filename="")
    have, ok = (have[0], have[-1]) if isinstance(have, tuple) else (have, True)
    if not ok or not have:
        print("could not read the page back for the pre-check")
        return 1
    if bytes(have) != want_before:
        print("the page on the phone does not match the expected 'before' bytes.")
        print(f"  on phone: {bytes(have)[:32].hex()}")
        print(f"  expected: {want_before[:32].hex()}")
        print("Refusing to write: the offset or the partition map is not what "
              "this tool thinks it is.")
        return 1
    print("pre-check OK: the page on the phone matches the source image")

    t0 = time.monotonic()
    if not da.writeflash(addr=addr, length=PAGE, filename="",
                         wdata=want_after, display=False):
        print("write failed")
        return 1
    print(f"wrote {PAGE} bytes in {time.monotonic() - t0:.2f}s")

    back = da.readflash(addr=addr, length=PAGE, filename="")
    back, ok = (back[0], back[-1]) if isinstance(back, tuple) else (back, True)
    if not ok or bytes(back) != want_after:
        print("read-back MISMATCH")
        return 1
    print("read-back matches: new bootargs are on the phone")

    # The write already landed and was verified above; this is only a display
    # nicety, so never let it turn success into a failure.
    try:
        s2, e2 = bootargs_span(bytes(back))
        print(f"now: {bytes(back)[s2:e2].decode('ascii', 'replace')}")
    except SystemExit:
        pass
    return 0

if __name__ == "__main__":
    raise SystemExit(main())
