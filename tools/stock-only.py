"""List every option enabled in the stock phone config but not in our build."""
STOCK = "/mnt/c/Users/edu09/Documents/VortexOS/firmware/kernel-ref/vortexos-arm32-full.config"
OURS = "/root/vortexos/kernel/out/.config"


def parse(path):
    out = {}
    for ln in open(path, encoding="utf-8", errors="replace"):
        ln = ln.rstrip("\n")
        if ln.startswith("CONFIG_") and "=" in ln:
            k, v = ln.split("=", 1)
            out[k] = v
        elif ln.startswith("# CONFIG_") and ln.endswith(" is not set"):
            out[ln[len("# "):].replace(" is not set", "")] = None
    return out


s, o = parse(STOCK), parse(OURS)
for k in sorted(s):
    sv = s[k]
    if sv is None or sv == "n":
        continue
    ov = o.get(k)
    if ov is None or ov == "n":
        print(f"  {k:<38} stock={sv:<20} ours={ov}")
