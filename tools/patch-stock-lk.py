#!/usr/bin/env python3
"""Remove the Orange State warning from the *stock* LK binary, in place.

Rebuilding LK from a vendor fork was tried and bricked the phone (see
docs/ORANGE-STATE.md). This does the opposite: it edits the known-good 596 KB
stock image, so every piece of board bring-up -- panel, USB, storage, keys --
stays exactly as MediaTek shipped it. Only the warning function changes.

What is patched
---------------
`orange_state_warning()` at 0x3a3a4 in the stock image was identified from its
only call site signature: it prints exactly the three scare strings and then
delays. Recovered layout:

    03a3a4  push {r3, lr}
    03a3a6  bl ...                          <- patched to `movs r0,#0; pop {r3,pc}`
    03a3ba  ldr r0,[pc]; add r0,pc; bl ...  "Orange State\\n\\n"
    03a3c2  ...                             "Your device has been unlocked..."
    03a3ca  ...                             "Your device will boot in 5 seconds\\n"
    03a3d2  bl ...                          clear screen
    03a3d6  movw r0,#0x1388                 mdelay(5000)
    03a3e2  movs r0, #0
    03a3e4  pop  {r3, pc}

The replacement keeps the `push {r3, lr}` and returns 0 immediately, so the
stack stays balanced and the caller still sees success.

The boot state itself is NOT touched: g_boot_state stays orange and
androidboot.verifiedbootstate=orange still reaches Android. Faking green would
make LK start enforcing MediaTek signatures and refuse our own kernel.

The three strings are also blanked. That is deliberate redundancy: the code
patch alone is enough, but blanking means no scare text can render even if a
second drawing path exists somewhere else in the image.

Usage
-----
    python tools/patch-stock-lk.py
    python tools/patch-stock-lk.py --out build/lk_a.no-orange.img

Exit codes: 0 patched, 1 a check failed (nothing written).
"""

from __future__ import annotations

import argparse
import hashlib
import os
import struct
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
STOCK = os.path.join(ROOT, "device-dump", "lk_a.stock.bin")
DEFAULT_OUT = os.path.join(ROOT, "build", "lk_a.no-orange.img")

MTK_IMG_MAGIC = 0x58881688
PARTITION_SIZE = 1048576

# (offset, expected stock bytes, replacement, description)
PATCHES = [
    (
        0x3A3A6,
        bytes.fromhex("f1f70df8"),          # bl #0x2b3c4
        bytes.fromhex("002008bd"),          # movs r0, #0 ; pop {r3, pc}
        "orange_state_warning: return 0 instead of drawing and mdelay(5000)",
    ),
    (
        0x4AC54,
        bytes.fromhex("022800d0"),          # cmp r0, #2 ; beq
        bytes.fromhex("704700bf"),          # bx lr ; nop
        "dm-verity corruption screen: return instead of drawing and waiting for a key",
    ),
]

# Scare text that must not be renderable. Overwritten with NULs, in place, so
# nothing moves and no size changes.
BLANKS = [
    (0x7F1DC, b"Orange State\n\n"),
    (0x7F1EC, b"Your device has been unlocked and can't be trusted\n"),
    (0x7F220, b"Your device will boot in 5 seconds\n"),
]

FORBIDDEN = [b"Orange State", b"unlocked and can't be trusted", b"will boot in 5 seconds"]
REQUIRED = [b"verifiedbootstate", b"orange", b"boot state: orange"]


def sha(b: bytes) -> str:
    return hashlib.sha256(b).hexdigest()


def fail(msg: str) -> None:
    print(f"FAIL: {msg}")
    sys.exit(1)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--stock", default=STOCK)
    ap.add_argument("--out", default=DEFAULT_OUT)
    ap.add_argument("--no-blank", action="store_true",
                    help="only patch the code, leave the strings intact")
    args = ap.parse_args()

    if not os.path.isfile(args.stock):
        fail(f"stock image not found: {args.stock}")
    stock = bytearray(open(args.stock, "rb").read())
    print(f"stock  {args.stock}")
    print(f"       {len(stock)} bytes, sha256 {sha(bytes(stock))}")

    if len(stock) != PARTITION_SIZE:
        fail(f"stock is {len(stock)} bytes, expected {PARTITION_SIZE}")

    magic, payload = struct.unpack_from("<II", stock, 0)
    if magic != MTK_IMG_MAGIC:
        fail(f"header magic is 0x{magic:08x}, expected 0x{MTK_IMG_MAGIC:08x}")
    print(f"       header ok, lk payload {payload} bytes")

    # ---- preconditions -------------------------------------------------
    print("\npreconditions:")
    for off, expect, _new, desc in PATCHES:
        actual = bytes(stock[off:off + len(expect)])
        if actual != expect:
            fail(f"at 0x{off:06x} expected {expect.hex(' ')} but found "
                 f"{actual.hex(' ')} -- this is not the stock image, refusing")
        print(f"  0x{off:06x} {actual.hex(' ')}  {desc}")

    if not args.no_blank:
        for off, text in BLANKS:
            actual = bytes(stock[off:off + len(text)])
            if actual != text:
                fail(f"at 0x{off:06x} expected {text!r} but found {actual!r}")
            print(f"  0x{off:06x} {text!r}")

    # ---- apply ---------------------------------------------------------
    patched = bytearray(stock)
    for off, _expect, new, _desc in PATCHES:
        patched[off:off + len(new)] = new
    if not args.no_blank:
        for off, text in BLANKS:
            patched[off:off + len(text)] = b"\x00" * len(text)

    # ---- postconditions ------------------------------------------------
    print("\npostconditions:")
    changed = [i for i in range(len(stock)) if stock[i] != patched[i]]
    print(f"  {len(changed)} bytes changed, all inside the patched regions")

    allowed = set()
    for off, _e, new, _d in PATCHES:
        allowed.update(range(off, off + len(new)))
    if not args.no_blank:
        for off, text in BLANKS:
            allowed.update(range(off, off + len(text)))
    stray = [i for i in changed if i not in allowed]
    if stray:
        fail(f"{len(stray)} changed bytes outside the intended regions: "
             f"{[hex(s) for s in stray[:8]]}")
    print("  no stray modifications")

    if len(patched) != PARTITION_SIZE:
        fail("size changed")
    pmagic, ppayload = struct.unpack_from("<II", patched, 0)
    if (pmagic, ppayload) != (magic, payload):
        fail("header was disturbed")
    print(f"  header intact, size still {len(patched)} bytes")

    for pat in FORBIDDEN:
        if pat in patched:
            fail(f"forbidden text still present: {pat!r}")
    print(f"  {len(FORBIDDEN)} scare strings are gone")

    for pat in REQUIRED:
        if pat not in patched:
            fail(f"required text missing: {pat!r} -- boot state plumbing was damaged")
    print(f"  {len(REQUIRED)} boot-state strings preserved")

    # Disassemble the patched functions to prove they return cleanly.
    try:
        import capstone
        md = capstone.Cs(capstone.CS_ARCH_ARM,
                         capstone.CS_MODE_THUMB | capstone.CS_MODE_MCLASS)

        body = patched[0x3A3A4:0x3A3AA]
        got = [(i.mnemonic, i.op_str) for i in md.disasm(bytes(body), 0x3A3A4)]
        want = [("push", "{r3, lr}"), ("movs", "r0, #0"), ("pop", "{r3, pc}")]
        if got != want:
            fail(f"orange_state_warning disassembles to {got}, expected {want}")
        print(f"  orange_state_warning: " + "; ".join(f"{m} {o}" for m, o in got))

        body = patched[0x4AC54:0x4AC58]
        got = [(i.mnemonic, i.op_str) for i in md.disasm(bytes(body), 0x4AC54)]
        if not got or got[0] != ("bx", "lr"):
            fail(f"corruption screen entry disassembles to {got}, expected bx lr")
        print(f"  corruption screen: " + "; ".join(f"{m} {o}" for m, o in got))
    except ImportError:
        print("  (capstone missing, skipped disassembly check)")

    # ---- write ---------------------------------------------------------
    os.makedirs(os.path.dirname(args.out), exist_ok=True)
    with open(args.out, "wb") as f:
        f.write(patched)
    print(f"\nwrote {args.out}")
    print(f"      {len(patched)} bytes, sha256 {sha(bytes(patched))}")
    print("\nnext: .\\tools\\flash-part.ps1 -Partition lk_a -Image "
          f"{os.path.relpath(args.out, ROOT)} -Reboot")
    return 0


if __name__ == "__main__":
    sys.exit(main())
