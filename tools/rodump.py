"""Print .rodata strings with their virtual addresses, optionally within a range."""
import struct
import sys

PATH = "device-dump/volte_imsm_93.bin"
lo = int(sys.argv[1], 16) if len(sys.argv) > 1 else 0
hi = int(sys.argv[2], 16) if len(sys.argv) > 2 else 0xFFFFFFFF

data = open(PATH, "rb").read()
e_shoff = struct.unpack_from("<I", data, 0x20)[0]
e_shentsize = struct.unpack_from("<H", data, 0x2E)[0]
e_shnum = struct.unpack_from("<H", data, 0x30)[0]
e_shstrndx = struct.unpack_from("<H", data, 0x32)[0]
secs = []
for i in range(e_shnum):
    off = e_shoff + i * e_shentsize
    name, stype, flags, addr, offset, size = struct.unpack_from("<IIIIII", data, off)
    secs.append(dict(name_off=name, addr=addr, off=offset, size=size))
shstr = secs[e_shstrndx]
for s in secs:
    o = shstr["off"] + s["name_off"]
    secs[secs.index(s)]["name"] = data[o:data.index(b"\0", o)].decode()

ro = next(s for s in secs if s["name"] == ".rodata")
blob = data[ro["off"]:ro["off"] + ro["size"]]
va = 0
i = 0
while i < len(blob):
    if 0x20 <= blob[i] < 0x7F:
        j = i
        while j < len(blob) and (0x20 <= blob[j] < 0x7F or blob[j] in (9,)):
            j += 1
        addr = ro["addr"] + i
        if lo <= addr < hi and j - i >= 3:
            print("0x%06x  %s" % (addr, blob[i:j].decode("ascii", "replace")))
        i = j
    else:
        i += 1
