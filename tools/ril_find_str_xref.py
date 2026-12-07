"""Find movw/movt pairs that materialise a .rodata address, skipping undecodable bytes.

capstone's disasm() stops at the first byte it cannot decode, which in a 1.6 MB
compressed/mixed vendor .text is within a few hundred instructions. This walks the
stream manually, advancing by the decoded length and stepping over garbage.
"""
import struct
import sys

from capstone import Cs, CS_ARCH_ARM, CS_MODE_THUMB, CS_MODE_ARM

PATH = 'device-dump/vendor-lib/libmtk-ril.so'
d = open(PATH, 'rb').read()
e_shoff = struct.unpack_from('<I', d, 0x20)[0]
e_shentsize = struct.unpack_from('<H', d, 0x2E)[0]
e_shnum = struct.unpack_from('<H', d, 0x30)[0]
e_shstrndx = struct.unpack_from('<H', d, 0x32)[0]


def sh(i):
    o = e_shoff + i * e_shentsize
    return dict(name=struct.unpack_from('<I', d, o)[0],
                addr=struct.unpack_from('<I', d, o + 12)[0],
                off=struct.unpack_from('<I', d, o + 16)[0],
                size=struct.unpack_from('<I', d, o + 20)[0])


strtab = sh(e_shstrndx)
secs = {}
for i in range(e_shnum):
    s = sh(i)
    s['nm'] = d[strtab['off'] + s['name']:].split(b'\0')[0].decode()
    secs[s['nm']] = s

text = secs['.text']
blob = d[text['off']:text['off'] + text['size']]
base = text['addr']

args = [a for a in sys.argv[1:] if not a.startswith('t') and not a.startswith('a') or all(c in '0123456789abcdef' for c in a)]

def is_hex(s):
    return all(c in '0123456789abcdefABCDEF' for c in s) and s

hexargs = [a for a in sys.argv[1:] if is_hex(a)]
targets = [int(a, 16) for a in hexargs] or [0x10f98e]
mode = CS_MODE_ARM if sys.argv[-1].lower() == 'arm' else CS_MODE_THUMB
md = Cs(CS_ARCH_ARM, mode)
md.detail = False

# Decode the whole text, skipping undecodable bytes.
flat = []
off = 0
while off < len(blob):
    ins = next(md.disasm(blob[off:off + 4], base + off), None)
    if ins is None:
        off += 2
        continue
    flat.append(ins)
    off += ins.size
print(f"# decoded {len(flat)} instructions")

for t in targets:
    lo, hi = t & 0xFFFF, (t >> 16) & 0xFFFF
    pat_lo = f"#0x{lo:x}"
    pat_hi = f"#0x{hi:x}"
    found = 0
    for idx, ins in enumerate(flat):
        if ins.mnemonic.strip() != 'movw' or pat_lo not in ins.op_str:
            continue
        reg = ins.op_str.split(',')[0].strip()
        ok = False
        for j in range(idx + 1, min(idx + 6, len(flat))):
            n2 = flat[j]
            if n2.mnemonic.strip() == 'movt' and n2.op_str.startswith(reg) and pat_hi in n2.op_str:
                ok = True
                break
        if not ok:
            continue
        found += 1
        print(f"\n=== {t:#010x} xref at {ins.address:#010x} ===")
        for k in range(max(0, idx - 8), min(len(flat), idx + 44)):
            i2 = flat[k]
            mark = '>>' if k == idx else '  '
            print(f"{mark}{i2.address:08x}  {i2.mnemonic:<8} {i2.op_str}")
        if found >= 2:
            break
    if found == 0:
        print(f"  {t:#010x}: no movw/movt pair")
