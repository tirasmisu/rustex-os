"""Capture the CCCI packet-history trace from a running VortexOS stub.

/proc/ccci_dump exposes a HISTORY region that logs every skb crossing the
AP<->MD boundary as a hex header dump. Those lines are the only packet-level
view of what the baseband asks for, so they are what decides whether the modem
is waiting on a userspace-provided service.
"""
import sys

sys.path.insert(0, "tools")
from vxconsole import Console, clean  # noqa: E402

QUERIES = ["grep R: /proc/ccci_dump", "grep W: /proc/ccci_dump"]
OUT = "logs/ours-hist.txt"


def main() -> int:
    c = Console()
    lines: list[str] = []
    for q in QUERIES:
        r = c.cmd(q, wait=30, settle=6.0)
        got = [l.strip() for l in clean(r, echo=q) if l.strip() and "grep:" not in l]
        print(f"{q} -> {len(got)} lines")
        for s in got[:6]:
            print("   " + s[:150])
        lines += got
    c.close()
    with open(OUT, "w") as fh:
        fh.write("\n".join(lines) + "\n")
    print(f"wrote {len(lines)} lines to {OUT}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
