"""Locate strings in the pulled ARM ELF and report their virtual addresses."""
import struct
import sys

PATH = sys.argv[1] if len(sys.argv) > 1 else "device-dump/volte_imsm_93.bin"
NEEDLES = sys.argv[2:] or [
    "XXX AP_ID_D2CM_ACT_DATA_CALL_CNF",
    "XXX AP_ID_D2CM_DATA_CALL_INFO_IND",
    "imsmmd.c",
]

data = open(PATH, "rb").read()
assert data[:4] == b"\x7fELF"

# ELF32 header
e_shoff = struct.unpack_from("<I", data, 0x20)[0]
e_shentsize = struct.unpack_from("<H", data, 0x2E)[0]
e_shnum = struct.unpack_from("<H", data, 0x30)[0]
e_shstrndx = struct.unpack_from("<H", data, 0x32)[0]

secs = []
for i in range(e_shnum):
    off = e_shoff + i * e_shentsize
    name, stype, flags, addr, offset, size = struct.unpack_from("<IIIIII", data, off)
    secs.append(dict(name_off=name, type=stype, addr=addr, off=offset, size=size))

shstr = secs[e_shstrndx]


def secname(idx):
    o = shstr["off"] + secs[idx]["name_off"]
    e = data.index(b"\0", o)
    return data[o:e].decode()


for i, s in enumerate(secs):
    s["name"] = secname(i)

print("%-20s %-10s %-10s %-10s" % ("section", "addr", "off", "size"))
for s in secs:
    if s["size"]:
        print("%-20s 0x%08x 0x%08x 0x%08x" % (s["name"], s["addr"], s["off"], s["size"]))

# VA for a file offset, via section headers (works for loadable sections)
def off_to_va(o):
    for s in secs:
        if s["off"] <= o < s["off"] + s["size"] and s["addr"]:
            return s["addr"] + (o - s["off"])
    return None

print("\nstrings:")
for needle in NEEDLES:
    nb = needle.encode()
    start = 0
    hits = 0
    while True:
        p = data.find(nb, start)
        if p < 0:
            break
        va = off_to_va(p)
        if va is not None:
            print("  %-46r file=0x%06x va=0x%08x" % (needle, p, va))
            hits += 1
        start = p + 1
        if hits > 8:
            break
    if not hits:
        print("  %-46r NOT FOUND" % needle)
