"""Find MIPS code that materialises a 32-bit address.

The modem MCU is MIPS64 little-endian, not ARM (the payload opens with
`lui a2,0x152; addiu a2,a2,-0x7dfc; jr a2`, and the image's 0x90000000 base is
MIPS kseg0). So the right search is MIPS's own idiom for building an absolute
address:

    lui   rt, %hi(target)
    addiu rt, rt, %lo(target)      # or daddiu

with
    %hi(x) = (x + 0x8000) >> 16
    %lo(x) = x & 0xffff, interpreted as signed

Register allocation may insert instructions between the pair, so this checks a
small window after each `lui` rather than only the next word.
"""
import struct
import sys

BASE = 0x8FFFFE00


def hi16(x):
    return ((x + 0x8000) >> 16) & 0xFFFF


def lo16(x):
    v = x & 0xFFFF
    return v - 0x10000 if v >= 0x8000 else v


def scan(path, target, window=4):
    d = open(path, 'rb').read()
    hits = []
    for off in range(0, len(d) - 4, 4):
        w = struct.unpack_from('<I', d, off)[0]
        if (w >> 26) != 0x0F:                     # lui
            continue
        if (w & 0xFFFF) != hi16(target):
            continue
        rt = (w >> 16) & 0x1F
        for k in range(1, window + 1):
            o2 = off + 4 * k
            if o2 + 4 > len(d):
                break
            w2 = struct.unpack_from('<I', d, o2)[0]
            op = w2 >> 26
            rs = (w2 >> 21) & 0x1F
            rt2 = (w2 >> 16) & 0x1F
            imm = w2 & 0xFFFF
            signed = imm - 0x10000 if imm >= 0x8000 else imm
            if op in (0x09, 0x19) and rs == rt and signed == lo16(target):
                hits.append((off, o2, rt2))
                break
    return hits


if __name__ == '__main__':
    d = open('build/md1img.img', 'rb').read()
    for name in (b'common/service/hif/cccisrv/ccci_shm_bm/src/ccci_shm_bm.c',
                 b'CCCI_SHM_BM_TIMER'):
        off = d.find(name)
        va = BASE + off
        hits = scan('build/md1img.img', va)
        print("%-22s VA %#010x  lui/addiu sites: %d"
              % (name.split(b'/')[-1].decode(), va, len(hits)))
        for h in hits[:12]:
            print("    lui at file %#x, addiu at %#x, rt=$%d" % h)
