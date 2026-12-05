"""List the dynamic symbol table of the pulled ELF."""
import struct

PATH = "device-dump/volte_imsm_93.bin"
data = open(PATH, "rb").read()

e_shoff = struct.unpack_from("<I", data, 0x20)[0]
e_shentsize = struct.unpack_from("<H", data, 0x2E)[0]
e_shnum = struct.unpack_from("<H", data, 0x30)[0]
e_shstrndx = struct.unpack_from("<H", data, 0x32)[0]
secs = []
for i in range(e_shnum):
    off = e_shoff + i * e_shentsize
    name, stype, flags, addr, offset, size = struct.unpack_from("<IIIIII", data, off)
    secs.append(dict(name_off=name, addr=addr, off=offset, size=size, link=0))
shstr = secs[e_shstrndx]
for s in secs:
    o = shstr["off"] + s["name_off"]
    s["name"] = data[o:data.index(b"\0", o)].decode()

sec = {s["name"]: s for s in secs}
dynsym, dynstr = sec[".dynsym"], sec[".dynstr"]

n = dynsym["size"] // 16
print("%d dynamic symbols" % n)
for i in range(n):
    o = dynsym["off"] + i * 16
    st_name, st_value, st_size, st_info, st_other, st_shndx = struct.unpack_from("<IIIBBH", data, o)
    if st_name == 0:
        continue
    so = dynstr["off"] + st_name
    nm = data[so:data.index(b"\0", so)].decode()
    print("0x%08x %6d %-40s shndx=%d" % (st_value, st_size, nm, st_shndx))
