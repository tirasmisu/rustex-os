"""Annotated word dump of the md1img data tables that reference source paths.

`_md1_assert.py` showed 27 pointers to ccci_shm_bm.c sitting in a data table
around file 0x167198..0x168d74, with no nearby Thumb `ldr` reaching them. So the
table is not a literal pool: something indexes it by value. Classifying every
word (source-path string / RAM pointer / image pointer / small number) shows the
record layout and whether line numbers live in the same records.
"""
import struct
import sys

IMG = 'build/md1img.img'
BASE = 0x8FFFFE00
d = open(IMG, 'rb').read()


def classify(w):
    if BASE <= w < BASE + len(d):
        o = w - BASE
        raw = d[o:o + 96].split(b'\x00')[0]
        if raw and all(32 <= c < 127 for c in raw):
            return 'str "%s"' % raw.decode('ascii')
        return 'img+%#x' % o
    if 0x62000000 <= w < 0x64000000:
        return 'RAM %#x' % w
    if 0x90000000 <= w < 0x92000000:
        return 'code %#x' % w
    if w < 0x10000:
        return 'num %d' % w
    return 'raw %#x' % w


def dump(lo, hi):
    for o in range(lo, hi, 4):
        w = struct.unpack_from('<I', d, o)[0]
        print('%08x  %08x  %s' % (o, w, classify(w)))


if __name__ == '__main__':
    lo = int(sys.argv[1], 0) if len(sys.argv) > 1 else 0x16793c
    hi = int(sys.argv[2], 0) if len(sys.argv) > 2 else 0x167b40
    print("words %#x..%#x" % (lo, hi))
    dump(lo, hi)
