#!/usr/bin/env python3
"""
fdt.py -- find, extract, decompile and summarise device trees inside raw images.

    python tools/fdt.py scan boot_a.bin
    python tools/fdt.py extract boot_a.bin --out firmware/base.dtb --dts firmware/base.dts
    python tools/fdt.py summary boot_a.bin
    python tools/fdt.py nodes firmware/base.dtb --grep panel

No dtc needed: the FDT reader and the DTS writer are both here.
"""

from __future__ import annotations

import argparse
import struct
import sys

from dumpinfo import (
    FDT_MAGIC,
    FdtNode,
    fdt_parse,
    prop_cells,
    prop_str,
    prop_strlist,
)

PRINTABLE = set(range(0x20, 0x7F)) | {0x09, 0x0A}


def scan_file(path: str, limit: int = 16) -> list[tuple[int, int]]:
    """Return (offset, size) for every plausible FDT blob in the file."""
    with open(path, "rb") as f:
        data = f.read()
    hits: list[tuple[int, int]] = []
    pos = data.find(struct.pack(">I", FDT_MAGIC))
    while pos >= 0 and len(hits) < limit:
        if pos + 40 <= len(data):
            size = struct.unpack_from(">I", data, pos + 4)[0]
            if 40 <= size and pos + size <= len(data):
                hits.append((pos, size))
        pos = data.find(struct.pack(">I", FDT_MAGIC), pos + 4)
    return hits


# ------------------------------------------------------------------ dts writer


def fmt_prop(name: str, data: bytes) -> str:
    # pure string or string list
    if data and all(b in PRINTABLE or b == 0 for b in data) and data.endswith(b"\x00"):
        parts = [p.decode("utf-8", "replace") for p in data.split(b"\x00") if p]
        if parts:
            return '"' + '", "'.join(parts) + '"'
    # cells
    if data and len(data) % 4 == 0 and len(data) <= 64:
        cells = [struct.unpack_from(">I", data, i)[0] for i in range(0, len(data), 4)]
        if all(c < 0x10000 or c >= 0x80000000 for c in cells):
            return "<" + " ".join(f"0x{c:x}" for c in cells) + ">"
    return "[" + " ".join(f"{b:02x}" for b in data) + "]"


def to_dts(root: FdtNode, memreserve: int = 0) -> str:
    lines = ["/dts-v1/;", ""]
    if memreserve:
        lines.append(f"/memreserve/ 0x{memreserve:x} 0x0;")
        lines.append("")

    def emit(node: FdtNode, depth: int) -> None:
        pad = "\t" * depth
        label = node.name.replace("@", "@") or "/"
        if depth == 0:
            lines.append(f"/ {{")
        else:
            lines.append(f"{pad}{label} {{")
        for key, val in node.props.items():
            lines.append(f"{pad}\t{key} = {fmt_prop(key, val)};")
        for child in node.children:
            emit(child, depth + 1)
        lines.append(f"{pad}}};")

    emit(root, 0)
    return "\n".join(lines) + "\n"


# ------------------------------------------------------------------ summary

INTEREST = (
    "model", "compatible", "chosen", "memory", "panel", "lcd", "dsi", "touch",
    "ts@", "pmic", "mt6357", "charger", "battery", "gsensor", "accel", "magnet",
    "alsps", "proximity", "gyro", "keypad", "keys", "gpio-keys", "camera", "flash",
    "wifi", "bt", "bluetooth", "nfc", "sim", "sdcard", "mmc", "usb", "vibrator",
    "led", "audio", "sound", "modem", "md@", "charger",
)


def summarise(root: FdtNode) -> list[str]:
    out: list[str] = []
    model = prop_str(root, "model")
    compat = prop_strlist(root, "compatible")
    for line in (f"model:      {model}", f"compatible: {', '.join(compat)}"):
        if line.split(":")[1].strip():
            out.append(line)

    for path, node in root.walk():
        low = path.lower()
        if not any(k in low for k in INTEREST):
            continue
        if "fragment@" in low or "__overlay__" in low:
            continue
        bits = []
        for key in ("compatible", "reg", "status"):
            v = prop_str(node, key)
            if v:
                bits.append(f"{key}={v}")
            elif key == "reg":
                c = prop_cells(node, key)
                if c:
                    bits.append("reg=" + ",".join(f"{x:#x}" for x in c[:4]))
        if bits:
            out.append(f"{path}\n    {'  '.join(bits)}")
    return out


# ------------------------------------------------------------------ cli


def load_blob(path: str, index: int = 0) -> tuple[FdtNode, int]:
    hits = scan_file(path)
    if not hits:
        raise SystemExit(f"no FDT blob found in {path}")
    off, size = hits[index]
    with open(path, "rb") as f:
        f.seek(off)
        blob = f.read(size)
    root, _ = fdt_parse(blob)
    return root, off


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)

    s = sub.add_parser("scan")
    s.add_argument("file")

    e = sub.add_parser("extract")
    e.add_argument("file")
    e.add_argument("--index", type=int, default=0)
    e.add_argument("--out", required=True)
    e.add_argument("--dts")

    m = sub.add_parser("summary")
    m.add_argument("file")
    m.add_argument("--index", type=int, default=0)

    n = sub.add_parser("nodes")
    n.add_argument("file", help="a .dtb or any image containing one")
    n.add_argument("--grep", default="")
    n.add_argument("--index", type=int, default=0)

    args = ap.parse_args(argv)

    if args.cmd == "scan":
        hits = scan_file(args.file)
        if not hits:
            print("no FDT blobs")
            return 1
        for off, size in hits:
            print(f"fdt @ {off:#x}  size {size} ({size / 1024:.1f} KiB)")
        return 0

    if args.cmd == "extract":
        root, _ = load_blob(args.file, args.index)
        hits = scan_file(args.file)
        src_off, size = hits[args.index]
        with open(args.file, "rb") as f:
            f.seek(src_off)
            blob = f.read(size)
        with open(args.out, "wb") as f:
            f.write(blob)
        print(f"wrote {args.out} ({size} bytes)")
        if args.dts:
            with open(args.dts, "w", encoding="utf-8") as f:
                f.write(to_dts(root))
            print(f"wrote {args.dts}")
        return 0

    if args.cmd == "summary":
        root, _ = load_blob(args.file, args.index)
        for line in summarise(root):
            print(line)
        return 0

    if args.cmd == "nodes":
        root, _ = load_blob(args.file, args.index)
        needle = args.grep.lower()
        for path, node in root.walk():
            if needle and needle not in path.lower():
                continue
            props = " ".join(f"{k}={fmt_prop(k, v)}" for k, v in node.props.items())
            print(f"{path}  {props}")
        return 0

    return 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
