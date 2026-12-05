"""Print printable strings from the pulled ELF, filtered by a regex."""
import re
import sys

PATH = "device-dump/volte_imsm_93.bin"
pat = re.compile(sys.argv[1], re.I) if len(sys.argv) > 1 else None
data = open(PATH, "rb").read()

out = []
cur = []
for b in data:
    if 0x20 <= b < 0x7F:
        cur.append(chr(b))
    else:
        if len(cur) >= 4:
            s = "".join(cur)
            if pat is None or pat.search(s):
                out.append(s)
        cur = []

for s in out:
    print(s[:160])
print("--- %d matches ---" % len(out))
