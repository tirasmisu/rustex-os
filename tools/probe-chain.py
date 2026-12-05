"""Compare what the built kernel actually contains with what the DT asks for.

The question this answers: the DT hangs the PMIC off `pwraphal` and `msdc0` needs
`vmmc-supply = <&ldo_vemc>`. If either half is missing from the binary, no block
device can ever appear, and init's "mmcblk0p44 MISSING" is just the symptom three
layers below the actual fault.
"""
import sys

MAP = "/root/vortexos/kernel/out/System.map"

WANT = [
    # mainline pwrap (drivers/soc/mediatek/mtk-pmic-wrap.c)
    ("mtk_pwrap_probe", "mainline pwrap probe"),
    ("pwrap_mt6739", "mt6739 pwrap soc data"),
    ("pwrap_node_to_regmap", "pwrap -> regmap"),
    # MTK custom HAL (drivers/misc/mediatek/pmic_wrap/mtk_pmic_wrap.c)
    ("mt_pwrap_init", "pwraphal init"),
    ("pwrap_wacs2", "pwraphal wacs2"),
    ("get_mt_pmic_wrap_drv", "pwraphal driver"),
    ("check_pmic_wrap_init", "pwraphal ready flag"),
    # MFD + PMIC
    ("mt6358_core_probe", "mt6358/mt6357 MFD probe"),
    ("mt6357_pmic_probe", "mt6357 pmic probe"),
    ("pmic_ldo_vemc_enable", "vemc (eMMC) regulator"),
    ("mt6357_regulator", "regulator registration"),
    # mmc
    ("msdc_drv_probe", "msdc probe"),
    ("msdc_set_host_power_control", "msdc power control"),
    ("mmc_of_parse", "mmc dt parse"),
    ("mmc_add_host", "mmc core add host"),
    ("msdc_init_hw", "msdc hw init"),
]

lines = open(MAP, encoding="utf-8", errors="replace").read().splitlines()
syms = {}
for ln in lines:
    parts = ln.split()
    if len(parts) >= 3:
        syms[parts[2]] = parts[1]

missing = 0
for name, desc in WANT:
    hits = [s for s in syms if name in s]
    if hits:
        print(f"  present  {name:<30} {desc}")
    else:
        missing += 1
        print(f"  MISSING  {name:<30} {desc}")

print(f"\n{missing} of {len(WANT)} probe-path symbols absent")

# Which driver claims each DT compatible string we care about.
print("\n=== DT compatible strings referenced by GoMatching source ===")
