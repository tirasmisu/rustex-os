"""Inspect the MTK 512-byte image header and hunt for a payload checksum."""
import re
import struct
import zlib

d = open("device-dump/lk_a.stock.bin", "rb").read()

print("=== strings mentioning corrupt/verify/signature ===")
for m in re.finditer(rb"[ -~]{4,}", d):
    s = m.group()
    if any(k in s.lower() for k in (b"corrupt", b"verif", b"signature", b"integrity")):
        print("  0x%06x %r" % (m.start(), s.decode()))

print("\n=== header 0x000..0x040 ===")
for off in range(0, 0x40, 16):
    print("  0x%03x  %s" % (off, d[off:off + 16].hex(" ")))

magic, size = struct.unpack_from("<II", d, 0)
print("\nmagic 0x%08x  size %d  name %r" % (magic, size, d[8:40].split(b"\0")[0]))

print("\n=== header words ===")
for off in range(0, 0x40, 4):
    w = struct.unpack_from("<I", d, off)[0]
    print("  0x%03x  0x%08x  %10d" % (off, w, w))

payload = d[512:512 + size]
print("\npayload %d bytes at file 0x200" % len(payload))
print("  sum32  0x%08x" % (sum(payload) & 0xFFFFFFFF))
print("  crc32  0x%08x" % (zlib.crc32(payload) & 0xFFFFFFFF))
print("  adler  0x%08x" % (zlib.adler32(payload) & 0xFFFFFFFF))

# Also try over the whole file from 0x200 to end of payload only, and over
# header-with-checksum-zeroed conventions.
print("\n=== is any header word a checksum of the payload? ===")
for off in range(0, 0x40, 4):
    w = struct.unpack_from("<I", d, off)[0]
    if w in (sum(payload) & 0xFFFFFFFF, zlib.crc32(payload) & 0xFFFFFFFF,
             zlib.adler32(payload) & 0xFFFFFFFF):
        print("  MATCH at 0x%03x -> 0x%08x" % (off, w))

print("\n=== total file checksums ===")
print("  crc32(file)     0x%08x" % (zlib.crc32(d) & 0xFFFFFFFF))
print("  crc32(0x200..)  0x%08x" % (zlib.crc32(d[0x200:]) & 0xFFFFFFFF))
