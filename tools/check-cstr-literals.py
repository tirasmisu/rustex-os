#!/usr/bin/env python3
"""Find path literals passed straight to a syscall wrapper without a NUL.

`open`, `exists` and `cstr` in this crate do `s.as_ptr()` and hand it to the
kernel, so a literal with no trailing \\0 is an over-read into whatever follows
it in .rodata -- and a path that silently becomes "/tmp/foo<garbage>".

Only same-line calls are checked, which is a heuristic: it catches the way these
are actually written (`open(b"/tmp/x\\0", ...)`) and cannot follow a literal
through a variable. Paths stored in a `const` are covered by the convention noted
in docs/MODEM.md, and the earlier survey of all of them is recorded there.

Run with --selftest to confirm the detector still detects.
"""
import re
import sys
from pathlib import Path

SRC = Path(__file__).resolve().parent.parent / "os" / "src"

CALLERS = ("open(", "exists(", "cstr(", "path_ok(", "write_file_create(",
           "write_file_atomic(", "read_file(", "unlink(")
LIT = re.compile(rb'b"((?:[^"\\]|\\.)*)"')


def offenders(text: bytes, name: str):
    out = []
    for m in LIT.finditer(text):
        s = m.group(1)
        if not s.startswith(b"/"):
            continue
        if s.endswith(b"\\0"):
            continue
        # Look back on this line only.
        line_start = text.rfind(b"\n", 0, m.start()) + 1
        prefix = text[line_start:m.start()].rstrip()
        if not any(prefix.endswith(c.encode()) for c in CALLERS):
            continue
        line = text[: m.start()].count(b"\n") + 1
        out.append(f"{name}:{line}: {s.decode('utf-8', 'replace')}")
    return out


def main():
    if "--selftest" in sys.argv:
        bad = b'    let fd = open(b"/tmp/x", 0);\n'
        good = b'    let fd = open(b"/tmp/x\\0", 0);\n'
        pref = b'    let p = b"/sys/class/leds/";\n'
        ok = True
        for text, want in ((bad, 1), (good, 0), (pref, 0)):
            got = len(offenders(text, "selftest"))
            if got != want:
                ok = False
            print(f"  {'ok    ' if got == want else 'FAILED'}  "
                  f"expected {want}, got {got}   {text.strip()!r}")
        return 0 if ok else 1

    hits = []
    for f in sorted(SRC.glob("*.rs")):
        hits += offenders(f.read_bytes(), f.name)
    for h in hits:
        print(h)
    print(f"\n{len(hits)} path literal(s) given to a syscall wrapper without a NUL")
    return 1 if hits else 0


if __name__ == "__main__":
    sys.exit(main())
