#!/usr/bin/env python3
"""Find code in the stock kernel image that references a given string.

We do not have the source for the serial-LCM (outer screen) driver, and the
kernel is a raw ARM Image with no ELF symbol table. But every log line in it is
a string, and the code that prints it must load that string's address into a
register. On ARM that address comes from a literal pool: a 32-bit word inside
(or right after) the function.

So: locate the string, compute its virtual address, scan the image for a
little-endian word equal to it, and report where those references live. Those
offsets are inside the function we care about.
"""

import struct
import sys

IMAGE = '/mnt/c/Users/edu09/Documents/VortexOS/device-dump/kernel/vmlinux.bin'
FILE_BASE = 0x40008000   # physical load address of the Image
VA_BASE = 0xC0008000     # kernel virtual address of the first byte of the image


def load():
    with open(IMAGE, 'rb') as f:
        return f.read()


def find_strings(data, needle, limit=8):
    out = []
    start = 0
    while len(out) < limit:
        i = data.find(needle, start)
        if i < 0:
            break
        out.append(i)
        start = i + 1
    return out


def main():
    needle = sys.argv[1].encode() if len(sys.argv) > 1 else b'sub lcm: mode = %d'
    data = load()
    print('image %d bytes' % len(data))
    print('va(off) = 0x%08x + off' % VA_BASE)

    hits = find_strings(data, needle)
    if not hits:
        print('string not found')
        return

    for off in hits:
        va = VA_BASE + off
        print('\nstring at file 0x%x -> va 0x%08x' % (off, va))
        # scan for the address as a 32-bit literal
        pat = struct.pack('<I', va)
        refs = []
        start = 0
        while True:
            j = data.find(pat, start)
            if j < 0:
                break
            refs.append(j)
            start = j + 1
        print('  %d literal reference(s)' % len(refs))
        for j in refs:
            print('    literal at file 0x%x -> va 0x%08x' % (j, VA_BASE + j))


if __name__ == '__main__':
    main()
