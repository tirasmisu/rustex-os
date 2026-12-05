"""Compare stock phone config vs our built config, focused on the storage path.

Why this exists: mmcblk0 never appears, and /sys/class/block is empty. The DT says
msdc0 needs vmmc-supply = <&ldo_vemc>, which is a PMIC regulator, which needs
pwrap, which needs the PMIC MFD and clocks. Any one of those being off in our
.config gives exactly the same symptom (no block device) with a different repair,
so the first job is to stop guessing and look at the delta from the config that
demonstrably booted this exact hardware.
"""
import sys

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


stock = parse(STOCK)
ours = parse(OURS)


def on(d):
    return {k for k, v in d.items() if v is not None and v != "n"}


so, oo = on(stock), on(ours)

GROUPS = {
    "mmc/block": ("CONFIG_MMC", "CONFIG_BLOCK", "CONFIG_MSDC"),
    "pwrap/pmic": ("CONFIG_MTK_PMIC", "CONFIG_MFD_MT6358", "CONFIG_MFD_MT6397",
                   "CONFIG_MT6358", "CONFIG_MTK_PMIC_WRAP", "CONFIG_MTK_PWRAP"),
    "clk/pinctrl": ("CONFIG_COMMON_CLK", "CONFIG_PINCTRL", "CONFIG_MTK_CLK",
                    "CONFIG_MTK_PINCTRL"),
    "regulator/rtc": ("CONFIG_REGULATOR", "CONFIG_RTC"),
    "misc-for-storage": ("CONFIG_MTK_M4U", "CONFIG_MTK_IOMMU", "CONFIG_MTK_DEVAPC",
                         "CONFIG_MTK_BOUNCING", "CONFIG_MTK_GPT", "CONFIG_MTK_AB_OTA"),
}

for name, prefixes in GROUPS.items():
    print(f"\n=== {name} ===")
    keys = sorted(k for k in (set(stock) | set(ours)) if k.startswith(prefixes))
    for k in keys:
        s, o = stock.get(k), ours.get(k)
        if s == o:
            continue
        if s is None and o is None:
            continue
        print(f"  {k:<46} stock={s!s:<16} ours={o}")

print("\n=== counts ===")
print(f"  stock enabled: {len(so)}   ours enabled: {len(oo)}")
missing = sorted(so - oo)
print(f"  enabled in stock, not in ours: {len(missing)}")
