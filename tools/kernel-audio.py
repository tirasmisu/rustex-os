"""Does the running kernel expose an audio card at all?

The chime delegation in `os/src/chime.rs` only works if the kernel built an
MTK ASoC card, which needs the *platform* driver (mt6739/) and the codec
(mt6357/) to be compiled in. Both sources are in the tree and
CONFIG_MTK_PLATFORM / CONFIG_MTK_SND_SOC_CODEC already name them, so the
question is whether they actually landed in the image.

If these strings are absent, there is no /dev/snd/pcmC*D*p for the speaker and
no userspace player can ever make a sound; the fix would be a kernel rebuild,
not a better player.
"""

import glob
import lzma
import os
import zlib

os.chdir(os.path.dirname(os.path.abspath(__file__)) + os.sep + "..")

NEEDLES = ["mt6357", "mt6739-sound", "mt_soc", "AFE", "snd_soc_register_card",
           "pcmC%uD%u%c"]
OPTIONALS = ["MTK_SND_SOC", "mediatek,mt6739"]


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


def main():
    for p in ("build/zImage", "build/zImage.k14"):
        if not os.path.exists(p):
            continue
        blob = open(p, "rb").read()
        body = decompress_any(blob)
        if not body:
            print(f"{p}: could not decompress")
            continue
        marks = " ".join(f"{n}={body.count(n.encode())}" for n in NEEDLES)
        print(f"{os.path.basename(p):16s} {marks}")


if __name__ == "__main__":
    main()
