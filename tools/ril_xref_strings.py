"""Find code that references given .rodata strings in an ARM32 ELF and disassemble it.

The vendor RIL library builds its AT commands with literal pools, so the string's
absolute address appears as a 32-bit little-endian word in .text. Locating that word
and disassembling around it recovers the exact format and argument order without
guessing -- the modem accepts these commands only in one shape, so a wrong guess
costs a flash cycle each time.
"""
import struct
import sys

try:
    from capstone import Cs, CS_ARCH_ARM, CS_MODE_ARM, CS_MODE_THUMB
except ImportError:
    sys.exit("capstone is required")


def load(path):
    data = open(path, "rb").read()
    if data[:4] != b"\x7fELF":
        sys.exit("not an ELF")
    e_phoff = struct.unpack_from("<I", data, 0x1C)[0]
    e_phentsize = struct.unpack_from("<H", data, 0x2A)[0]
    e_phnum = struct.unpack_from("<H", data, 0x2C)[0]
    segs = []
    for i in range(e_phnum):
        off = e_phoff + i * e_phentsize
        p_type = struct.unpack_from("<I", data, off)[0]
        if p_type != 1:  # PT_LOAD
            continue
        p_offset = struct.unpack_from("<I", data, off + 4)[0]
        p_vaddr = struct.unpack_from("<I", data, off + 8)[0]
        p_filesz = struct.unpack_from("<I", data, off + 16)[0]
        p_flags = struct.unpack_from("<I", data, off + 24)[0]
        segs.append((p_vaddr, p_offset, p_filesz, p_flags))
    return data, segs


def vaddr_to_off(segs, va):
    for p_vaddr, p_offset, p_filesz, _ in segs:
        if p_vaddr <= va < p_vaddr + p_filesz:
            return p_offset + (va - p_vaddr)
    return None


def off_to_vaddr(segs, off):
    for p_vaddr, p_offset, p_filesz, _ in segs:
        if p_offset <= off < p_offset + p_filesz:
            return p_vaddr + (off - p_offset)
    return None


def main():
    path = sys.argv[1]
    data, segs = load(path)
    targets = [int(a, 16) for a in sys.argv[2:]]
    for target in targets:
        needle = struct.pack("<I", target)
        hits = []
        start = 0
        while True:
            i = data.find(needle, start)
            if i < 0:
                break
            va = off_to_vaddr(segs, i)
            # Only literal pools inside executable segments matter.
            for p_vaddr, p_offset, p_filesz, p_flags in segs:
                if p_offset <= i < p_offset + p_filesz and (p_flags & 1):
                    hits.append((va, p_flags))
                    break
            start = i + 1
        print(f"=== string {target:#010x}: {len(hits)} literal(s) in .text ===")
        for va, flags in hits[:4]:
            print(f"\n-- literal at {va:#010x} --")
            # Disassemble the window that ends at the literal (pool follows code)
            # and a little past it.
            wstart = max(va - 0x120, 0)
            woff = vaddr_to_off(segs, wstart)
            if woff is None:
                continue
            blob = data[woff:woff + 0x180]
            for mode, name in ((CS_MODE_THUMB, "thumb"), (CS_MODE_ARM, "arm")):
                md = Cs(CS_ARCH_ARM, mode)
                out = []
                for ins in md.disasm(blob, wstart):
                    out.append(f"{ins.address:08x}  {ins.mnemonic:<8} {ins.op_str}")
                text = "\n".join(out)
                if f"{target:x}" in text.replace(", ", "").lower() or True:
                    # Keep both decodings; ARM/Thumb is not given by the ELF flags
                    # here, and reading the wrong one looks like garbage while the
                    # right one reads like a format-string builder.
                    print(f"-- as {name} --")
                    print(text[:3000])
                    break


if __name__ == "__main__":
    main()
