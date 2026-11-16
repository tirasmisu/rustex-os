#!/usr/bin/env python3
"""
dumpinfo.py -- read a MediaTek partition dump without any vendor tooling.

Parses, in pure Python (no protobuf, no liblp, no gadget binaries):

  * a raw GPT image            (gpt.bin)
  * Android dynamic partitions (super.bin, LP metadata at 4096)
  * MTK/Android DTBO images    (dtbo_a.bin) and the FDT blobs inside them

Usage:
  python tools/dumpinfo.py --dump DIR [gpt] [dtbo] [super] [--json OUT] [--zombies]

Everything is read with seeks, so a 2.5 GB super.bin costs no RAM.
"""

from __future__ import annotations

import argparse
import json
import os
import struct
import sys
from dataclasses import dataclass, field, asdict

SECTOR = 512

# ---------------------------------------------------------------- helpers


def be32(b: bytes, off: int) -> int:
    return struct.unpack_from(">I", b, off)[0]


def le32(b: bytes, off: int) -> int:
    return struct.unpack_from("<I", b, off)[0]


def le64(b: bytes, off: int) -> int:
    return struct.unpack_from("<Q", b, off)[0]


def cstr(raw: bytes) -> str:
    return raw.split(b"\x00", 1)[0].decode("utf-8", "replace")


def cstr16(raw: bytes) -> str:
    """GPT names are UTF-16LE."""
    text = raw.decode("utf-16-le", "replace")
    return text.split("\x00", 1)[0].strip("\x00")


def human(n: int) -> str:
    for unit in ("B", "KiB", "MiB", "GiB"):
        if abs(n) < 1024 or unit == "GiB":
            return f"{n:.0f}{unit}" if unit == "B" else f"{n:.1f}{unit}"
        n /= 1024.0
    return str(n)


# ---------------------------------------------------------------- GPT

GPT_HEADER = struct.Struct("<8sIIIIQQQQ16sQIII")


@dataclass
class GptPartition:
    index: int
    name: str
    type_guid: str
    unique_guid: str
    first_lba: int
    last_lba: int
    attributes: int
    offset: int
    size: int


def guid(raw: bytes) -> str:
    """EFI mixed-endian GUID -> canonical string."""
    return (
        f"{int.from_bytes(raw[0:4], 'little'):08x}-"
        f"{int.from_bytes(raw[4:6], 'little'):04x}-"
        f"{int.from_bytes(raw[6:8], 'little'):04x}-"
        f"{raw[8:10].hex()}-{raw[10:16].hex()}"
    )


def parse_gpt(path: str) -> list[GptPartition]:
    size = os.path.getsize(path)
    with open(path, "rb") as f:
        # primary header lives at LBA 1
        f.seek(SECTOR)
        hdr = f.read(GPT_HEADER.size)
        (sig, rev, hsize, crc, _rsv, _cur, _bak, _first, _last,
         disk_guid, part_lba, num, entry_size, _pcrc) = GPT_HEADER.unpack(hdr)
        if sig != b"EFI PART":
            raise ValueError(f"{path}: not a GPT image (sig={sig!r})")

        f.seek(part_lba * SECTOR)
        table = f.read(num * entry_size)

    parts: list[GptPartition] = []
    for i in range(num):
        e = table[i * entry_size:(i + 1) * entry_size]
        if len(e) < 128 or e[:16] == b"\x00" * 16:
            continue
        t_guid = guid(e[0:16])
        u_guid = guid(e[16:32])
        first = le64(e, 32)
        last = le64(e, 40)
        attrs = le64(e, 48)
        name = cstr16(e[56:128])
        parts.append(
            GptPartition(
                index=i,
                name=name,
                type_guid=t_guid,
                unique_guid=u_guid,
                first_lba=first,
                last_lba=last,
                attributes=attrs,
                offset=first * SECTOR,
                size=(last - first + 1) * SECTOR,
            )
        )
    return parts


# ---------------------------------------------------------------- LP metadata

LP_PARTITION_RESERVED = 4096
LP_METADATA_GEOMETRY_MAGIC = 0x616C4467
LP_METADATA_HEADER_MAGIC = 0x414C5030
LP_TARGET_TYPE_LINEAR = 0
LP_TARGET_TYPE_ZERO = 1


@dataclass
class LpExtent:
    num_sectors: int
    target_type: int
    target_data: int
    target_source: int


@dataclass
class LpPartition:
    name: str
    attributes: int
    first_extent_index: int
    num_extents: int
    group_index: int
    extents: list[LpExtent] = field(default_factory=list)

    @property
    def size(self) -> int:
        return sum(e.num_sectors for e in self.extents) * SECTOR

    @property
    def offset(self) -> int:
        linear = [e for e in self.extents if e.target_type == LP_TARGET_TYPE_LINEAR]
        return linear[0].target_data * SECTOR if linear else -1


@dataclass
class LpGroup:
    name: str
    flags: int


@dataclass
class LpInfo:
    geometry_start: int
    metadata_max_size: int
    metadata_slot_count: int
    logical_block_size: int
    slot_used: int
    partitions: list[LpPartition]
    groups: list[LpGroup]
    block_devices: list[str]
    slot_base: int

    def absolute(self, part: LpPartition) -> int:
        """Absolute byte offset inside the super partition."""
        return self.slot_base + part.offset


def read_geometry(f, path: str) -> dict:
    f.seek(LP_PARTITION_RESERVED)
    b = f.read(4096)
    magic = le32(b, 0)
    if magic != LP_METADATA_GEOMETRY_MAGIC:
        raise ValueError(f"{path}: no LP geometry at 4096 (magic={magic:#x})")
    # struct LpMetadataGeometry: magic, struct_size, checksum[32], max_size, slots, lbs
    struct_size = le32(b, 4)
    metadata_max_size = le32(b, 40)
    slot_count = le32(b, 44)
    logical_block_size = le32(b, 48)
    return {
        "struct_size": struct_size,
        "metadata_max_size": metadata_max_size,
        "slot_count": slot_count,
        "logical_block_size": logical_block_size,
    }


def find_metadata_slot(f, path: str, window: int = 1 << 20) -> int:
    """Locate the first LP metadata header after the geometry block.

    liblp places slot 0 after the reserved bytes + geometry, but the exact gap
    varies with build tooling (this dump uses 12288, not 8192), so scan.
    """
    f.seek(0)
    head = f.read(window)
    magic = struct.pack("<I", LP_METADATA_HEADER_MAGIC)
    pos = head.find(magic, LP_PARTITION_RESERVED)
    if pos < 0:
        raise ValueError(f"{path}: no LP metadata header in first {human(window)}")
    return pos


def parse_lp(path: str) -> LpInfo:
    with open(path, "rb") as f:
        geo = read_geometry(f, path)
        slot0 = find_metadata_slot(f, path)
        f.seek(slot0)
        md = f.read(geo["metadata_max_size"])
        magic = le32(md, 0)
        if magic != LP_METADATA_HEADER_MAGIC:
            raise ValueError(f"{path}: bad metadata magic {magic:#x}")
        major, minor = struct.unpack_from("<HH", md, 4)
        hdr_size = le32(md, 8)
        # Table descriptors live at a fixed offset 80 in the header; the byte
        # offsets they contain are relative to header_size (the data area).
        desc_off = 80
        base = hdr_size
        r_p_off, p_num, p_esz = struct.unpack_from("<III", md, desc_off + 0)
        r_e_off, e_num, e_esz = struct.unpack_from("<III", md, desc_off + 12)
        r_g_off, g_num, g_esz = struct.unpack_from("<III", md, desc_off + 24)
        r_b_off, b_num, b_esz = struct.unpack_from("<III", md, desc_off + 36)
        p_off, e_off = base + r_p_off, base + r_e_off
        g_off, b_off = base + r_g_off, base + r_b_off

        partitions: list[LpPartition] = []
        for i in range(p_num):
            off = p_off + i * p_esz
            name = cstr(md[off:off + 36])
            attrs = le32(md, off + 36)
            first_ext = le32(md, off + 40)
            num_ext = le32(md, off + 44)
            group = le32(md, off + 48)
            partitions.append(LpPartition(name, attrs, first_ext, num_ext, group))

        extents: list[LpExtent] = []
        for i in range(e_num):
            off = e_off + i * e_esz
            num_sectors = le64(md, off)
            ttype = le32(md, off + 8)
            tdata = le32(md, off + 12)
            tsrc = le32(md, off + 16)
            extents.append(LpExtent(num_sectors, ttype, tdata, tsrc))

        groups: list[LpGroup] = []
        for i in range(g_num):
            off = g_off + i * g_esz
            groups.append(LpGroup(cstr(md[off:off + 36]), le32(md, off + 36)))

        bdevs = []
        for i in range(b_num):
            off = b_off + i * b_esz
            bdevs.append(cstr(md[off:off + 36]))

        for p in partitions:
            p.extents = extents[p.first_extent_index:p.first_extent_index + p.num_extents]

        return LpInfo(
            geometry_start=LP_PARTITION_RESERVED,
            metadata_max_size=geo["metadata_max_size"],
            metadata_slot_count=geo["slot_count"],
            logical_block_size=geo["logical_block_size"],
            slot_used=slot0,
            partitions=partitions,
            groups=groups,
            block_devices=bdevs,
            slot_base=0,
        )


# ---------------------------------------------------------------- FDT

FDT_MAGIC = 0xD00DFEED
FDT_BEGIN_NODE, FDT_END_NODE, FDT_PROP, FDT_NOP, FDT_END = 1, 2, 3, 4, 9


@dataclass
class FdtNode:
    name: str
    props: dict[str, bytes] = field(default_factory=dict)
    children: list["FdtNode"] = field(default_factory=list)

    def walk(self, path=""):
        here = f"{path}/{self.name}" if self.name else path
        yield here or "/", self
        for c in self.children:
            yield from c.walk(here)


def fdt_parse(blob: bytes, base: int = 0) -> tuple[FdtNode, dict]:
    if len(blob) < 40:
        raise ValueError("truncated FDT")
    magic = be32(blob, 0)
    if magic != FDT_MAGIC:
        raise ValueError(f"bad FDT magic {magic:#x}")
    totalsize = be32(blob, 4)
    off_struct = be32(blob, 8)
    off_strings = be32(blob, 12)
    version = be32(blob, 20)
    size_strings = be32(blob, 32)
    blob = blob[:totalsize]

    pos = off_struct
    root = FdtNode("")
    stack = [root]
    while pos + 4 <= len(blob):
        tok = be32(blob, pos)
        pos += 4
        if tok == FDT_BEGIN_NODE:
            end = blob.index(b"\x00", pos)
            name = blob[pos:end].decode("utf-8", "replace")
            node = FdtNode(name)
            stack[-1].children.append(node)
            stack.append(node)
            pos = (end + 1 + 3) & ~3
        elif tok == FDT_END_NODE:
            if len(stack) > 1:
                stack.pop()
        elif tok == FDT_PROP:
            length = be32(blob, pos)
            nameoff = be32(blob, pos + 4)
            pos += 8
            data = blob[pos:pos + length]
            pos = (pos + length + 3) & ~3
            nend = blob.index(b"\x00", off_strings + nameoff)
            pname = blob[off_strings + nameoff:nend].decode("utf-8", "replace")
            stack[-1].props[pname] = data
        elif tok == FDT_NOP:
            continue
        elif tok == FDT_END:
            break
        else:
            raise ValueError(f"bad FDT token {tok:#x} at {pos - 4}")
    meta = {"totalsize": totalsize, "version": version, "size_strings": size_strings}
    return root, meta


def prop_str(node: FdtNode, key: str) -> str | None:
    v = node.props.get(key)
    if v is None:
        return None
    return cstr(v).strip("\x00")


def prop_strlist(node: FdtNode, key: str) -> list[str]:
    v = node.props.get(key)
    if not v:
        return []
    out, cur = [], b""
    for byte in v:
        if byte == 0:
            if cur:
                out.append(cur.decode("utf-8", "replace"))
                cur = b""
        else:
            cur += bytes([byte])
    if cur:
        out.append(cur.decode("utf-8", "replace"))
    return out


def prop_cells(node: FdtNode, key: str) -> list[int]:
    v = node.props.get(key)
    if not v:
        return []
    return [be32(v, i) for i in range(0, len(v) - 3, 4)]


# ---------------------------------------------------------------- DTBO

DTBO_MAGIC = 0xD7B7AB1E
# DTBO headers and entries are big-endian (they are fdt-format structures).
DTBO_HEADER = struct.Struct(">7I")
DTBO_ENTRY = struct.Struct(">8I")


@dataclass
class DtbEntry:
    index: int
    size: int
    offset: int
    id: int
    rev: int
    board: str
    root: FdtNode


def parse_dtbo(path: str) -> tuple[dict, list[DtbEntry]]:
    """Parse a DTBO image, falling back to scanning for FDT blobs.

    AOSP dtbo images use a 7-field big-endian header, but vendor images
    (MTK especially) sometimes shuffle the fields or pad oddly. The FDT magic is
    unambiguous, so the table is best-effort and the scan is authoritative.
    """
    with open(path, "rb") as f:
        raw = f.read()
    if len(raw) < 32:
        raise ValueError("dtbo too small")
    fields = DTBO_HEADER.unpack_from(raw, 0)
    magic, total_size, header_size, count, entries_off, page_size, version = fields
    if magic not in (DTBO_MAGIC, 0x1EABB7D7):
        raise ValueError(f"bad DTBO magic {magic:#x}")
    head = {
        "raw_fields": list(fields),
        "total_size": total_size,
        "header_size": header_size,
        "count": count,
        "entries_offset": entries_off,
        "page_size": page_size,
        "version": version,
        "file_size": len(raw),
    }

    # 1) try the declared table
    candidates: list[tuple[int, int]] = []
    if count and entries_off and count * DTBO_ENTRY.size + entries_off <= len(raw):
        for i in range(count):
            o = entries_off + i * DTBO_ENTRY.size
            size, offset = struct.unpack_from(">II", raw, o)
            if size and offset + size <= len(raw) and be32(raw, offset) == FDT_MAGIC:
                candidates.append((offset, size))

    # 2) scan for FDT blobs (authoritative)
    if not candidates:
        pos = raw.find(struct.pack(">I", FDT_MAGIC))
        while pos >= 0 and pos + 40 <= len(raw):
            size = be32(raw, pos + 4)
            if 40 <= size and pos + size <= len(raw):
                candidates.append((pos, size))
            pos = raw.find(struct.pack(">I", FDT_MAGIC), pos + 4)

    entries: list[DtbEntry] = []
    for i, (offset, size) in enumerate(candidates):
        blob = raw[offset:offset + size]
        try:
            root, _ = fdt_parse(blob)
        except ValueError as e:
            print(f"  ! dtb {i} @{offset}: {e}", file=sys.stderr)
            continue
        board = prop_str(root, "model") or (prop_strlist(root, "compatible") or ["?"])[0]
        entries.append(DtbEntry(i, size, offset, 0, 0, board, root))
    return head, entries


# ---------------------------------------------------------------- report


def zero_scan(path: str, chunk: int = 1 << 20) -> float:
    """Fraction of the first 16 MiB that is zero, to spot empty dumps."""
    total = 0
    zeros = 0
    limit = min(os.path.getsize(path), 16 << 20)
    with open(path, "rb") as f:
        while total < limit:
            b = f.read(min(chunk, limit - total))
            if not b:
                break
            total += len(b)
            zeros += b.count(0)
    return zeros / total if total else 1.0


def interesting_nodes(root: FdtNode) -> list[tuple[str, FdtNode]]:
    keys = ("model", "compatible", "panel", "lcd", "touch", "ts", "pmic",
            "charger", "sensor", "accel", "gsensor", "keypad", "camera", "nfc")
    out = []
    for path, node in root.walk():
        name = path.lower()
        if any(k in name for k in keys):
            out.append((path, node))
    return out


def describe_node(node: FdtNode) -> str:
    bits = []
    for key in ("compatible", "model", "status"):
        v = prop_str(node, key)
        if v:
            bits.append(f"{key}={v}")
    for key in ("reg",):
        c = prop_cells(node, key)
        if c:
            bits.append("reg=" + ",".join(f"{x:#x}" for x in c[:4]))
    return "  ".join(bits)


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--dump", required=True, help="directory containing the partition dump")
    ap.add_argument("which", nargs="*", help="subset of: gpt dtbo super (default: all)")
    ap.add_argument("--json", help="write machine-readable output here")
    ap.add_argument("--nodes", action="store_true", help="list hardware nodes from every DTB")
    args = ap.parse_args(argv)

    out: dict = {"dump": args.dump}
    which = [w for w in (args.which or []) if w in ("gpt", "dtbo", "super")] or ["gpt", "dtbo", "super"]
    unknown = [w for w in (args.which or []) if w not in ("gpt", "dtbo", "super")]
    if unknown:
        ap.error(f"unknown section(s): {', '.join(unknown)}")

    if "gpt" in which:
        gp = os.path.join(args.dump, "gpt.bin")
        if os.path.exists(gp):
            print(f"\n=== GPT  {gp}")
            parts = parse_gpt(gp)
            print(f"{'idx':>3}  {'name':<22} {'start':>12} {'size':>10}")
            for p in parts:
                print(f"{p.index:>3}  {p.name:<22} {human(p.offset):>12} {human(p.size):>10}")
            out["gpt"] = [asdict(p) for p in parts]
        else:
            print(f"! missing {gp}", file=sys.stderr)

    if "super" in which:
        sp = os.path.join(args.dump, "super.bin")
        if os.path.exists(sp):
            print(f"\n=== SUPER (dynamic partitions)  {sp}")
            lp = parse_lp(sp)
            print(f"metadata_max_size={human(lp.metadata_max_size)} "
                  f"slots={lp.metadata_slot_count} lbs={lp.logical_block_size}")
            print(f"groups: {', '.join(g.name for g in lp.groups)}")
            print(f"block devices: {', '.join(lp.block_devices)}")
            total = 0
            for p in sorted(lp.partitions, key=lambda x: x.offset):
                flags = []
                if p.attributes:
                    flags.append(f"attrs={p.attributes:#x}")
                grp = lp.groups[p.group_index].name if p.group_index < len(lp.groups) else "?"
                print(f"  {p.name:<18} {human(p.size):>10}  @{human(p.offset):>12}  "
                      f"extents={p.num_extents:<3} group={grp} {' '.join(flags)}")
                total += p.size
            print(f"  {'TOTAL':<18} {human(total):>10}")
            out["super"] = {
                "partitions": [
                    {"name": p.name, "size": p.size, "offset": p.offset,
                     "extents": [asdict(e) for e in p.extents],
                     "group": lp.groups[p.group_index].name
                     if p.group_index < len(lp.groups) else "?"}
                    for p in lp.partitions
                ],
                "groups": [asdict(g) for g in lp.groups],
            }
        else:
            print(f"! missing {sp}", file=sys.stderr)

    if "dtbo" in which:
        dp = os.path.join(args.dump, "dtbo_a.bin")
        if os.path.exists(dp):
            print(f"\n=== DTBO  {dp}")
            head, entries = parse_dtbo(dp)
            print(f"entries={head['count']} page_size={head['page_size']} version={head['version']}")
            for e in entries:
                print(f"  [{e.index:>2}] {e.board:<45} {human(e.size):>8}")
            out["dtbo"] = {
                "header": head,
                "entries": [
                    {"index": e.index, "board": e.board, "size": e.size,
                     "id": e.id, "rev": e.rev} for e in entries
                ],
            }
            if args.nodes:
                print("\n--- hardware nodes")
                seen = set()
                for e in entries:
                    print(f"\n## {e.board}")
                    for path, node in interesting_nodes(e.root):
                        line = f"  {path}\n      {describe_node(node)}"
                        if line in seen:
                            continue
                        seen.add(line)
                        print(line)
        else:
            print(f"! missing {dp}", file=sys.stderr)

    # zombie/empty partition check
    print("\n=== empty-partition check (first 16 MiB)")
    for name in ("vendor_boot_a.bin", "vendor_boot_b.bin", "dtbo_a.bin", "boot_a.bin",
                 "super.bin", "vbmeta_a.bin", "lk_a.bin"):
        p = os.path.join(args.dump, name)
        if os.path.exists(p):
            frac = zero_scan(p)
            flag = "  <-- LOOKS EMPTY" if frac > 0.999 else ""
            print(f"  {name:<22} {frac * 100:5.1f}% zero{flag}")

    if args.json:
        with open(args.json, "w", encoding="utf-8") as f:
            json.dump(out, f, indent=2)
        print(f"\nwrote {args.json}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
