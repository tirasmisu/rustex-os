#!/usr/bin/env python3
"""Compare the live stock kernel config with the VortexOS config.

MTK's /proc/config.gz mixes two things: real Kconfig symbols (CONFIG_*) and
plain ProjectConfig key=value pairs exported by their build system. Both are
parsed, but they are reported separately because only the first group can be
set in a .config.
"""
import gzip
import sys

stock_path = sys.argv[1] if len(sys.argv) > 1 else \
    r"device-dump\kernel\config-stock.gz"
ours_path = sys.argv[2] if len(sys.argv) > 2 else r"device-dump\kernel\config-ours.txt"

raw = gzip.open(stock_path, "rt", errors="replace").read().splitlines()
ours = open(ours_path, "r", errors="replace").read().splitlines()


def parse(lines):
    kconfig, project = {}, {}
    for ln in lines:
        if ln.startswith("CONFIG_") and "=" in ln:
            k, v = ln.split("=", 1)
            kconfig[k[len("CONFIG_"):]] = v
        elif ln.startswith("# CONFIG_") and ln.endswith(" is not set"):
            kconfig[ln[len("# CONFIG_"):-len(" is not set")]] = None
        elif "=" in ln and not ln.startswith("#"):
            k, v = ln.split("=", 1)
            project[k] = v
    return kconfig, project


s_k, s_p = parse(raw)
o_k, o_p = parse(ours)

print(f"stock: {len(s_k):,} Kconfig symbols, {len(s_p):,} ProjectConfig entries")
print(f"ours : {len(o_k):,} Kconfig symbols, {len(o_p):,} ProjectConfig entries")

# Enabled in stock (=y or a value), absent or disabled in ours.
missing = sorted(
    k for k, v in s_k.items()
    if v is not None and v != "n" and not o_k.get(k)
)
print(f"\n== enabled in stock, missing/disabled in ours: {len(missing)} ===")
for k in missing:
    print(f"  {k}={s_k[k]}")

print("\n== ProjectConfig differences ==")
for k in sorted(set(s_p) | set(o_p)):
    if s_p.get(k) != o_p.get(k):
        print(f"  {k}: stock={s_p.get(k)!r} ours={o_p.get(k)!r}")
