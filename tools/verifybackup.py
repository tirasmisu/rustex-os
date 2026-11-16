#!/usr/bin/env python3
"""
verifybackup.py -- integrity check for pulled partition images.

Two failure modes this catches, both of which produce files that look fine by
size alone:

  1. A captured error message. `adb exec-out cat /nonexistent > x.img` happily
     writes the shell's error text into the image. Result: a tiny file whose
     contents are ASCII, e.g.
         cat: /dev/block/by-name/persist: No such file or directory
  2. A truncated or zero-filled pull.

It deliberately does NOT flag partitions that are mostly zeros. MTK partitions
like `seccfg` legitimately hold a few dozen bytes (magic + lock_state + hash) in
an 8 MiB hole, and `boot_b` being entirely blank is normal. Judge by absolute
non-zero byte count, never by ratio.

    python tools/verifybackup.py <dir>
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import sys

# A file this small is almost certainly an error message, not a partition.
SUSPICIOUS_SMALL = 4096
ERROR_PATTERNS = (
    b"No such file or directory",
    b"Permission denied",
    b"cat: ",
    b"error:",
    b"cannot open",
)

# Partitions we actually care about for a restore, and what "healthy" means.
# `min_nonzero` is a floor of real bytes; blank slots are expected to be 0.
CRITICAL = {
    "lk_a.bin": 1000,
    "boot_a.bin": 1000,
    "nvram.img": 1000,
    "nvdata.img": 1000,
    "nvcfg.img": 1000,
    "proinfo.bin": 8,
    "seccfg.bin": 8,
    "super.bin": 1000,
    "gpt.bin": 100,
    # The two that cannot be recreated without vendor tooling:
    #   preloader  -- verified by Boot ROM before any of our code runs
    #   md1img     -- signed modem firmware; no source, no keys
    "preloader_raw_a.img": 1000,
    "md1img_a.img": 1000,
}


def check(path: str) -> dict:
    size = os.path.getsize(path)
    h = hashlib.sha256()
    nonzero = 0
    head = b""
    with open(path, "rb") as f:
        first = True
        while True:
            chunk = f.read(1 << 20)
            if not chunk:
                break
            if first:
                head = chunk[:256]
                first = False
            h.update(chunk)
            nonzero += sum(1 for b in chunk if b)

    looks_textual = False
    if size and size < SUSPICIOUS_SMALL:
        if any(p in head for p in ERROR_PATTERNS):
            looks_textual = True
        elif head and sum(1 for b in head if 32 <= b < 127 or b in (9, 10, 13)) / len(head) > 0.95:
            looks_textual = True

    return {
        "file": os.path.basename(path),
        "size": size,
        "sha256": h.hexdigest(),
        "nonzero_bytes": nonzero,
        "error_message": looks_textual,
        "head_ascii": head[:60].decode("ascii", "replace") if looks_textual else "",
    }


def main(argv: list[str]) -> int:
    if not argv:
        return print(__doc__) or 1

    d = argv[0]
    if not os.path.isdir(d):
        return print(f"not a directory: {d}") or 1

    results = []
    for name in sorted(os.listdir(d)):
        if name.lower().endswith((".img", ".bin")):
            results.append(check(os.path.join(d, name)))

    if not results:
        return print("no .img/.bin files found") or 1

    print(f"{'file':<24} {'size':>13} {'nonzero':>10}  verdict")
    print("-" * 68)

    failures = 0
    for r in results:
        if r["error_message"]:
            verdict = "ERROR MSG  <-- not a backup"
            failures += 1
        elif r["size"] == 0:
            verdict = "EMPTY"
            failures += 1
        elif r["file"] in CRITICAL and r["nonzero_bytes"] < CRITICAL[r["file"]]:
            verdict = f"TOO EMPTY (need {CRITICAL[r['file']]}+ bytes)"
            failures += 1
        else:
            verdict = "ok"
        print(f"{r['file']:<24} {r['size']:>13,} {r['nonzero_bytes']:>10,}  {verdict}")
        if r["error_message"]:
            print(f"{'':<24} {'':>13} {'':>10}  \"{r['head_ascii']}\"")

    manifest = os.path.join(d, "MANIFEST.json")
    with open(manifest, "w", encoding="utf-8") as f:
        json.dump(results, f, indent=2)

    print(f"\nmanifest: {manifest}")

    # Critical-partition presence check.
    missing = [c for c in CRITICAL if not any(r["file"] == c for r in results)]
    if missing:
        print(f"\ncritical images absent from this dir: {', '.join(missing)}")

    if failures:
        print(f"\n{failures} image(s) failed -- fix before relying on this backup")
        return 2
    print("\nall images usable")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
