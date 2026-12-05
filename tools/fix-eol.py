"""Rewrite shell scripts in tools/ with LF endings.

Several scripts here are authored on Windows and then executed through WSL,
where a stray CR turns `do` into `do\\r` and `set -o pipefail` into an invalid
option. Rather than remembering to fix each file, run this once after editing.

    python tools/fix-eol.py
"""

import glob
import os

os.chdir(os.path.dirname(os.path.abspath(__file__)) + os.sep + "..")

changed = []
for path in glob.glob("tools/*.sh"):
    raw = open(path, "rb").read()
    fixed = raw.replace(b"\r\n", b"\n")
    if fixed != raw:
        open(path, "wb").write(fixed)
        changed.append(path)

for p in changed:
    print("normalized", p)
print(f"{len(changed)} file(s) changed")
